//! BlazeFace short range: finds faces in the whole frame.

use ort::{inputs, session::Session, value::TensorRef};

use crate::{Error, load, sample::Region};

const INPUT: usize = 128;

pub(crate) struct Detector {
    session: Session,
    anchors: Vec<[f32; 2]>,
    buffer: Vec<f32>,
}

/// A found face: the square to hand to the landmark model.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found {
    pub region: Region,
    pub score: f32,
}

fn anchors() -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(896);
    for (cells, per_cell) in [(16, 2), (8, 6)] {
        for y in 0..cells {
            for x in 0..cells {
                let centre = [
                    (x as f32 + 0.5) / cells as f32,
                    (y as f32 + 0.5) / cells as f32,
                ];
                out.extend(std::iter::repeat_n(centre, per_cell));
            }
        }
    }
    out
}

impl Detector {
    pub fn new() -> Result<Self, Error> {
        let session = load(include_bytes!("../models/face_detector.onnx"))?;
        Ok(Self {
            session,
            anchors: anchors(),
            buffer: Vec::new(),
        })
    }

    /// `turns`: clockwise quarter turns that bring the picture upright.
    pub fn detect(
        &mut self,
        rgb: &[u8],
        width: usize,
        height: usize,
        turns: u8,
    ) -> Result<Vec<Found>, Error> {
        let side = width.max(height) as f32;
        let upright = Region {
            centre: [width as f32 / 2.0, height as f32 / 2.0],
            size: [side, side],
            angle: -(f32::from(turns % 4)) * std::f32::consts::FRAC_PI_2,
        };
        upright.sample(
            rgb,
            (width, height),
            (INPUT, INPUT),
            (2.0 / 255.0, -1.0),
            &mut self.buffer,
        );
        let tensor = TensorRef::from_array_view(([1, INPUT, INPUT, 3], self.buffer.as_slice()))?;
        let outputs = self.session.run(inputs![tensor])?;
        let (_, boxes) = outputs["regressors"].try_extract_tensor::<f32>()?;
        let (_, scores) = outputs["classificators"].try_extract_tensor::<f32>()?;

        let mut candidates = Vec::new();
        for (i, anchor) in self.anchors.iter().enumerate() {
            let score = 1.0 / (1.0 + (-scores[i].clamp(-100.0, 100.0)).exp());
            if score < 0.6 {
                continue;
            }
            let v = &boxes[i * 16..i * 16 + 16];
            // Everything in fractions of the model input.
            let point = |k: usize| {
                [
                    v[k] / INPUT as f32 + anchor[0],
                    v[k + 1] / INPUT as f32 + anchor[1],
                ]
            };
            let centre = point(0);
            let size = [v[2] / INPUT as f32, v[3] / INPUT as f32];
            // Key points 0 and 1 are the eyes.
            let (a, b) = (point(4), point(6));
            let centre = upright.frame_point(centre[0], centre[1]);
            let a = upright.frame_point(a[0], a[1]);
            let b = upright.frame_point(b[0], b[1]);
            let square = size[0].max(size[1]) * side * 1.5;
            candidates.push(Found {
                region: Region {
                    centre,
                    size: [square, square],
                    angle: (b[1] - a[1]).atan2(b[0] - a[0]),
                },
                score,
            });
        }
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Found> = Vec::new();
        for c in candidates {
            if !kept.iter().any(|k| overlaps(&k.region, &c.region)) {
                kept.push(c);
            }
        }
        Ok(kept)
    }
}

/// True when two squares are about the same face.
pub(crate) fn overlaps(a: &Region, b: &Region) -> bool {
    let distance = (a.centre[0] - b.centre[0]).hypot(a.centre[1] - b.centre[1]);
    distance < a.size[0].min(b.size[0]) * 0.4
}

#[cfg(test)]
mod tests {
    #[test]
    fn there_is_one_anchor_per_output_row() {
        assert_eq!(super::anchors().len(), 896);
    }
}
