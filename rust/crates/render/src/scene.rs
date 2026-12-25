//! The geometry that follows a face, on the processor: warps and head-space meshes.
//! Canvas coordinates: x right, y down, in pixels; z towards the camera.

use open_camera_effect_core::pack2::{Trigger, WarpKind};
use open_camera_face::{Face, HeadFrame, head_frame, mesh::CANONICAL};

/// A face in canvas pixels.
#[derive(Clone)]
pub struct Head {
    pub points: Vec<[f32; 3]>,
    pub frame: HeadFrame,
    pub mouth: f32,
    pub blink: f32,
    pub smile: [f32; 2],
    pub brows: f32,
    pub id: u32,
}

impl Head {
    pub fn new(face: &Face, mirrored: bool, place: impl Fn([f32; 3]) -> [f32; 3]) -> Self {
        let points: Vec<[f32; 3]> = face.landmarks.iter().map(|p| place(*p)).collect();
        Self {
            frame: head_frame(&points, mirrored),
            points,
            mouth: face.mouth_open,
            blink: face.blink[0].max(face.blink[1]),
            smile: face.smile,
            brows: face.brows,
            id: face.id,
        }
    }

    /// What a trigger is judged by. Only a smile needs the second number. Tilt is read in
    /// the picture going out.
    pub fn value(&self, trigger: Trigger) -> [f32; 2] {
        match trigger {
            Trigger::MouthOpen => [self.mouth, 0.0],
            Trigger::Blink => [self.blink, 0.0],
            Trigger::Smile => self.smile,
            Trigger::BrowsUp => [self.brows, 0.0],
            Trigger::Tilt => [self.frame.pose().roll, 0.0],
            Trigger::Always => [1.0, 0.0],
        }
    }

    pub fn mid(&self, a: usize, b: usize) -> [f32; 2] {
        let (a, b) = (self.points[a], self.points[b]);
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    }

    /// Canvas position of a point given from `origin` in the head's own axes, in face widths.
    pub fn place(&self, origin: [f32; 3], offset: [f32; 3]) -> [f32; 3] {
        let f = &self.frame;
        let mut head = [0.0; 3];
        for (i, v) in head.iter_mut().enumerate() {
            *v =
                (f.right[i] * offset[0] + f.up[i] * offset[1] + f.forward[i] * offset[2]) * f.width;
        }
        // Head axes are y up and z to the camera; the canvas is y down.
        [
            origin[0] + head[0],
            origin[1] - head[1],
            origin[2] + head[2],
        ]
    }

    /// Landmark in canvas space with z towards the camera.
    pub fn point(&self, i: usize) -> [f32; 3] {
        let p = self.points[i];
        [p[0], p[1], -p[2]]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Warp {
    pub centre: [f32; 2],
    pub radius: f32,
    pub amount: f32,
    pub kind: u32,
    pub axis: [f32; 2],
}

impl Warp {
    /// Where the warped picture at `p` is taken from. Mirrors `fs_warp` in the shader.
    pub fn inverse(&self, p: [f32; 2]) -> [f32; 2] {
        let d = [p[0] - self.centre[0], p[1] - self.centre[1]];
        let t = d[0].hypot(d[1]) / self.radius;
        if t >= 1.0 {
            return p;
        }
        let f = (1.0 - t * t) * (1.0 - t * t);
        let c = self.centre;
        match self.kind {
            0 | 1 => {
                let sign = if self.kind == 0 { -1.0 } else { 1.0 };
                let k = 1.0 + sign * self.amount * f;
                [c[0] + d[0] * k, c[1] + d[1] * k]
            }
            2 => {
                let (sin, cos) = (self.amount * f).sin_cos();
                [
                    c[0] + d[0] * cos - d[1] * sin,
                    c[1] + d[0] * sin + d[1] * cos,
                ]
            }
            _ => {
                let along = d[0] * self.axis[0] + d[1] * self.axis[1];
                let mut out = [0.0; 2];
                for i in 0..2 {
                    let across = d[i] - self.axis[i] * along;
                    out[i] = c[i]
                        + self.axis[i] * along * (1.0 - self.amount * f)
                        + across * (1.0 - self.amount * f * 0.3);
                }
                out
            }
        }
    }

    /// Where the point `q` ends up: the inverse, solved.
    pub fn forward(&self, q: [f32; 2]) -> [f32; 2] {
        if self.kind == 2 {
            // A twirl keeps the distance to the centre, so turning back is exact.
            let back = Self {
                amount: -self.amount,
                ..*self
            };
            return back.inverse(q);
        }
        let mut p = q;
        for _ in 0..24 {
            let back = self.inverse(p);
            p = [p[0] + (q[0] - back[0]) * 0.6, p[1] + (q[1] - back[1]) * 0.6];
        }
        p
    }
}

pub fn warps(head: &Head, kind: WarpKind, amount: f32, radius: f32) -> Vec<Warp> {
    let w = head.frame.width;
    let right = [head.frame.right[0], -head.frame.right[1]];
    let warp = |centre: [f32; 2], r: f32, kind: u32, amount: f32| Warp {
        centre,
        radius: (r * radius).max(1.0),
        amount,
        kind,
        axis: right,
    };
    // The limits keep every warp from folding the picture over.
    match kind {
        WarpKind::BigEyes => [(33, 133), (362, 263)]
            .map(|(a, b)| warp(head.mid(a, b), w * 0.22, 0, amount.clamp(-0.6, 0.65)))
            .to_vec(),
        WarpKind::SmallFace => vec![warp(head.mid(1, 168), w * 0.82, 1, amount.clamp(-0.5, 0.7))],
        WarpKind::Bulge => vec![warp(head.mid(1, 4), w * 0.42, 0, amount.clamp(-0.8, 0.8))],
        WarpKind::Twirl => vec![warp(head.mid(1, 1), w * 0.62, 2, amount.clamp(-3.0, 3.0))],
        WarpKind::WideMouth => vec![warp(head.mid(13, 14), w * 0.55, 3, amount.clamp(-0.6, 0.6))],
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub alpha: f32,
}

fn vertex(position: [f32; 3], uv: [f32; 2], alpha: f32) -> Vertex {
    Vertex {
        position,
        uv,
        alpha,
    }
}

/// The face mesh plus a rounded shape for the rest of the head, to hide what is behind it.
pub fn occluder(head: &Head, out: &mut Vec<Vertex>) {
    for triangle in &CANONICAL.triangles {
        for &i in triangle {
            out.push(vertex(head.point(i as usize), [0.0; 2], 1.0));
        }
    }
    let (a, b) = (head.point(234), head.point(454));
    let origin = [
        (a[0] + b[0]) / 2.0,
        (a[1] + b[1]) / 2.0,
        (a[2] + b[2]) / 2.0,
    ];
    let centre = head.place(origin, [0.0, 0.08, -0.3]);
    const ROWS: usize = 12;
    const COLUMNS: usize = 20;
    let at = |row: usize, column: usize| {
        let lat = std::f32::consts::PI * (row as f32 / ROWS as f32 - 0.5);
        let lon = std::f32::consts::TAU * column as f32 / COLUMNS as f32;
        head.place(
            centre,
            [
                0.50 * lat.cos() * lon.sin(),
                0.66 * lat.sin(),
                0.45 * lat.cos() * lon.cos(),
            ],
        )
    };
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            for (r, c) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                out.push(vertex(at(row + r, column + c), [0.0; 2], 1.0));
            }
        }
    }
}

pub struct SpriteShape {
    pub landmark: usize,
    pub offset: [f32; 3],
    pub size: [f32; 2],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub bend: f32,
    pub flip: bool,
}

fn smoothstep(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the head is turned away: 0 for any ordinary front view (to 20 degrees), 1 from 38.
pub fn turned(head: &Head) -> f32 {
    smoothstep(20.0, 38.0, head.frame.pose().yaw.to_degrees().abs())
}

/// The convex outline of the face in the picture, anticlockwise on the screen's own axes.
pub fn outline(head: &Head) -> Vec<[f32; 2]> {
    let mut points: Vec<[f32; 2]> = head.points.iter().map(|p| [p[0], p[1]]).collect();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut hull: Vec<[f32; 2]> = Vec::new();
    // The lower chain, then the upper one.
    for half in 0..2 {
        let start = hull.len();
        for i in 0..points.len() {
            let p = points[if half == 0 { i } else { points.len() - 1 - i }];
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// How far outside the outline `p` is, in pixels; 0 or less inside.
fn beyond(outline: &[[f32; 2]], p: [f32; 2]) -> f32 {
    let mut most = f32::MIN;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        let length = x.hypot(y).max(1e-3);
        most = most.max((y * (p[0] - a[0]) - x * (p[1] - a[1])) / length);
    }
    most
}

/// What the head would hide of a flat picture worn on it, as far as a flat picture can tell:
/// how much of the point `p` of it shows.
struct Hiding {
    turned: f32,
    /// +1 when the picture's right of the head is the side turned away, else -1.
    far: f32,
    middle: [f32; 3],
    top: [f32; 3],
    outline: Vec<[f32; 2]>,
}

impl Hiding {
    fn new(head: &Head) -> Self {
        let turned = turned(head);
        let (a, b) = (head.point(234), head.point(454));
        Self {
            turned,
            far: head.frame.pose().yaw.signum(),
            middle: std::array::from_fn(|i| (a[i] + b[i]) / 2.0),
            top: head.point(10),
            outline: if turned > 0.0 {
                outline(head)
            } else {
                Vec::new()
            },
        }
    }

    /// `p` against `from`, along one of the head's axes, in face widths.
    fn along(head: &Head, axis: [f32; 3], p: [f32; 3], from: [f32; 3]) -> f32 {
        // The canvas is y down, the head's axes y up.
        let d = [p[0] - from[0], from[1] - p[1], p[2] - from[2]];
        (d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2]) / head.frame.width.max(1e-3)
    }

    /// `crown`: the picture hangs on the top of the forehead, like a hat.
    fn shows(&self, head: &Head, p: [f32; 3], crown: bool) -> f32 {
        if self.turned <= 0.0 {
            return 1.0;
        }
        let out = self.far * Self::along(head, head.frame.right, p, self.middle);
        // Hats and ears stand above the head, where it hides nothing of them.
        let low = if crown {
            smoothstep(0.15, 0.3, -Self::along(head, head.frame.up, p, self.top))
        } else {
            1.0
        };
        // Past half a face to the far side is behind the head.
        let behind = smoothstep(0.5, 0.6, out);
        // And nothing hangs in the air past the far profile.
        let past = smoothstep(0.1, 0.2, out)
            * smoothstep(
                0.0,
                0.07 * head.frame.width,
                beyond(&self.outline, [p[0], p[1]]),
            );
        1.0 - self.turned * low * behind.max(past)
    }
}

/// A flat or bent rectangle hung on a landmark.
pub fn sprite(head: &Head, shape: &SpriteShape, alpha: f32, out: &mut Vec<Vertex>) {
    let anchor = head.point(shape.landmark);
    let centre = head.place(anchor, shape.offset);
    let (sy, cy) = shape.yaw.to_radians().sin_cos();
    let (sp, cp) = shape.pitch.to_radians().sin_cos();
    let (sr, cr) = shape.roll.to_radians().sin_cos();
    // Roll, then pitch, then yaw, in head axes.
    let turn = |[x, y, z]: [f32; 3]| {
        let (x, y) = (x * cr - y * sr, x * sr + y * cr);
        let (y, z) = (y * cp - z * sp, y * sp + z * cp);
        [x * cy + z * sy, y, -x * sy + z * cy]
    };
    let hiding = Hiding::new(head);
    // A picture laid along the side of the head, such as the arm of a pair of glasses.
    let sideways = (shape.yaw.abs() - 90.0).abs() < 30.0;
    // What stands out in front of the face (a nose, a lens) comes in as the head turns, or it
    // floats beside it. Its depth is kept, so it is hidden by the same things.
    let mut pull = [0.0; 2];
    if shape.landmark != 10 && shape.offset[2] > 0.0 && hiding.turned > 0.0 {
        let near = head.place(anchor, [0.0, 0.0, shape.offset[2] * 0.8 * hiding.turned]);
        pull = [near[0] - anchor[0], near[1] - anchor[1]];
    }
    let bent = shape.bend > 0.0;
    let columns = if bent || sideways || hiding.turned > 0.0 {
        24
    } else {
        1
    };
    let rows = if hiding.turned > 0.0 { 12 } else { 1 };
    let bend = shape.bend.to_radians();
    let at = |column: usize, row: usize| {
        let u = column as f32 / columns as f32;
        let v = row as f32 / rows as f32;
        let x = (u - 0.5) * shape.size[0];
        let y = (0.5 - v) * shape.size[1];
        let (x, z) = if bent {
            let radius = shape.size[0] / bend;
            let angle = x / radius;
            (radius * angle.sin(), radius * (angle.cos() - 1.0))
        } else {
            (x, 0.0)
        };
        let u = if shape.flip { 1.0 - u } else { u };
        let mut p = head.place(centre, turn([x, y, z]));
        // Hidden or not is judged where it is drawn.
        p[0] -= pull[0];
        p[1] -= pull[1];
        let mut shows = hiding.shows(head, p, shape.landmark == 10);
        if sideways {
            // Gone by the ear, where hair would be over it; the far one goes with the turn.
            let half = (shape.size[0] / 2.0).max(1e-3);
            let ahead = Hiding::along(head, head.frame.forward, p, centre) / half;
            shows = smoothstep(-0.8, 0.2, ahead);
            if Hiding::along(head, head.frame.right, centre, hiding.middle) * hiding.far > 0.0 {
                shows *= 1.0 - hiding.turned;
            }
        }
        vertex(p, [u, v], alpha * shows)
    };
    for row in 0..rows {
        for column in 0..columns {
            for (c, r) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0)] {
                out.push(at(column + c, row + r));
            }
        }
    }
}

/// The face mesh with the canonical texture layout, faded where it turns away.
pub fn paint(head: &Head, alpha: f32, out: &mut Vec<Vertex>) {
    let mut facing = vec![0.0f32; CANONICAL.uvs.len()];
    let mut normals = vec![[0.0f32; 3]; CANONICAL.uvs.len()];
    for t in &CANONICAL.triangles {
        let [a, b, c] = t.map(|i| head.point(i as usize));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for &i in t {
            for k in 0..3 {
                normals[i as usize][k] += n[k];
            }
        }
    }
    // Winding decides the sign; the nose tip faces the camera.
    let sign = normals[1][2].signum();
    for (f, n) in facing.iter_mut().zip(&normals) {
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        *f = (sign * n[2] / length * 3.0).clamp(0.0, 1.0);
    }
    for t in &CANONICAL.triangles {
        for &i in t {
            let i = i as usize;
            out.push(vertex(head.point(i), CANONICAL.uvs[i], alpha * facing[i]));
        }
    }
}

/// A rectangle of the picture itself: x, y, width, height.
pub fn rectangle([x, y, w, h]: [f32; 4], alpha: f32, out: &mut Vec<Vertex>) {
    for (u, v) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0)] {
        let (u, v) = (u as f32, v as f32);
        out.push(vertex([x + u * w, y + v * h, 0.0], [u, v], alpha));
    }
}

/// The oval of a face for its light: centre, half width, half height, and the direction of
/// its width, pointing to the right of the picture.
pub fn face_ellipse(head: &Head) -> [f32; 8] {
    let centre = head.mid(10, 152);
    let half = |a: usize, b: usize| {
        let (a, b) = (head.points[a], head.points[b]);
        ((a[0] - b[0]).hypot(a[1] - b[1]) / 2.0).max(1.0)
    };
    let tall = half(10, 152);
    // Across the line from forehead to chin, so a turned head keeps its own oval.
    let (top, chin) = (head.points[10], head.points[152]);
    let down = [chin[0] - top[0], chin[1] - top[1]];
    let length = down[0].hypot(down[1]).max(1e-3);
    let across = [down[1] / length, -down[0] / length];
    let across = if across[0] < 0.0 {
        [-across[0], -across[1]]
    } else {
        across
    };
    [
        centre[0],
        centre[1],
        half(234, 454) * 1.1,
        tall * 1.08,
        across[0],
        across[1],
        0.0,
        0.0,
    ]
}

/// A square facing the camera.
pub fn billboard(centre: [f32; 2], side: f32, angle: f32, alpha: f32, out: &mut Vec<Vertex>) {
    let (sin, cos) = angle.sin_cos();
    for (u, v) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0)] {
        let (x, y) = ((u as f32 - 0.5) * side, (v as f32 - 0.5) * side);
        out.push(vertex(
            [
                centre[0] + x * cos - y * sin,
                centre[1] + x * sin + y * cos,
                0.0,
            ],
            [u as f32, v as f32],
            alpha,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use open_camera_face::Face;

    /// The canonical face, turned `yaw` degrees to the picture's right.
    fn head(yaw: f32) -> Head {
        let (sin, cos) = yaw.to_radians().sin_cos();
        let points = CANONICAL
            .positions
            .iter()
            .map(|p| {
                let [x, y, z] = [p[0] * 10.0, p[1] * 10.0, p[2] * 10.0];
                [200.0 + x * cos + z * sin, 200.0 - y, -(-x * sin + z * cos)]
            })
            .collect();
        let face = Face::from_landmarks(0, points);
        Head::new(&face, false, |p| p)
    }

    fn shape(landmark: usize, offset: [f32; 3], size: [f32; 2], yaw: f32) -> SpriteShape {
        SpriteShape {
            landmark,
            offset,
            size,
            yaw,
            pitch: 0.0,
            roll: 0.0,
            bend: 0.0,
            flip: false,
        }
    }

    fn drawn(head: &Head, shape: &SpriteShape) -> Vec<Vertex> {
        let mut out = Vec::new();
        sprite(head, shape, 1.0, &mut out);
        out
    }

    #[test]
    fn a_front_view_is_hidden_no_more_than_before() {
        for yaw in [0.0, 10.0, -19.0] {
            let head = head(yaw);
            assert_eq!(turned(&head), 0.0, "{yaw}");
            let flat = drawn(&head, &shape(168, [0.0, 0.0, 0.09], [1.5, 0.4], 0.0));
            assert_eq!(flat.len(), 6, "{yaw}: nothing cut up");
            assert!(flat.iter().all(|v| v.alpha == 1.0));
            assert_eq!(
                flat[0].position,
                head.place(
                    head.place(head.point(168), [0.0, 0.0, 0.09]),
                    [-0.75, 0.2, 0.0],
                )
            );
        }
    }

    #[test]
    fn a_turned_head_hides_the_far_side_and_keeps_the_near_one() {
        // Wider than the face, below eye height: like the cups of headphones.
        for yaw in [40.0_f32, -40.0] {
            let head = head(yaw);
            assert_eq!(turned(&head), 1.0);
            let wide = drawn(&head, &shape(10, [0.0, -0.6, 0.0], [1.6, 0.3], 0.0));
            let ends = |u: f32| {
                let all: Vec<f32> = wide
                    .iter()
                    .filter(|v| v.uv[0] == u)
                    .map(|v| v.alpha)
                    .collect();
                all.iter().sum::<f32>() / all.len() as f32
            };
            let (near, far) = if yaw > 0.0 { (0.0, 1.0) } else { (1.0, 0.0) };
            assert_eq!(ends(near), 1.0, "{yaw}");
            assert!(ends(far) < 0.05, "{yaw}: {}", ends(far));
            // A hat above the forehead is left whole.
            let hat = drawn(&head, &shape(10, [0.0, 0.5, 0.0], [1.6, 0.4], 0.0));
            assert!(hat.iter().all(|v| v.alpha == 1.0), "{yaw}");
        }
    }

    #[test]
    fn the_far_lens_of_glasses_stops_at_the_profile() {
        for yaw in [40.0_f32, -40.0] {
            let head = head(yaw);
            let lenses = SpriteShape {
                bend: 28.0,
                ..shape(168, [0.0, -0.035, 0.09], [1.02, 0.4], 0.0)
            };
            let edge = outline(&head);
            let side = yaw.signum();
            let middle = head.mid(234, 454);
            let mut gone = 0;
            for v in drawn(&head, &lenses) {
                let p = [v.position[0], v.position[1]];
                let far = side * (p[0] - middle[0]) > 0.0;
                // Past half a face to the far side is behind the head, rim or not.
                let at = head.point(234).map(|c| c / 2.0);
                let from: [f32; 3] = std::array::from_fn(|i| at[i] + head.point(454)[i] / 2.0);
                let out = side * Hiding::along(&head, head.frame.right, v.position, from);
                // Within a fifth of a face of the middle nothing is cut: noses sit there.
                if far && out > 0.2 && beyond(&edge, p) > 0.1 * head.frame.width {
                    assert!(v.alpha < 0.05, "{yaw}: {} past the profile", v.alpha);
                    gone += 1;
                }
                if !far || (beyond(&edge, p) <= 0.0 && out <= 0.5) {
                    assert!(v.alpha > 0.95, "{yaw}: {} on the face", v.alpha);
                }
            }
            assert!(gone > 0, "{yaw}: the far lens does reach past the profile");
        }
    }

    #[test]
    fn the_arm_of_a_pair_of_glasses_fades_towards_the_ear() {
        let arm = drawn(
            &head(0.0),
            &shape(168, [0.5, 0.0, -0.22], [0.6, 0.14], 90.0),
        );
        let at = |u: f32| arm.iter().find(|v| v.uv[0] == u).unwrap().alpha;
        assert_eq!((at(0.0), at(1.0)), (1.0, 0.0));
    }

    #[test]
    fn a_warped_point_maps_back_to_where_it_came_from() {
        for (kind, amount) in [(0, 0.65), (1, 0.7), (2, 2.0), (3, 0.6)] {
            let warp = Warp {
                centre: [100.0, 100.0],
                radius: 80.0,
                amount,
                kind,
                axis: [1.0, 0.0],
            };
            for q in [[100.0, 100.0], [120.0, 90.0], [60.0, 130.0], [300.0, 10.0]] {
                let back = warp.inverse(warp.forward(q));
                assert!(
                    (back[0] - q[0]).hypot(back[1] - q[1]) < 0.5,
                    "kind {kind}: {q:?} -> {back:?}"
                );
            }
        }
    }
}
