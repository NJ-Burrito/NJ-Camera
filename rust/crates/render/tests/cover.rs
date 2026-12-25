//! No particle effect keeps the eyes or the mouth covered for half a second or more.
//! Needs a graphics adapter.

mod acting;

use open_camera_effect_core::{
    framing::Framing,
    pack2::{Layer, Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_face::{Segmenter, Tracker};
use open_camera_render::{Frame, Library, Renderer, Scene};

/// Landmarks round each eye and the mouth: the two corners, the top and the bottom.
const PARTS: [[usize; 4]; 3] = [[33, 133, 159, 145], [362, 263, 386, 374], [61, 291, 0, 17]];
/// Frames a tenth of a second apart; five of them in a row are half a second.
const FRAMES: usize = 50;

#[test]
fn particles_leave_the_eyes_and_the_mouth_clear() {
    let photo = image::load_from_memory(include_bytes!("reference-face.jpg"))
        .unwrap()
        .to_rgb8();
    let (width, height) = photo.dimensions();
    let face = Tracker::new()
        .unwrap()
        .track(&photo, width, height, 0.0)
        .unwrap()[0]
        .clone();
    let mask = Segmenter::new()
        .unwrap()
        .segment(&photo, width, height)
        .unwrap()
        .clone();
    let library = Library::builtin();
    let mut renderer = Renderer::headless().unwrap();
    let framing = Framing::default();
    let picture = PictureSettings::default();

    let boxes: Vec<[u32; 4]> = PARTS
        .iter()
        .map(|part| {
            let points = part.map(|i| face.landmarks[i]);
            let edge = |c: usize, f: fn(f32, f32) -> f32| {
                points.iter().map(|p| p[c]).reduce(f).unwrap() as u32
            };
            [
                edge(0, f32::min),
                edge(1, f32::min),
                edge(0, f32::max),
                edge(1, f32::max),
            ]
        })
        .collect();

    let mut next_id = 500;
    let mut covered = Vec::new();
    for effect in library.effects() {
        if !effect
            .layers
            .iter()
            .any(|l| matches!(l, Layer::Particles { .. }))
        {
            continue;
        }
        next_id += 1;
        let rest = [acting::rest(&face, next_id)];
        let act = [acting::act(&face, effect, next_id)];
        let mut shot = |stack: &Stack, faces: &[open_camera_face::Face], time: f64| {
            let scene = Scene {
                faces,
                mask: Some(&mask),
                stack,
                framing: &framing,
                picture: &picture,
                time,
            };
            let frame = Frame {
                rgb: &photo,
                width,
                height,
            };
            renderer.render(&library, &frame, &scene).unwrap();
            renderer.read_rgba().unwrap().0.to_vec()
        };
        let stack = Stack {
            items: vec![StackItem::new(&effect.id)],
        };
        // A room darkened behind the person leaves eyes and mouth as they were.
        let clean = shot(&Stack::default(), &rest, 100.0);
        shot(&stack, &rest, 200.0);
        let mut run = [0usize; 3];
        let mut worst = 0;
        for i in 1..=FRAMES {
            let rgba = shot(&stack, &act, 200.0 + i as f64 * 0.1);
            for (part, [x0, y0, x1, y1]) in boxes.iter().enumerate() {
                let mut changed = 0;
                let mut all = 0;
                for y in *y0..=*y1 {
                    for x in *x0..=*x1 {
                        let at = ((y * width + x) * 4) as usize;
                        let diff: u32 = (0..3)
                            .map(|c| u32::from(rgba[at + c].abs_diff(clean[at + c])))
                            .sum();
                        changed += u32::from(diff > 90);
                        all += 1;
                    }
                }
                run[part] = if changed * 3 > all { run[part] + 1 } else { 0 };
                worst = worst.max(run[part]);
            }
        }
        if worst > 5 {
            covered.push(format!("{} for {:.1} s", effect.id, worst as f64 / 10.0));
        }
    }
    assert!(covered.is_empty(), "they cover the face: {covered:#?}");
}
