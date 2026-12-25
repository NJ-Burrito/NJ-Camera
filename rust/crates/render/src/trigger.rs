//! When a particle layer's trigger is on, one face at a time.

use open_camera_effect_core::pack2::Trigger;

#[derive(Clone, Copy, Debug, Default)]
pub struct Follow {
    /// How strongly the particles show, 0 to 1.
    pub level: f32,
    held: bool,
    /// Seconds the value has disagreed with `held`.
    waited: f32,
    /// The values of the face at rest, for the triggers measured against it.
    rest: Option<[f32; 2]>,
}

/// On above, off below, and seconds before it goes on and before it goes off.
fn limits(trigger: Trigger) -> (f32, f32, f32, f32) {
    match trigger {
        Trigger::MouthOpen => (0.45, 0.3, 0.0, 0.0),
        Trigger::Blink => (0.65, 0.45, 0.0, 0.0),
        // 1 is a mouth a tenth wider than at rest with its corners 0.025 face widths
        // higher; talking passes that for a moment, so it has to last.
        Trigger::Smile => (1.0, 0.5, 0.3, 0.3),
        // Growth of the brows' height over the face at rest.
        Trigger::BrowsUp => (0.11, 0.06, 0.15, 0.3),
        // Radians of roll, to either side.
        Trigger::Tilt => (0.24, 0.16, 0.15, 0.3),
        Trigger::Always => (0.5, 0.5, 0.0, 0.0),
    }
}

/// Seconds the face at rest takes to follow a lower and a higher value: lower is mostly
/// the face coming to rest, higher may be what the trigger waits for.
const SETTLES: [f32; 2] = [6.0, 12.0];
/// Both, while the trigger is on: slow enough that a held smile lasts, and still an end
/// to a trigger that a bad first picture of the face turned on.
const HELD: f32 = 30.0;

impl Follow {
    pub fn on(&self) -> bool {
        self.held
    }

    /// `value` is what [`Head::value`](crate::scene::Head::value) gives for `trigger`.
    pub fn step(&mut self, trigger: Trigger, value: [f32; 2], dt: f32) {
        let (on, off, on_after, off_after) = limits(trigger);
        let now = match trigger {
            Trigger::Smile | Trigger::BrowsUp => {
                let rest = self.rest.get_or_insert(value);
                for (rest, value) in rest.iter_mut().zip(value) {
                    let tau = SETTLES[usize::from(value > *rest)];
                    let tau = if self.held { HELD } else { tau };
                    *rest += (value - *rest) * (1.0 - (-dt / tau).exp());
                }
                if trigger == Trigger::Smile {
                    let wider = (value[0] / rest[0].max(1e-3) - 1.0) / 0.1;
                    wider.min((value[1] - rest[1]) / 0.025)
                } else {
                    value[0] / rest[0].max(1e-3) - 1.0
                }
            }
            Trigger::Tilt => value[0].abs(),
            Trigger::MouthOpen | Trigger::Blink | Trigger::Always => value[0],
        };
        // Two thresholds, so that a value near one does not flicker.
        let wanted = now > if self.held { off } else { on };
        if wanted == self.held {
            self.waited = 0.0;
        } else {
            self.waited += dt;
            if self.waited >= if wanted { on_after } else { off_after } {
                (self.held, self.waited) = (wanted, 0.0);
            }
        }
        // Up at once, down over a second or so.
        let (target, rate) = if self.held { (1.0, 12.0) } else { (0.0, 1.2) };
        self.level += (target - self.level) * (1.0 - (-rate * dt).exp());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Head;
    use open_camera_face::{Face, mesh::CANONICAL};

    const DT: f32 = 1.0 / 30.0;

    /// Feeds the values at 30 a second and counts how often the trigger goes on.
    fn run(follow: &mut Follow, trigger: Trigger, values: &[f32]) -> usize {
        let pairs: Vec<[f32; 2]> = values.iter().map(|&v| [v, 0.0]).collect();
        run_pairs(follow, trigger, &pairs)
    }

    fn run_pairs(follow: &mut Follow, trigger: Trigger, values: &[[f32; 2]]) -> usize {
        let mut times = 0;
        for &v in values {
            let was = follow.held;
            follow.step(trigger, v, DT);
            times += usize::from(follow.held && !was);
        }
        times
    }

    // A mouth's width and its corners' height, as measured on a face talking and smiling.
    const AT_REST: [f32; 2] = [0.40, -0.17];
    const SMILING: [f32; 2] = [0.50, -0.11];

    #[test]
    fn one_odd_frame_does_not_fire() {
        for (trigger, rest, odd) in [
            (Trigger::Smile, AT_REST, SMILING),
            (Trigger::BrowsUp, [0.3, 0.0], [0.4, 0.0]),
            (Trigger::Tilt, [0.0, 0.0], [0.5, 0.0]),
        ] {
            let mut f = Follow::default();
            let mut values = vec![rest; 60];
            values[30] = odd;
            assert_eq!(run_pairs(&mut f, trigger, &values), 0, "{trigger:?}");
        }
    }

    #[test]
    fn a_value_wavering_at_the_threshold_goes_on_once() {
        let mut f = Follow::default();
        // Rest, then up and down around "on" (0.24) without ever falling under "off".
        let values: Vec<f32> = (0..120)
            .map(|i| match i {
                0..30 => 0.0,
                30..40 => 0.3,
                _ => [0.2, 0.3][i % 2],
            })
            .collect();
        assert_eq!(run(&mut f, Trigger::Tilt, &values), 1);
        assert!(f.held && f.level > 0.9);
        assert_eq!(run(&mut f, Trigger::Tilt, &[0.0; 30]), 0);
        assert!(!f.held && f.level < 0.5);
    }

    #[test]
    fn tilting_to_either_side_counts() {
        let mut f = Follow::default();
        assert_eq!(run(&mut f, Trigger::Tilt, &[-0.3; 15]), 1);
    }

    #[test]
    fn a_smile_is_measured_against_the_face_at_rest() {
        let mut f = Follow::default();
        let at_rest = |f: &mut Follow, v| run_pairs(f, Trigger::Smile, &[v; 90]);
        assert_eq!(at_rest(&mut f, AT_REST), 0);
        // Wider only, as in "ee", and higher only: neither is a smile.
        assert_eq!(at_rest(&mut f, [SMILING[0], AT_REST[1]]), 0);
        assert_eq!(at_rest(&mut f, AT_REST), 0);
        assert_eq!(at_rest(&mut f, [AT_REST[0], SMILING[1]]), 0);
        assert_eq!(at_rest(&mut f, AT_REST), 0);
        assert_eq!(at_rest(&mut f, SMILING), 1);
        // Three seconds on, it has not become the face at rest.
        assert!(f.held);
    }

    #[test]
    fn a_face_first_seen_smiling_finds_its_rest_afterwards() {
        let mut f = Follow::default();
        assert_eq!(run_pairs(&mut f, Trigger::Smile, &[SMILING; 30]), 0);
        assert_eq!(run_pairs(&mut f, Trigger::Smile, &[AT_REST; 600]), 0);
        assert_eq!(run_pairs(&mut f, Trigger::Smile, &[SMILING; 30]), 1);
    }

    #[test]
    fn a_face_first_seen_pursed_does_not_stay_smiling() {
        // The first picture catches an "oo": the face at rest then looks like a smile.
        let mut f = Follow::default();
        run_pairs(&mut f, Trigger::Smile, &[[0.23, -0.20]]);
        assert_eq!(run_pairs(&mut f, Trigger::Smile, &[AT_REST; 1800]), 1);
        assert!(!f.held);
    }

    /// What the trigger reads of the canonical face with its brows `lift` units higher,
    /// its head rolled `roll` radians, as the engine reads it off the landmarks.
    fn brows_seen(lift: f32, roll: f32) -> [f32; 2] {
        let (s, c) = roll.sin_cos();
        let points = (CANONICAL.positions.iter().enumerate())
            .map(|(i, &[x, mut y, z])| {
                if i == 105 || i == 334 {
                    y += lift;
                }
                let (x, y) = (x * c - y * s, x * s + y * c);
                [200.0 + 10.0 * x, 200.0 - 10.0 * y, -10.0 * z]
            })
            .collect();
        let face = Face::from_landmarks(0, points);
        Head::new(&face, false, |p| p).value(Trigger::BrowsUp)
    }

    #[test]
    fn raised_brows_fire_and_nothing_else_does() {
        let (rest, raised) = (brows_seen(0.0, 0.0), brows_seen(0.6, 0.0));
        assert!(raised[0] > rest[0] * 1.11, "{rest:?} {raised:?}");
        let fired =
            |values: &[[f32; 2]]| run_pairs(&mut Follow::default(), Trigger::BrowsUp, values);
        assert_eq!(fired(&[rest; 300]), 0, "a face at rest");
        let mut up = vec![rest; 90];
        up.extend([raised; 15]);
        assert_eq!(fired(&up), 1, "raised");
        // Two minutes of creeping to the same height: the face at rest follows it.
        let creeping: Vec<[f32; 2]> = (0..3600)
            .map(|i| brows_seen(0.6 * i as f32 / 3600.0, 0.0))
            .collect();
        assert_eq!(fired(&creeping), 0, "a slow drift");
        let mut tipped = vec![rest; 90];
        tipped.extend([brows_seen(0.0, 0.5); 300]);
        tipped.extend([rest; 90]);
        assert_eq!(fired(&tipped), 0, "a head tipped to the side and back");
    }

    /// A rigid turn of a model measures the same; a real face does not. These are the values
    /// of a filmed head, upright and then turned 42, up 17 and tipped 22 degrees.
    #[test]
    fn a_real_head_turned_and_tipped_and_back_does_not_fire() {
        let (upright, turned, back) = ([0.334, 0.0], [0.309, 0.0], [0.342, 0.0]);
        for seconds in [2, 10, 30] {
            let mut values = vec![upright; 90];
            values.extend(vec![turned; seconds * 30]);
            values.extend([back; 6]);
            values.extend([upright; 90]);
            let mut f = Follow::default();
            assert_eq!(
                run_pairs(&mut f, Trigger::BrowsUp, &values),
                0,
                "{seconds} s"
            );
        }
    }

    #[test]
    fn mouth_and_blink_fire_at_once() {
        for trigger in [Trigger::MouthOpen, Trigger::Blink] {
            let mut f = Follow::default();
            assert_eq!(run(&mut f, trigger, &[0.8]), 1, "{trigger:?}");
        }
    }
}
