//! The library as a whole: no two effects look alike on the demo face, every one can be found
//! by its tags, and Height moves only what sits on the head. Needs a graphics adapter.

mod acting;

use std::{collections::BTreeMap, fmt::Write as _};

use open_camera_effect_core::{
    framing::Framing,
    pack2::{Effect, Layer, Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_face::{Segmenter, Tracker};
use open_camera_render::{Frame, Library, Renderer, Scene};

const TILE: (u32, u32) = (360, 450);

/// Levels of 255. Two colour treatments must differ by this much on average over the picture.
/// Anything with art, warp or style may instead differ strongly in one place: make-up covers
/// a few thousandths of the picture and is judged where it is, not by how much it covers.
const MEAN_FLOOR: f64 = 5.0;
const PEAK_FLOOR: f64 = 15.0;
/// Side of the patch the strongest difference is taken over, in half-size pixels.
const PATCH: usize = 8;

/// Every effect the app offers: the built-in ones and the starter looks beside them.
fn library() -> Library {
    let mut library = Library::builtin();
    library
        .load_own(
            include_str!("../../../app/assets/starter-pack.json"),
            std::path::Path::new("."),
        )
        .unwrap();
    library
}

fn only_colour(effect: &Effect) -> bool {
    effect.layers.iter().all(|l| {
        matches!(
            l,
            Layer::Color { .. }
                | Layer::Look { .. }
                | Layer::Vignette { .. }
                | Layer::Grain { .. }
                | Layer::Bloom { .. }
                | Layer::Lut { .. }
        )
    })
}

/// The tile at half size.
fn half(rgba: &[u8]) -> Vec<[u8; 3]> {
    let (w, h) = (TILE.0 as usize, TILE.1 as usize);
    let mut out = Vec::with_capacity(w * h / 4);
    for y in (0..h - 1).step_by(2) {
        for x in (0..w - 1).step_by(2) {
            out.push(std::array::from_fn(|c| {
                let at = |dx: usize, dy: usize| u16::from(rgba[((y + dy) * w + x + dx) * 4 + c]);
                ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8
            }));
        }
    }
    out
}

/// Mean difference in levels over the whole picture, and in the patch that differs most.
fn difference(a: &[[u8; 3]], b: &[[u8; 3]]) -> (f64, f64) {
    let (w, h) = (TILE.0 as usize / 2, TILE.1 as usize / 2);
    let each: Vec<u32> = a
        .iter()
        .zip(b)
        .map(|(a, b)| (0..3).map(|c| u32::from(a[c].abs_diff(b[c]))).sum())
        .collect();
    let sum: u64 = each.iter().map(|v| u64::from(*v)).sum();
    let mut most = 0;
    for y in (0..=h - PATCH).step_by(PATCH / 2) {
        for x in (0..=w - PATCH).step_by(PATCH / 2) {
            let patch: u32 = (y..y + PATCH)
                .map(|row| each[row * w + x..row * w + x + PATCH].iter().sum::<u32>())
                .sum();
            most = most.max(patch);
        }
    }
    (
        sum as f64 / (each.len() * 3) as f64,
        f64::from(most) / (PATCH * PATCH * 3) as f64,
    )
}

#[test]
fn every_pair_of_effects_differs_on_the_demo_face() {
    let photo = image::load_from_memory(include_bytes!("reference-face.jpg"))
        .unwrap()
        .to_rgb8();
    let (width, height) = photo.dimensions();
    let mut faces = Tracker::new()
        .unwrap()
        .track(&photo, width, height, 0.0)
        .unwrap()
        .to_vec();
    assert_eq!(faces.len(), 1);
    let mask = Segmenter::new()
        .unwrap()
        .segment(&photo, width, height)
        .unwrap()
        .clone();
    faces[0].mouth_open = 0.0;

    // The same window round the face as examples/sheet.rs, so the floors are judged on
    // the picture the contact sheets show.
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for p in &faces[0].landmarks {
        for c in 0..2 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let w = ((hi[0] - lo[0]) * 2.5)
        .max((hi[1] - lo[1]) * 2.8 * 0.8)
        .min(width as f32)
        .min(height as f32 * 0.8);
    let h = w / 0.8;
    let x = ((lo[0] + hi[0]) / 2.0 - w / 2.0).clamp(0.0, width as f32 - w);
    let y = ((lo[1] + hi[1]) / 2.0 - h * 0.6).clamp(0.0, height as f32 - h);
    println!("face window {w:.0} of {width} pixels wide");

    let library = library();
    let mut renderer = Renderer::headless().unwrap();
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
    let picture = PictureSettings::default();
    let mut next_id = 100;
    let mut shot = |effect: Option<&Effect>| {
        let stack = Stack {
            items: effect.map(|e| StackItem::new(&e.id)).into_iter().collect(),
        };
        // Grain moves with time, so everything still is drawn at the same moment. So are
        // all particles: two effects with the same art and motion give the same picture.
        let frames: Vec<(f64, Vec<_>)> = match effect.filter(|e| acting::animated(e).is_some()) {
            Some(effect) => {
                next_id += 1;
                let rest = acting::rest(&faces[0], next_id);
                let act = acting::act(&faces[0], effect, next_id);
                std::iter::once((200.0, vec![rest]))
                    .chain((1..=12).map(|i| (200.0 + f64::from(i) * 0.1, vec![act.clone()])))
                    .collect()
            }
            None => vec![(1.0, faces.clone())],
        };
        for (time, faces) in frames {
            let scene = Scene {
                faces: &faces,
                mask: Some(&mask),
                stack: &stack,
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
        }
        half(renderer.read_rgba().unwrap().0)
    };

    let mut tiles = vec![("original".to_owned(), true, shot(None))];
    for effect in library.effects() {
        let tile = shot(Some(effect));
        tiles.push((effect.id.clone(), only_colour(effect), tile));
    }

    let mut pairs = Vec::new();
    for (i, a) in tiles.iter().enumerate() {
        for b in &tiles[i + 1..] {
            let (mean, peak) = difference(&a.2, &b.2);
            let colour = a.1 && b.1;
            // How far over its floor the pair is; under 1 it is the same picture to the eye.
            let margin = if colour {
                mean / MEAN_FLOOR
            } else {
                (mean / MEAN_FLOOR).max(peak / PEAK_FLOOR)
            };
            pairs.push((margin, mean, peak, a.0.as_str(), b.0.as_str()));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut list = format!("{} effects, {} pairs\n", tiles.len() - 1, pairs.len());
    for (margin, mean, peak, a, b) in pairs.iter().take(25) {
        let _ = writeln!(
            list,
            "{a} / {b}: mean {mean:.1}, peak {peak:.1}, {margin:.2} x floor"
        );
    }
    println!("{list}");
    let same: Vec<_> = pairs
        .iter()
        .filter(|p| p.0 < 1.0)
        .map(|p| (p.3, p.4))
        .collect();
    assert!(same.is_empty(), "these look the same: {same:?}\n{list}");
}

#[test]
fn every_effect_has_six_tags_or_more() {
    let library = library();
    // 160 built in with art or a look, 18 styles, 22 starter looks beside the shadowed one.
    assert!(library.effects().len() >= 200);
    for effect in library.effects() {
        let tags: std::collections::HashSet<_> = effect.tags.iter().collect();
        assert!(
            (6..=16).contains(&tags.len()) && tags.len() == effect.tags.len(),
            "{}: {:?}",
            effect.id,
            effect.tags
        );
    }
}

#[test]
fn height_moves_only_what_sits_on_the_head() {
    let library = Library::builtin();
    let lifted = |id: &str| {
        let effect = library.get(id).unwrap();
        let before = effect.resolved(&BTreeMap::new());
        let after = effect.resolved(&BTreeMap::from([("height".to_owned(), 0.2)]));
        before
            .iter()
            .zip(&after)
            .filter_map(|pair| match pair {
                (
                    Layer::Sprite {
                        landmark,
                        offset: a,
                        ..
                    },
                    Layer::Sprite { offset: b, .. },
                ) => Some((*landmark, b[1] - a[1])),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for id in ["puppy", "fox", "panda", "antlers"] {
        let moved = lifted(id);
        assert!(moved.iter().any(|(l, _)| *l != 10), "{id}");
        for (landmark, by) in moved {
            let expected = if landmark == 10 { 0.2 } else { 0.0 };
            assert!((by - expected).abs() < 1e-6, "{id} {landmark}: {by}");
        }
    }
    // Nothing on the head: the whole thing moves, as before.
    assert!(lifted("round-glasses").iter().all(|(_, by)| *by > 0.19));
}
