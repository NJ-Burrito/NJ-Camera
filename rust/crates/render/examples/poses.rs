//! `poses <out-folder> [--only id,id] [--moments n] <photo>...`: every effect that sits on a
//! face or head, one row each, over several poses, with its own trigger on. Each pose has
//! `n` columns (3), moments of the animation. `index.txt` says which row is which.
#[path = "../tests/acting/mod.rs"]
mod acting;

use std::fmt::Write as _;

use open_camera_effect_core::{
    framing::Framing,
    pack2::{Layer, Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_face::{Face, Segmenter, Tracker};
use open_camera_render::{Frame, Library, Renderer, Scene};

const TILE: (u32, u32) = (360, 450);
const ROWS: usize = 5;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let out = std::path::PathBuf::from(args.next().ok_or("usage: poses <out-folder> <photo>...")?);
    let mut only = None;
    let mut moments = 3;
    while let Some(flag) = args.next_if(|a| a.starts_with("--")) {
        let value = args.next().ok_or("a flag without its value")?;
        match flag.as_str() {
            "--only" => only = Some(value),
            "--moments" => moments = value.parse::<u32>()?.max(1),
            _ => return Err(format!("unknown flag {flag}").into()),
        }
    }
    std::fs::create_dir_all(&out)?;

    let mut tracker = Tracker::new()?;
    let mut segmenter = Segmenter::new()?;
    let mut poses = Vec::new();
    let mut index = String::new();
    for (column, path) in args.enumerate() {
        let photo = image::open(&path)?.to_rgb8();
        let (width, height) = photo.dimensions();
        tracker.reset();
        let faces = tracker.track(&photo, width, height, 0.0)?.to_vec();
        let face = faces.first().ok_or_else(|| format!("no face in {path}"))?;
        writeln!(
            index,
            "column {column}: {path} yaw {:.0} pitch {:.0} roll {:.0} degrees",
            face.pose.yaw.to_degrees(),
            face.pose.pitch.to_degrees(),
            face.pose.roll.to_degrees()
        )?;
        // Room around the head for hats and ears.
        let mut lo = [f32::MAX; 2];
        let mut hi = [f32::MIN; 2];
        for p in &face.landmarks {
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
        let mask = segmenter.segment(&photo, width, height)?.clone();
        poses.push((photo, faces, mask, framing));
    }

    let library = Library::builtin();
    let mut renderer = Renderer::headless()?;
    let effects: Vec<_> = match &only {
        Some(only) => only
            .split(',')
            .map(|id| library.get(id).ok_or_else(|| format!("no effect {id}")))
            .collect::<Result<_, _>>()?,
        None => library
            .effects()
            .iter()
            .filter(|e| {
                e.layers.iter().any(|l| {
                    matches!(
                        l,
                        Layer::Sprite { .. }
                            | Layer::Paint { .. }
                            | Layer::Particles { .. }
                            | Layer::Warp { .. }
                    )
                })
            })
            .collect(),
    };
    let columns = poses.len() as u32 * moments;
    let mut id = 0;
    for (number, rows) in effects.chunks(ROWS).enumerate() {
        let name = format!("poses-{:02}.png", number + 1);
        let ids: Vec<&str> = rows.iter().map(|e| e.id.as_str()).collect();
        writeln!(index, "{name}: {}", ids.join(", "))?;
        let mut sheet = image::RgbaImage::new(TILE.0 * columns, TILE.1 * rows.len() as u32);
        for (row, effect) in rows.iter().enumerate() {
            let stack = Stack {
                items: vec![StackItem::new(&effect.id)],
            };
            for (pose, (photo, faces, mask, framing)) in poses.iter().enumerate() {
                id += 1;
                let rest: Vec<_> = faces.iter().map(|f| acting::rest(f, id)).collect();
                let act: Vec<_> = faces.iter().map(|f| acting::act(f, effect, id)).collect();
                let mut frame_number = 0u32;
                let mut render = |renderer: &mut Renderer, faces: &[Face]| {
                    let time = 200.0 + f64::from(frame_number) * 0.1;
                    frame_number += 1;
                    renderer.render(
                        &library,
                        &Frame {
                            rgb: photo,
                            width: photo.width(),
                            height: photo.height(),
                        },
                        &Scene {
                            faces,
                            mask: Some(mask),
                            stack: &stack,
                            framing,
                            picture: &PictureSettings::default(),
                            time,
                        },
                    )
                };
                render(&mut renderer, &rest)?;
                // Long enough for triggers to come on and any cross-fade to end.
                for _ in 0..14 {
                    render(&mut renderer, &act)?;
                }
                // Moments a third of a particle's life apart.
                let step = acting::animated(effect)
                    .map_or(1, |life| ((life * 10.0 / 3.0).round() as u32).max(1));
                for moment in 0..moments {
                    if moment > 0 {
                        for _ in 0..step {
                            render(&mut renderer, &act)?;
                        }
                    } else {
                        render(&mut renderer, &act)?;
                    }
                    let (rgba, w, h) = renderer.read_rgba()?;
                    let tile =
                        image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or("tile size")?;
                    image::imageops::replace(
                        &mut sheet,
                        &tile,
                        i64::from((pose as u32 * moments + moment) * TILE.0),
                        i64::from(row as u32 * TILE.1),
                    );
                }
            }
        }
        sheet.save(out.join(name))?;
    }
    std::fs::write(out.join("index.txt"), index)?;
    Ok(())
}
