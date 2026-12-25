//! MediaPipe selfie segmentation: which pixels are a person.

use ort::{inputs, session::Session, value::TensorRef};

use crate::{Error, check, load, sample::Region};

const WIDTH: usize = 256;
const HEIGHT: usize = 144;

/// Person probability, 0..=255, stretched over the whole frame.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub struct Segmenter {
    session: Session,
    buffer: Vec<f32>,
    smooth: Vec<f32>,
    mask: Mask,
}

impl Segmenter {
    pub fn new() -> Result<Self, Error> {
        let session = load(include_bytes!("../models/selfie.onnx"))?;
        Ok(Self {
            session,
            buffer: Vec::new(),
            smooth: Vec::new(),
            mask: Mask {
                width: WIDTH as u32,
                height: HEIGHT as u32,
                data: vec![0; WIDTH * HEIGHT],
            },
        })
    }

    pub fn reset(&mut self) {
        self.smooth.clear();
    }

    pub fn segment(&mut self, rgb: &[u8], width: u32, height: u32) -> Result<&Mask, Error> {
        check(rgb, width, height)?;
        let whole = Region {
            centre: [width as f32 / 2.0, height as f32 / 2.0],
            size: [width as f32, height as f32],
            angle: 0.0,
        };
        whole.sample(
            rgb,
            (width as usize, height as usize),
            (WIDTH, HEIGHT),
            (1.0 / 255.0, 0.0),
            &mut self.buffer,
        );
        let tensor = TensorRef::from_array_view(([1, HEIGHT, WIDTH, 3], self.buffer.as_slice()))?;
        let outputs = self.session.run(inputs![tensor])?;
        let (_, values) = outputs["segment_back"].try_extract_tensor::<f32>()?;
        if self.smooth.len() != values.len() {
            self.smooth = values.to_vec();
        }
        // Small changes are eased (less flicker); large ones are taken at once (no trail).
        for ((old, new), out) in self.smooth.iter_mut().zip(values).zip(&mut self.mask.data) {
            let change = (new - *old).abs();
            *old += (new - *old) * (0.4 + change).min(1.0);
            *out = (old.clamp(0.0, 1.0) * 255.0) as u8;
        }
        Ok(&self.mask)
    }
}
