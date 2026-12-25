//! Numbers read from the landmarks: pose, mouth, eyes; and smoothing.

/// Head angles in radians. Yaw is positive when the nose points to the picture's right,
/// pitch when it points up, roll when the head tips anticlockwise in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// The head's own axes in a right-handed space: x picture right, y up, z towards the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadFrame {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    /// Cheek to cheek, in pixels.
    pub width: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = length(a).max(1e-6);
    a.map(|v| v / l)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `landmarks` are image coordinates (y down, z smaller towards the camera).
/// Set `mirrored` when the picture was flipped after tracking.
pub fn head_frame(landmarks: &[[f32; 3]], mirrored: bool) -> HeadFrame {
    let at = |i: usize| {
        let p = landmarks[i];
        [p[0], -p[1], -p[2]]
    };
    let (mut a, mut b) = (at(234), at(454));
    if mirrored {
        std::mem::swap(&mut a, &mut b);
    }
    let across = sub(b, a);
    let right = unit(across);
    let raw_up = sub(at(10), at(152));
    let along = dot(raw_up, right);
    let up = unit([
        raw_up[0] - right[0] * along,
        raw_up[1] - right[1] * along,
        raw_up[2] - right[2] * along,
    ]);
    HeadFrame {
        right,
        up,
        forward: cross(right, up),
        width: length(across),
    }
}

impl HeadFrame {
    pub fn pose(&self) -> Pose {
        Pose {
            yaw: self.forward[0].atan2(self.forward[2]),
            pitch: self.forward[1].clamp(-1.0, 1.0).asin(),
            roll: self.right[1].atan2(self.right[0]),
        }
    }
}

fn distance(landmarks: &[[f32; 3]], a: usize, b: usize) -> f32 {
    length(sub(landmarks[a], landmarks[b]))
}

/// 0 closed, 1 wide open.
pub fn mouth_open(landmarks: &[[f32; 3]]) -> f32 {
    let ratio = distance(landmarks, 13, 14) / distance(landmarks, 78, 308).max(1e-6);
    ((ratio - 0.15) / 0.45).clamp(0.0, 1.0)
}

/// The mouth's width and the height of its corners over the base of the nose, both in face
/// widths. A smile raises both; talking widens the mouth or drops the jaw, not the two
/// together. How much is "at rest" differs from face to face.
pub fn smile(landmarks: &[[f32; 3]]) -> [f32; 2] {
    let head = head_frame(landmarks, false);
    let width = head.width.max(1e-6);
    let (a, b, nose) = (landmarks[61], landmarks[291], landmarks[2]);
    // Image y points down, the head's up points up.
    let lift = [
        (a[0] + b[0]) / 2.0 - nose[0],
        nose[1] - (a[1] + b[1]) / 2.0,
        nose[2] - (a[2] + b[2]) / 2.0,
    ];
    [
        distance(landmarks, 61, 291) / width,
        dot(lift, head.up) / width,
    ]
}

/// How high the eyebrows sit above the eyes' corners, in distances between the eyes. It
/// grows as the brows are raised.
pub fn brows(landmarks: &[[f32; 3]]) -> f32 {
    let lift = |brow: usize, outer: usize, inner: usize| {
        let (a, b) = (landmarks[outer], landmarks[inner]);
        let eye = [
            (a[0] + b[0]) / 2.0,
            (a[1] + b[1]) / 2.0,
            (a[2] + b[2]) / 2.0,
        ];
        length(sub(landmarks[brow], eye))
    };
    (lift(105, 33, 133) + lift(334, 263, 362)) / 2.0 / distance(landmarks, 33, 263).max(1e-6)
}

/// 0 open, 1 shut: the eye on the picture's left, then the eye on its right.
pub fn blink(landmarks: &[[f32; 3]]) -> [f32; 2] {
    [[159, 145, 33, 133], [386, 374, 263, 362]].map(|[top, bottom, outer, inner]| {
        let ratio = distance(landmarks, top, bottom) / distance(landmarks, outer, inner).max(1e-6);
        ((0.24 - ratio) / 0.14).clamp(0.0, 1.0)
    })
}

/// One Euro filter over a set of points: steady when still, quick when moving.
#[derive(Clone, Debug)]
pub struct Smoother {
    value: Vec<[f32; 3]>,
    speed: Vec<[f32; 3]>,
}

const MIN_CUTOFF_HZ: f32 = 1.5;
/// Extra cutoff per face width per second of movement.
const BETA: f32 = 25.0;

fn alpha(cutoff: f32, dt: f32) -> f32 {
    let tau = 1.0 / (std::f32::consts::TAU * cutoff);
    1.0 / (1.0 + tau / dt)
}

impl Smoother {
    pub fn new(points: &[[f32; 3]]) -> Self {
        Self {
            value: points.to_vec(),
            speed: vec![[0.0; 3]; points.len()],
        }
    }

    /// Smooths `points` in place. `size` is the face width in the same units.
    pub fn apply(&mut self, points: &mut [[f32; 3]], size: f32, dt: f32) {
        let dt = dt.clamp(1.0 / 240.0, 0.2);
        let size = size.max(1.0);
        for ((point, value), speed) in points.iter_mut().zip(&mut self.value).zip(&mut self.speed) {
            for c in 0..3 {
                let now = (point[c] - value[c]) / dt;
                speed[c] += (now - speed[c]) * alpha(1.0, dt);
                let cutoff = MIN_CUTOFF_HZ + BETA * speed[c].abs() / size;
                value[c] += (point[c] - value[c]) * alpha(cutoff, dt);
            }
            *point = *value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canonical_face_looks_straight_at_the_camera() {
        let mesh = &*crate::mesh::CANONICAL;
        let image: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .map(|p| [p[0], -p[1], -p[2]])
            .collect();
        let pose = head_frame(&image, false).pose();
        assert!(pose.yaw.abs() < 0.02 && pose.roll.abs() < 0.02, "{pose:?}");
        assert!(pose.pitch.abs() < 0.2, "{pose:?}");
        // Flipped picture: still facing the camera.
        let flipped: Vec<[f32; 3]> = image.iter().map(|p| [-p[0], p[1], p[2]]).collect();
        assert!(head_frame(&flipped, true).forward[2] > 0.9);
        assert!(mouth_open(&image) < 0.01);
        assert_eq!(blink(&image), [0.0, 0.0]);
    }

    #[test]
    fn a_smile_and_raised_brows_are_measured_in_any_pose() {
        let rest: Vec<[f32; 3]> = (crate::mesh::CANONICAL.positions.iter())
            .map(|p| [p[0], -p[1], -p[2]])
            .collect();
        let mut wide = rest.clone();
        for (i, side) in [(61, -1.0), (291, 1.0)] {
            wide[i][0] += side * 0.5;
            wide[i][1] -= 0.4;
        }
        assert!(smile(&wide)[0] > smile(&rest)[0] * 1.05);
        assert!(smile(&wide)[1] > smile(&rest)[1] + 0.025);
        assert!((brows(&wide) - brows(&rest)).abs() < 1e-6);
        let mut raised = rest.clone();
        for i in [105, 334] {
            raised[i][1] -= 0.6;
        }
        assert!(brows(&raised) > brows(&rest) * 1.11);
        assert_eq!(smile(&raised), smile(&rest));
        // Turned and tipped, the same face measures the same.
        let turned = |points: &[[f32; 3]]| -> Vec<[f32; 3]> {
            let ((s, c), (rs, rc)) = (0.6f32.sin_cos(), 0.3f32.sin_cos());
            (points.iter())
                .map(|&[x, y, z]| {
                    let (x, z) = (x * c + z * s, z * c - x * s);
                    [x * rc - y * rs, x * rs + y * rc, z]
                })
                .collect()
        };
        for (a, b) in smile(&turned(&rest)).into_iter().zip(smile(&rest)) {
            assert!((a - b).abs() < 1e-4);
        }
        assert!((brows(&turned(&rest)) - brows(&rest)).abs() < 1e-4);
    }

    #[test]
    fn smoothing_damps_jitter_but_follows_a_fast_move() {
        let mut smoother = Smoother::new(&[[0.0; 3]]);
        let mut p = [[1.0, 0.0, 0.0]];
        smoother.apply(&mut p, 200.0, 1.0 / 30.0);
        assert!(
            p[0][0] < 0.7,
            "jitter of 1 px on a 200 px face: {}",
            p[0][0]
        );
        let mut x = 0.0;
        for i in 1..=10 {
            x = i as f32 * 30.0;
            p = [[x, 0.0, 0.0]];
            smoother.apply(&mut p, 200.0, 1.0 / 30.0);
        }
        assert!(x - p[0][0] < 5.0, "lag {} px at 900 px/s", x - p[0][0]);
    }
}
