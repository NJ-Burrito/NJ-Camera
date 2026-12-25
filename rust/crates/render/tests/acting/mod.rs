//! Makes a still face do what an effect waits for. Shared by the gates and the pose sheets.

use open_camera_effect_core::pack2::{Effect, Layer, Trigger};
use open_camera_face::Face;

/// The face at rest under an id of its own, so that nothing is remembered of it.
pub fn rest(face: &Face, id: u32) -> Face {
    Face {
        id,
        mouth_open: 0.0,
        blink: [0.0, 0.0],
        ..face.clone()
    }
}

/// The same face with every trigger of the effect on. Smile and brows are judged against
/// the face at rest, so a frame of [`rest`] has to come first.
pub fn act(face: &Face, effect: &Effect, id: u32) -> Face {
    let mut out = rest(face, id);
    for layer in &effect.layers {
        let Layer::Particles { trigger, .. } = layer else {
            continue;
        };
        match trigger {
            Trigger::MouthOpen => out.mouth_open = 1.0,
            Trigger::Blink => out.blink = [1.0, 1.0],
            Trigger::Smile => out.smile = [face.smile[0] * 1.3, face.smile[1] + 0.05],
            Trigger::BrowsUp => out.brows = face.brows * 1.3,
            // A head that is not tipped already has its points rolled about their middle.
            Trigger::Tilt if face.pose.roll.abs() < 0.3 => {
                out.landmarks.clone_from(&face.landmarks);
                let count = out.landmarks.len() as f32;
                let middle: [f32; 2] = std::array::from_fn(|c| {
                    out.landmarks.iter().map(|p| p[c]).sum::<f32>() / count
                });
                let (sin, cos) = (0.35 - face.pose.roll).sin_cos();
                for p in &mut out.landmarks {
                    let (x, y) = (p[0] - middle[0], p[1] - middle[1]);
                    p[0] = middle[0] + x * cos + y * sin;
                    p[1] = middle[1] - x * sin + y * cos;
                }
            }
            // An always-on layer waits for nothing.
            Trigger::Tilt | Trigger::Always => {}
        }
    }
    out
}

#[allow(dead_code)] // each user of this file takes only what it needs
pub fn animated(effect: &Effect) -> Option<f32> {
    effect.layers.iter().find_map(|l| match l {
        Layer::Particles { life, .. } => Some(*life),
        _ => None,
    })
}
