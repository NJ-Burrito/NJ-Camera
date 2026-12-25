//! The NJ mark, the signature and the small icons.

use super::theme::{INK, TEAL};
use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// Cuts a simple outline, hollow corners and all, into triangles.
pub fn triangulate(points: &[Pos2]) -> Vec<[usize; 3]> {
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
    let area: f32 = (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let turn = area.signum();
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
            let [pa, pb, pc] = [points[a], points[b], points[c]];
            cross(pa, pb, pc) * turn > 0.0
                && left.iter().all(|&j| {
                    j == a
                        || j == b
                        || j == c
                        || [(pa, pb), (pb, pc), (pc, pa)]
                            .iter()
                            .any(|&(u, v)| cross(u, v, points[j]) * turn < 0.0)
                })
        });
        let Some(i) = ear else { break };
        triangles.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    if left.len() == 3 {
        triangles.push([left[0], left[1], left[2]]);
    }
    triangles
}

pub fn polygon(painter: &Painter, points: Vec<Pos2>, color: Color32) {
    let mut mesh = Mesh::default();
    for p in &points {
        mesh.colored_vertex(*p, color);
    }
    for [a, b, c] in triangulate(&points) {
        mesh.add_triangle(a as u32, b as u32, c as u32);
    }
    painter.add(Shape::mesh(mesh));
    // A hair line softens the edges the mesh leaves hard.
    painter.add(Shape::closed_line(points, Stroke::new(0.6, color)));
}

fn cubic(out: &mut Vec<Pos2>, a: Pos2, b: Pos2, c: Pos2, d: Pos2) {
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        out.push(pos2(
            w[0] * a.x + w[1] * b.x + w[2] * c.x + w[3] * d.x,
            w[0] * a.y + w[1] * b.y + w[2] * c.y + w[3] * d.y,
        ));
    }
}

/// The folded NJ mark, drawn on a sheet of 292 x 284 starting at (105, 108).
fn nj_shapes() -> [(Vec<Pos2>, Color32); 5] {
    let p = |list: &[(f32, f32)]| list.iter().map(|&(x, y)| pos2(x, y)).collect::<Vec<_>>();
    let mut j = p(&[(395.0, 108.0), (395.0, 292.0)]);
    cubic(
        &mut j,
        pos2(395.0, 292.0),
        pos2(395.0, 354.0),
        pos2(335.0, 380.0),
        pos2(289.0, 354.0),
    );
    j.push(pos2(306.0, 314.0));
    cubic(
        &mut j,
        pos2(306.0, 314.0),
        pos2(332.0, 326.0),
        pos2(352.0, 312.0),
        pos2(352.0, 290.0),
    );
    j.push(pos2(352.0, 152.0));
    [
        (
            p(&[
                (105.0, 108.0),
                (123.0, 108.0),
                (149.0, 222.0),
                (149.0, 392.0),
                (105.0, 392.0),
            ]),
            INK,
        ),
        (
            p(&[
                (122.0, 108.0),
                (140.0, 108.0),
                (236.0, 298.0),
                (257.0, 392.0),
                (233.0, 392.0),
                (149.0, 224.0),
            ]),
            TEAL,
        ),
        (
            p(&[
                (236.0, 108.0),
                (279.0, 152.0),
                (279.0, 392.0),
                (257.0, 392.0),
                (236.0, 298.0),
            ]),
            INK,
        ),
        (
            p(&[
                (236.0, 108.0),
                (395.0, 108.0),
                (352.0, 152.0),
                (279.0, 152.0),
            ]),
            TEAL,
        ),
        (j, INK),
    ]
}

pub fn nj(painter: &Painter, rect: Rect) {
    let k = rect.width() / 292.0;
    for (points, color) in nj_shapes() {
        let placed = points
            .iter()
            .map(|p| rect.min + vec2(p.x - 105.0, p.y - 108.0) * k)
            .collect();
        polygon(painter, placed, color);
    }
}

/// The owner's signature, from its strokes: (width on the sheet, points).
fn signature_strokes() -> Vec<(f32, Vec<Pos2>)> {
    include_str!("../../assets/signature.svg")
        .split("<path ")
        .skip(1)
        .filter_map(|tag| {
            let attribute = |name: &str| {
                let from = tag.find(&format!(" {name}=\""))? + name.len() + 3;
                tag[from..].split('"').next()
            };
            let width = attribute("stroke-width")
                .and_then(|w| w.parse().ok())
                .unwrap_or(7.0);
            let d = attribute("d")?;
            let mut points = Vec::new();
            for part in d.split_inclusive(['M', 'C']) {
                let numbers: Vec<f32> = part
                    .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                    .filter_map(|n| n.parse().ok())
                    .collect();
                if points.is_empty() {
                    if let [x, y, ..] = numbers[..] {
                        points.push(pos2(x, y));
                    }
                    continue;
                }
                for c in numbers.as_chunks::<6>().0 {
                    let a = *points.last()?;
                    cubic(
                        &mut points,
                        a,
                        pos2(c[0], c[1]),
                        pos2(c[2], c[3]),
                        pos2(c[4], c[5]),
                    );
                }
            }
            (points.len() > 1).then_some((width, points))
        })
        .collect()
}

pub struct Signature(Vec<(f32, Vec<Pos2>)>);

impl Default for Signature {
    fn default() -> Self {
        Self(signature_strokes())
    }
}

impl Signature {
    /// As far as the pen has got: 0 is a blank sheet, 1 the whole signature.
    pub fn draw(&self, painter: &Painter, rect: Rect, written: f32) {
        let k = rect.width() / 1340.0;
        let all: usize = self.0.iter().map(|s| s.1.len()).sum();
        let mut left = (all as f32 * written.clamp(0.0, 1.0)).ceil() as usize;
        for (width, points) in &self.0 {
            let now = left.min(points.len());
            left -= now;
            if now < 2 {
                continue;
            }
            let line = points[..now]
                .iter()
                .map(|p| rect.min + vec2(p.x - 121.0, p.y - 290.0) * k)
                .collect();
            painter.add(Shape::line(
                line,
                Stroke::new((width * k * 1.6).max(0.8), INK),
            ));
        }
    }
}

/// A screen with a second one behind it, for Sources.
pub fn sources_icon(painter: &Painter, center: Pos2) {
    let s = Stroke::new(3.0, INK);
    let at = |x: f32, y: f32| center + vec2(x - 20.0, y - 19.0);
    painter.line(
        vec![
            at(11.0, 8.0),
            at(11.0, 3.0),
            at(37.0, 3.0),
            at(37.0, 21.0),
            at(32.0, 21.0),
        ],
        s,
    );
    painter.rect_stroke(
        Rect::from_min_max(at(3.0, 11.0), at(29.0, 31.0)),
        3,
        s,
        eframe::egui::StrokeKind::Middle,
    );
    painter.circle_filled(at(16.0, 21.0), 4.0, INK);
}

/// Crop corners, for Frame.
pub fn frame_icon(painter: &Painter, center: Pos2) {
    let s = Stroke::new(3.0, INK);
    let at = |x: f32, y: f32| center + vec2(x - 19.0, y - 19.0);
    painter.line(vec![at(9.0, 1.0), at(9.0, 29.0), at(37.0, 29.0)], s);
    painter.line(vec![at(1.0, 9.0), at(29.0, 9.0), at(29.0, 37.0)], s);
}

/// Two sliders, for Picture.
pub fn picture_icon(painter: &Painter, center: Pos2) {
    let s = Stroke::new(3.0, INK);
    let at = |x: f32, y: f32| center + vec2(x - 20.0, y - 20.0);
    for (from, to, y) in [
        (3.0, 23.0, 11.0),
        (31.0, 37.0, 11.0),
        (3.0, 9.0, 29.0),
        (17.0, 37.0, 29.0),
    ] {
        painter.line_segment([at(from, y), at(to, y)], s);
    }
    painter.circle_stroke(at(27.0, 11.0), 4.5, s);
    painter.circle_stroke(at(13.0, 29.0), 4.5, s);
}

pub fn eye(painter: &Painter, center: Pos2, on: bool, color: Color32) {
    let s = Stroke::new(1.4, color);
    let lid = |side: f32| {
        (0..=8)
            .map(|i| {
                let x = i as f32 - 4.0;
                center + vec2(x * 2.0, side * (1.0 - (x / 4.0).powi(2)) * 4.5)
            })
            .collect::<Vec<_>>()
    };
    painter.line(lid(1.0), s);
    painter.line(lid(-1.0), s);
    painter.circle_filled(center, 2.0, color);
    if !on {
        painter.line_segment([center + vec2(-7.0, 6.0), center + vec2(7.0, -6.0)], s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_the_mark_is_filled_exactly() {
        let area = |p: &[Pos2]| {
            (0..p.len())
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    a.x * b.y - b.x * a.y
                })
                .sum::<f32>()
                .abs()
                / 2.0
        };
        for (points, _) in nj_shapes() {
            let filled: f32 = triangulate(&points)
                .iter()
                .map(|t| area(&t.map(|i| points[i])))
                .sum();
            assert!(
                (filled - area(&points)).abs() < 1.0,
                "{filled} {}",
                area(&points)
            );
        }
    }

    #[test]
    fn the_signature_has_all_its_strokes() {
        assert_eq!(Signature::default().0.len(), 18);
    }
}
