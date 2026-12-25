//! `sheet <out.png> <photo> [effect-id...]`: every effect on the faces of one photo.
use open_camera_effect_core::{
    framing::Framing,
    pack2::{Layer, Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_face::{Segmenter, Tracker};
use open_camera_render::{Frame, Library, Renderer, Scene};

const TILE: (u32, u32) = (360, 450);
const COLUMNS: u32 = 6;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args
        .next()
        .ok_or("usage: sheet <out.png> <photo> [effect-id...]")?;
    let photo = image::open(args.next().ok_or("no photo")?)?.to_rgb8();
    let mut wanted: Vec<String> = args.collect();
    // "--real": triggers fire only from what the tracker sees.
    let real = wanted.iter().any(|a| a == "--real");
    wanted.retain(|a| a != "--real");
    let (width, height) = photo.dimensions();

    let mut tracker = Tracker::new()?;
    let faces = tracker.track(&photo, width, height, 0.0)?.to_vec();
    if faces.is_empty() {
        return Err("no face found".into());
    }
    let mask = Segmenter::new()?.segment(&photo, width, height)?.clone();

    for face in &faces {
        println!("mouth {:.2} blink {:?}", face.mouth_open, face.blink);
    }

    // A window around all the faces.
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for p in faces.iter().flat_map(|f| &f.landmarks) {
        for c in 0..2 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let mut w = ((hi[0] - lo[0]) * 2.5).max((hi[1] - lo[1]) * 2.8 * 0.8);
    w = w.min(width as f32).min(height as f32 * 0.8);
    let h = w / 0.8;
    let x = ((lo[0] + hi[0]) / 2.0 - w / 2.0).clamp(0.0, width as f32 - w);
    let y = ((lo[1] + hi[1]) / 2.0 - h * 0.6).clamp(0.0, height as f32 - h);
    let framing = Framing {
        crop: [
            x / width as f32,
            y / height as f32,
            (w / width as f32).min(1.0),
            (h / height as f32).min(1.0),
        ],
        output: Some(TILE),
        ..Framing::default()
    };

    let library = Library::builtin();
    let mut renderer = Renderer::headless()?;
    println!("{}", renderer.adapter());
    let ids: Vec<&str> = if wanted.is_empty() {
        std::iter::once("original")
            .chain(library.effects().iter().map(|e| e.id.as_str()))
            .collect()
    } else {
        wanted.iter().map(String::as_str).collect()
    };
    let rows = (ids.len() as u32).div_ceil(COLUMNS);
    let mut sheet = image::RgbaImage::from_pixel(
        TILE.0 * COLUMNS,
        TILE.1 * rows,
        image::Rgba([24, 24, 28, 255]),
    );
    let mut time = 0.0;
    for (i, id) in ids.iter().enumerate() {
        // "a+b+c" stacks several effects.
        let stack = Stack {
            items: id
                .split('+')
                .filter(|s| *s != "original")
                .map(StackItem::new)
                .collect(),
        };
        // Triggered effects need an open mouth and shut eyes.
        let triggered = stack.items.iter().any(|item| {
            library.get(&item.effect).is_some_and(|e| {
                e.layers
                    .iter()
                    .any(|l| matches!(l, Layer::Particles { .. }))
            })
        });
        let mut shown = faces.clone();
        if triggered && !real {
            for face in &mut shown {
                face.mouth_open = 1.0;
                face.blink = [1.0, 1.0];
            }
        }
        for _ in 0..if triggered { 12 } else { 1 } {
            time += 0.1;
            renderer.render(
                &library,
                &Frame {
                    rgb: &photo,
                    width,
                    height,
                },
                &Scene {
                    faces: &shown,
                    mask: Some(&mask),
                    stack: &stack,
                    framing: &framing,
                    picture: &PictureSettings::default(),
                    time,
                },
            )?;
        }
        let (rgba, w, h) = renderer.read_rgba()?;
        let tile = image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or("tile size")?;
        let (cx, cy) = (i as u32 % COLUMNS, i as u32 / COLUMNS);
        image::imageops::replace(
            &mut sheet,
            &tile,
            i64::from(cx * TILE.0),
            i64::from(cy * TILE.1),
        );
        println!("tile {i} {id}");
    }
    sheet.save(&out)?;
    Ok(())
}
