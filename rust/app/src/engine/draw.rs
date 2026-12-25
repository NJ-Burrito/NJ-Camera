//! The stand-in pixel work: shapes, the demo person, the drawn pieces and the colour controls.
//! `crates/render` and `crates/face` replace all of this at the merge.

use super::{EffectInfo, Group, ParamSpec};
use crate::model::Piece;
use open_camera_effect_core::{EffectPack, EffectSettings, RgbFrame};

type P = [f32; 2];
type Rgb = [u8; 3];

const NIGHT: Rgb = [0x13, 0x10, 0x0E];
const INK: Rgb = [0xF3, 0xEE, 0xE7];
const AMBER: Rgb = [0xF2, 0xA9, 0x3B];
const TEAL: Rgb = [0x2C, 0x5F, 0x5A];
const BURGUNDY: Rgb = [0x4A, 0x17, 0x1F];
const HAIR: Rgb = [0x24, 0x18, 0x14];
const SKIN: Rgb = [0xD7, 0x9B, 0x74];
const SHADE: Rgb = [0xBF, 0x80, 0x58];

/// Where the face is. The drawings are made on a 400 x 400 sheet with the head at (200, 200)
/// and 70 units from its middle to its edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub center: P,
    pub half: f32,
}

impl Face {
    fn at(&self, p: P) -> P {
        let k = self.half / 70.0;
        [
            self.center[0] + (p[0] - 200.0) * k,
            self.center[1] + (p[1] - 200.0) * k,
        ]
    }
    fn len(&self, v: f32) -> f32 {
        v * self.half / 70.0
    }
}

enum Shape {
    Ellipse(P, P),
    /// Centre, radius, line width.
    Ring(P, f32, f32),
    Line(Vec<P>, f32),
    Poly(Vec<P>),
}

impl Shape {
    fn bounds(&self) -> [f32; 4] {
        let around = |pts: &[P], pad: f32| {
            pts.iter()
                .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| {
                    [
                        b[0].min(p[0] - pad),
                        b[1].min(p[1] - pad),
                        b[2].max(p[0] + pad),
                        b[3].max(p[1] + pad),
                    ]
                })
        };
        match self {
            Self::Ellipse(c, r) => [c[0] - r[0], c[1] - r[1], c[0] + r[0], c[1] + r[1]],
            Self::Ring(c, r, w) => around(&[*c], r + w / 2.0),
            Self::Line(p, w) => around(p, w / 2.0),
            Self::Poly(p) => around(p, 0.0),
        }
    }

    /// Distance to the edge, negative inside.
    fn distance(&self, p: P) -> f32 {
        let segment = |a: P, b: P| {
            let ab = [b[0] - a[0], b[1] - a[1]];
            let ap = [p[0] - a[0], p[1] - a[1]];
            let len = ab[0] * ab[0] + ab[1] * ab[1];
            let t = if len > 0.0 {
                ((ap[0] * ab[0] + ap[1] * ab[1]) / len).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
        };
        match self {
            Self::Ellipse(c, r) => {
                (((p[0] - c[0]) / r[0]).hypot((p[1] - c[1]) / r[1]) - 1.0) * r[0].min(r[1])
            }
            Self::Ring(c, r, w) => ((p[0] - c[0]).hypot(p[1] - c[1]) - r).abs() - w / 2.0,
            Self::Line(pts, w) => {
                pts.windows(2)
                    .map(|s| segment(s[0], s[1]))
                    .fold(f32::MAX, f32::min)
                    - w / 2.0
            }
            // Filled by `scan` instead.
            Self::Poly(_) => f32::MAX,
        }
    }
}

/// How much of each pixel of row `y`, from column `x0`, lies inside the outline: four lines
/// across the row, with exact ends.
fn scan(points: &[P], y: usize, x0: usize, row: &mut [f32]) {
    row.fill(0.0);
    let mut crossings = Vec::new();
    for sub in 0..4 {
        let line = y as f32 + (sub as f32 + 0.5) / 4.0;
        crossings.clear();
        let mut last = points[points.len() - 1];
        for &q in points {
            if (q[1] > line) != (last[1] > line) {
                crossings.push((last[0] - q[0]) * (line - q[1]) / (last[1] - q[1]) + q[0]);
            }
            last = q;
        }
        crossings.sort_by(f32::total_cmp);
        for &[from, to] in crossings.as_chunks::<2>().0 {
            let from = (from - x0 as f32).max(0.0);
            let to = (to - x0 as f32).min(row.len() as f32);
            if to <= from {
                continue;
            }
            for (i, cover) in row
                .iter_mut()
                .enumerate()
                .take(to.ceil() as usize)
                .skip(from as usize)
            {
                *cover += (to.min(i as f32 + 1.0) - from.max(i as f32)) * 0.25;
            }
        }
    }
}

/// A list of shapes to paint, in the drawing sheet's units.
struct Sheet<'a> {
    frame: &'a mut RgbFrame,
    face: Face,
    alpha: f32,
    mask: Option<&'a mut [u8]>,
}

impl Sheet<'_> {
    fn paint(&mut self, shape: Shape, color: Rgb, alpha: f32) {
        let alpha = alpha * self.alpha;
        let (w, h) = (self.frame.width as usize, self.frame.height as usize);
        let b = shape.bounds();
        let x0 = (b[0] - 1.0).floor().max(0.0) as usize;
        let y0 = (b[1] - 1.0).floor().max(0.0) as usize;
        let x1 = ((b[2] + 1.0).ceil().max(0.0) as usize).min(w);
        let y1 = ((b[3] + 1.0).ceil().max(0.0) as usize).min(h);
        if x0 >= x1 {
            return;
        }
        let mut row = vec![0.0f32; x1 - x0];
        for y in y0..y1 {
            match &shape {
                // Outlines are filled by scanning: the cost grows with the area, not with
                // the area times the number of edges.
                Shape::Poly(points) => scan(points, y, x0, &mut row),
                _ => {
                    for (i, cover) in row.iter_mut().enumerate() {
                        let p = [(x0 + i) as f32 + 0.5, y as f32 + 0.5];
                        *cover = (0.5 - shape.distance(p)).clamp(0.0, 1.0);
                    }
                }
            }
            for (i, &cover) in row.iter().enumerate() {
                if cover <= 0.0 {
                    continue;
                }
                let at = y * w + x0 + i;
                blend(
                    &mut self.frame.pixels[at * 3..at * 3 + 3],
                    color,
                    cover * alpha,
                );
                if let Some(mask) = self.mask.as_deref_mut() {
                    mask[at] = mask[at].max((cover * alpha * 255.0) as u8);
                }
            }
        }
    }
    fn map(&self, pts: &[P]) -> Vec<P> {
        pts.iter().map(|p| self.face.at(*p)).collect()
    }
    fn oval(&mut self, c: P, r: P, color: Rgb, alpha: f32) {
        let s = Shape::Ellipse(self.face.at(c), [self.face.len(r[0]), self.face.len(r[1])]);
        self.paint(s, color, alpha);
    }
    fn ring(&mut self, c: P, r: f32, width: f32, color: Rgb) {
        let s = Shape::Ring(self.face.at(c), self.face.len(r), self.face.len(width));
        self.paint(s, color, 1.0);
    }
    fn line(&mut self, pts: &[P], width: f32, color: Rgb, alpha: f32) {
        let s = Shape::Line(self.map(pts), self.face.len(width));
        self.paint(s, color, alpha);
    }
    fn poly(&mut self, pts: &[P], color: Rgb, alpha: f32) {
        let s = Shape::Poly(self.map(pts));
        self.paint(s, color, alpha);
    }
}

fn blend(px: &mut [u8], color: Rgb, a: f32) {
    let a = a.clamp(0.0, 1.0);
    for (p, c) in px.iter_mut().zip(color) {
        *p = (f32::from(*p) + (f32::from(c) - f32::from(*p)) * a + 0.5) as u8;
    }
}

/// Points along a chain of cubic curves: a start, then three points for each curve.
fn bez(points: &[P]) -> Vec<P> {
    let mut out = vec![points[0]];
    let mut a = points[0];
    for c in points[1..].as_chunks::<3>().0 {
        for i in 1..=12 {
            let t = i as f32 / 12.0;
            let u = 1.0 - t;
            let f = |k: usize| {
                u * u * u * a[k]
                    + 3.0 * u * u * t * c[0][k]
                    + 3.0 * u * t * t * c[1][k]
                    + t * t * t * c[2][k]
            };
            out.push([f(0), f(1)]);
        }
        a = c[2];
    }
    out
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> [P; 4] {
    [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn fill_rect(frame: &mut RgbFrame, x: f32, y: f32, w: f32, h: f32, color: Rgb) {
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let (x0, x1) = (x.clamp(0.0, fw) as usize, (x + w).clamp(0.0, fw) as usize);
    for row in y.clamp(0.0, fh) as usize..(y + h).clamp(0.0, fh) as usize {
        let o = row * frame.width as usize * 3;
        for px in frame.pixels[o + x0 * 3..o + x1 * 3].as_chunks_mut::<3>().0 {
            px.copy_from_slice(&color);
        }
    }
}

pub fn blank(width: u32, height: u32, color: Rgb) -> RgbFrame {
    RgbFrame {
        width,
        height,
        pixels: color.repeat(width as usize * height as usize),
    }
}

/// A drawn person in a drawn room, moving a little. Also returns where they are.
pub fn demo(t: f32) -> (RgbFrame, Vec<u8>, Face) {
    let (w, h) = (1280, 720);
    let mut frame = blank(w, h, [0x6E, 0x8B, 0x86]);
    let dark = [0x4E, 0x67, 0x63];
    // The room: a window on the left, a shelf on the right.
    fill_rect(&mut frame, 90.0, 0.0, 300.0, 390.0, dark);
    fill_rect(&mut frame, 124.0, 30.0, 232.0, 328.0, [0xA9, 0xC4, 0xBC]);
    fill_rect(&mut frame, 231.0, 30.0, 17.0, 328.0, dark);
    fill_rect(&mut frame, 124.0, 196.0, 232.0, 17.0, dark);
    fill_rect(&mut frame, 930.0, 250.0, 280.0, 26.0, dark);
    for (x, y, bw, c) in [
        (955.0, 126.0, 38.0, [0xB8, 0x54, 0x3A]),
        (1003.0, 148.0, 32.0, INK),
        (1045.0, 112.0, 46.0, [0xD9, 0xA4, 0x41]),
    ] {
        fill_rect(&mut frame, x, y, bw, 250.0 - y, c);
    }
    let sway = [(t * 0.8).sin() * 18.0, (t * 1.3).sin() * 8.0];
    let face = Face {
        center: [640.0 + sway[0], 446.0 + sway[1]],
        half: 178.0,
    };
    let mut mask = vec![0; (w * h) as usize];
    let mut s = Sheet {
        frame: &mut frame,
        face,
        alpha: 1.0,
        mask: Some(&mut mask),
    };
    // Shoulders, neck, hair, ears, face.
    let shoulders = bez(&[
        [52.0, 460.0],
        [58.0, 330.0],
        [112.0, 310.0],
        [160.0, 300.0],
        [186.0, 300.0],
        [213.0, 300.0],
        [240.0, 300.0],
        [288.0, 310.0],
        [342.0, 330.0],
        [348.0, 460.0],
    ]);
    s.poly(&shoulders, [0xE9, 0xE3, 0xD8], 1.0);
    s.poly(&rect(166.0, 262.0, 68.0, 52.0), SHADE, 1.0);
    for c in [
        [128.0, 150.0, 30.0],
        [136.0, 116.0, 32.0],
        [160.0, 88.0, 33.0],
        [196.0, 74.0, 35.0],
        [232.0, 82.0, 33.0],
        [260.0, 106.0, 32.0],
        [274.0, 142.0, 29.0],
        [176.0, 112.0, 30.0],
        [222.0, 110.0, 30.0],
        [150.0, 132.0, 24.0],
        [250.0, 128.0, 24.0],
    ] {
        s.oval([c[0], c[1]], [c[2], c[2]], HAIR, 1.0);
    }
    for x in [124.0, 276.0] {
        s.oval([x, 204.0], [13.0, 21.0], SHADE, 1.0);
    }
    s.poly(
        &bez(&[
            [130.0, 176.0],
            [130.0, 128.0],
            [270.0, 128.0],
            [270.0, 176.0],
            [274.0, 250.0],
            [246.0, 292.0],
            [200.0, 292.0],
            [154.0, 292.0],
            [126.0, 250.0],
            [130.0, 176.0],
        ]),
        SKIN,
        1.0,
    );
    s.poly(
        &bez(&[
            [128.0, 184.0],
            [124.0, 128.0],
            [160.0, 120.0],
            [200.0, 122.0],
            [240.0, 120.0],
            [276.0, 128.0],
            [272.0, 184.0],
            [262.0, 152.0],
            [240.0, 146.0],
            [200.0, 147.0],
            [160.0, 146.0],
            [138.0, 152.0],
            [128.0, 184.0],
        ]),
        HAIR,
        1.0,
    );
    let blink = if (t % 4.0) > 3.85 { 0.15 } else { 1.0 };
    for x in [168.0, 232.0] {
        s.oval([x, 196.0], [13.0, 9.0 * blink], INK, 1.0);
        s.oval([x, 196.0], [7.0, 7.0 * blink], [0x3A, 0x24, 0x18], 1.0);
        s.oval([x + 2.4, 193.4], [2.2, 2.2 * blink], INK, 1.0);
        let lid = bez(&[
            [x - 14.0, 193.0],
            [x - 5.0, 182.0],
            [x + 5.0, 182.0],
            [x + 14.0, 193.0],
        ]);
        s.line(&lid, 3.4, HAIR, 1.0);
    }
    for brow in [[150.0, 172.0, 184.0, 170.0], [216.0, 170.0, 250.0, 172.0]] {
        s.line(
            &[
                [brow[0], brow[1]],
                [(brow[0] + brow[2]) / 2.0, 164.0],
                [brow[2], brow[3]],
            ],
            7.0,
            HAIR,
            1.0,
        );
    }
    s.line(
        &[
            [200.0, 200.0],
            [188.0, 236.0],
            [197.0, 243.0],
            [211.0, 238.0],
        ],
        4.0,
        [0xA9, 0x68, 0x3F],
        1.0,
    );
    let mouth = bez(&[
        [174.0, 258.0],
        [192.0, 272.0],
        [210.0, 272.0],
        [228.0, 256.0],
    ]);
    s.line(&mouth, 5.5, [0x7E, 0x3B, 0x2C], 1.0);
    (frame, mask, face)
}

/// What an effect may use besides the picture itself.
pub struct Around<'a> {
    pub face: Option<Face>,
    /// 255 where the person is, for effects that change the room.
    pub person: Option<&'a [u8]>,
}

fn slider(key: &str, label: &str, min: f32, max: f32, default: f32) -> ParamSpec {
    ParamSpec {
        key: key.into(),
        label: label.into(),
        min,
        max,
        default,
    }
}

fn choice(label: &str, names: &[&str]) -> ParamSpec {
    slider("colour", label, 0.0, names.len() as f32 - 1.0, 0.0)
}

/// `drawn` pieces need to know where the face is, so only the demo camera offers them.
pub fn catalog(drawn: bool, pack: &EffectPack) -> Vec<EffectInfo> {
    let effect = |id: &str, name: &str, group, params: Vec<ParamSpec>| EffectInfo {
        id: id.into(),
        name: name.into(),
        group,
        tags: Vec::new(),
        description: String::new(),
        params,
        hint: None,
    };
    let fit = || {
        vec![
            slider("size", "Size", 0.6, 1.5, 1.0),
            slider("height", "Height", -40.0, 40.0, 0.0),
        ]
    };
    let mut list = Vec::new();
    if drawn {
        let mut hat = fit();
        hat.push(choice("Colour", &["Wine", "Teal", "Night"]));
        let mut glasses = fit();
        glasses.push(choice("Frames", &["Night", "Amber", "Teal"]));
        glasses.push(slider("tint", "Lens tint", 0.0, 0.8, 0.16));
        list.extend([
            effect("fox", "Fox", Group::Head, fit()),
            effect("crown", "Crown", Group::Head, fit()),
            effect(
                "eyes",
                "Big eyes",
                Group::Shape,
                vec![slider("amount", "Amount", 0.0, 1.0, 0.7)],
            ),
            effect("paint", "War paint", Group::Face, fit()),
            effect("moustache", "Moustache", Group::Face, fit()),
            effect(
                "sparks",
                "Sparks",
                Group::Colour,
                vec![slider("size", "Size", 0.6, 1.5, 1.0)],
            ),
            effect("headset", "Headset", Group::Head, fit()),
        ]);
        list.push(effect(
            "silver",
            "Silver",
            Group::Colour,
            vec![slider("contrast", "Contrast", 0.8, 1.6, 1.15)],
        ));
        list.extend([
            effect(
                "night",
                "Night sky",
                Group::Room,
                vec![slider("stars", "Stars", 0.0, 1.0, 0.6)],
            ),
            effect(
                "seaside",
                "Seaside",
                Group::Room,
                vec![slider("sun", "Sun height", -60.0, 60.0, 0.0)],
            ),
            effect("glasses", "Round glasses", Group::Face, glasses),
            effect("hat", "Wide hat", Group::Head, hat),
        ]);
    } else {
        list.push(effect(
            "silver",
            "Silver",
            Group::Colour,
            vec![slider("contrast", "Contrast", 0.8, 1.6, 1.15)],
        ));
    }
    list.push(effect(
        "warm",
        "Warm light",
        Group::Colour,
        vec![slider("warmth", "Warmth", 0.0, 1.0, 0.5)],
    ));
    for preset in &pack.effects {
        let s = preset.settings;
        list.push(effect(
            &format!("pack:{}", preset.id),
            &preset.name,
            Group::Colour,
            vec![
                slider("brightness", "Brightness", -1.0, 1.0, s.brightness),
                slider("contrast", "Contrast", 0.0, 3.0, s.contrast),
                slider("saturation", "Colour", 0.0, 2.0, s.saturation),
                slider(
                    "monochrome",
                    "Black and white",
                    0.0,
                    1.0,
                    f32::from(u8::from(s.monochrome)),
                ),
            ],
        ));
    }
    list
}

/// Puts one piece on the picture. Effects that are not in the catalog do nothing.
pub fn apply(frame: &mut RgbFrame, piece: &Piece, info: &EffectInfo, around: &Around) {
    if !piece.on || piece.strength <= 0.0 {
        return;
    }
    let get = |key: &str| {
        let default = info
            .params
            .iter()
            .find(|p| p.key == key)
            .map_or(0.0, |p| p.default);
        piece.param(key, default)
    };
    let strength = piece.strength.min(1.0);
    match info.id.as_str() {
        "warm" => {
            let k = get("warmth") * 0.4 * strength;
            for px in frame.pixels.as_chunks_mut::<3>().0 {
                blend(px, AMBER, k);
            }
        }
        "silver" => look(
            frame,
            EffectSettings {
                saturation: 0.0,
                contrast: get("contrast"),
                ..Default::default()
            },
            strength,
        ),
        id if id.starts_with("pack:") => look(
            frame,
            EffectSettings {
                brightness: get("brightness"),
                contrast: get("contrast"),
                saturation: get("saturation"),
                monochrome: get("monochrome") > 0.5,
                mirror: false,
            },
            strength,
        ),
        "seaside" | "night" => {
            if let Some(person) = around.person {
                room(
                    frame,
                    info.id == "night",
                    get("sun"),
                    get("stars"),
                    person,
                    strength,
                );
            }
        }
        "eyes" => {
            if let Some(face) = around.face {
                for x in [168.0, 232.0] {
                    bulge(
                        frame,
                        face.at([x, 196.0]),
                        face.len(34.0),
                        get("amount") * 0.6 * strength,
                    );
                }
            }
        }
        id => {
            let Some(mut face) = around.face else { return };
            if info.params.iter().any(|p| p.key == "height") {
                face.center[1] -= face.len(get("height"));
            }
            if info.params.iter().any(|p| p.key == "size") {
                face.half *= get("size");
            }
            let colour = get("colour") as usize;
            let tint = get("tint");
            drawn(
                id,
                &mut Sheet {
                    frame,
                    face,
                    alpha: strength,
                    mask: None,
                },
                colour,
                tint,
            );
        }
    }
}

fn look(frame: &mut RgbFrame, settings: EffectSettings, strength: f32) {
    if strength >= 1.0 {
        frame.apply(settings);
        return;
    }
    let mut changed = frame.clone();
    changed.apply(settings);
    let k = (strength * 256.0) as i32;
    for (a, b) in frame.pixels.iter_mut().zip(changed.pixels) {
        *a = (i32::from(*a) + (i32::from(b) - i32::from(*a)) * k / 256) as u8;
    }
}

fn room(frame: &mut RgbFrame, night: bool, sun: f32, stars: f32, person: &[u8], strength: f32) {
    let (w, h) = (frame.width, frame.height);
    let (wf, hf) = (w as f32, h as f32);
    let mut back = blank(w, h, [0x1B, 0x1D, 0x3A]);
    let mut s = Sheet {
        frame: &mut back,
        face: Face {
            center: [200.0, 200.0],
            half: 70.0,
        },
        alpha: 1.0,
        mask: None,
    };
    if night {
        fill_rect(s.frame, 0.0, hf * 0.6, wf, hf * 0.4, [0x0E, 0x10, 0x24]);
        for i in 0..(stars * 90.0) as u32 {
            let p = [(i * 397 % w) as f32, (i * 241 % h) as f32];
            let r = (1.0 + (i % 3) as f32) * wf / 800.0;
            s.paint(Shape::Ellipse(p, [r, r]), INK, 0.4 + (i % 5) as f32 / 9.0);
        }
    } else {
        fill_rect(s.frame, 0.0, 0.0, wf, hf, [0xF0, 0xC5, 0x8B]);
        let r = hf * 0.2;
        s.paint(
            Shape::Ellipse([wf * 0.78, hf * 0.4 - sun * hf / 300.0], [r, r]),
            [0xF6, 0xE2, 0xB0],
            1.0,
        );
        fill_rect(s.frame, 0.0, hf * 0.62, wf, hf * 0.26, [0x5F, 0x93, 0x8C]);
        fill_rect(s.frame, 0.0, hf * 0.88, wf, hf * 0.12, [0xD9, 0xA5, 0x66]);
    }
    let k = (strength * 255.0) as u32;
    for ((px, new), m) in frame
        .pixels
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(back.pixels.as_chunks::<3>().0)
        .zip(person)
    {
        let a = (255 - u32::from(*m)) * k / 255;
        for c in 0..3 {
            px[c] = ((u32::from(px[c]) * (255 - a) + u32::from(new[c]) * a) / 255) as u8;
        }
    }
}

/// Makes a round area larger from its middle.
fn bulge(frame: &mut RgbFrame, c: P, r: f32, amount: f32) {
    let before = frame.pixels.clone();
    let (w, h) = (frame.width as i32, frame.height as i32);
    for y in (c[1] - r) as i32..=(c[1] + r) as i32 {
        for x in (c[0] - r) as i32..=(c[0] + r) as i32 {
            let (dx, dy) = (x as f32 - c[0], y as f32 - c[1]);
            let d = (dx * dx + dy * dy).sqrt() / r;
            if d >= 1.0 || x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let k = 1.0 - amount * (1.0 - d * d);
            let sx = ((c[0] + dx * k).round() as i32).clamp(0, w - 1);
            let sy = ((c[1] + dy * k).round() as i32).clamp(0, h - 1);
            let (to, from) = (((y * w + x) * 3) as usize, ((sy * w + sx) * 3) as usize);
            frame.pixels[to..to + 3].copy_from_slice(&before[from..from + 3]);
        }
    }
}

fn drawn(id: &str, s: &mut Sheet, colour: usize, tint: f32) {
    match id {
        "fox" => {
            let fur = [0xC8, 0x74, 0x3A];
            let inner = [0xF5, 0xD9, 0xC0];
            s.poly(&[[122.0, 122.0], [112.0, 34.0], [180.0, 78.0]], fur, 1.0);
            s.poly(&[[130.0, 104.0], [124.0, 56.0], [162.0, 80.0]], inner, 1.0);
            s.poly(&[[278.0, 122.0], [288.0, 34.0], [220.0, 78.0]], fur, 1.0);
            s.poly(&[[270.0, 104.0], [276.0, 56.0], [238.0, 80.0]], inner, 1.0);
            s.poly(
                &[[190.0, 232.0], [210.0, 232.0], [200.0, 245.0]],
                [0x3A, 0x1D, 0x12],
                1.0,
            );
            for (a, b) in [(150.0, 98.0), (250.0, 302.0)] {
                s.line(&[[a, 238.0], [b, 229.0]], 3.4, INK, 1.0);
                s.line(&[[a, 248.0], [b, 254.0]], 3.4, INK, 1.0);
            }
        }
        "crown" => {
            let mut top = vec![
                [136.0, 104.0],
                [124.0, 36.0],
                [166.0, 70.0],
                [200.0, 22.0],
                [234.0, 70.0],
                [276.0, 36.0],
            ];
            top.extend(bez(&[
                [264.0, 104.0],
                [221.0, 91.0],
                [179.0, 91.0],
                [136.0, 104.0],
            ]));
            s.poly(&top, AMBER, 1.0);
            let band = bez(&[[137.0, 111.0], [179.0, 98.0], [221.0, 98.0], [263.0, 111.0]]);
            s.line(&band, 14.0, [0xC4, 0x7F, 0x1E], 1.0);
            s.oval([200.0, 66.0], [8.0, 8.0], BURGUNDY, 1.0);
            s.oval([160.0, 84.0], [5.0, 5.0], TEAL, 1.0);
            s.oval([240.0, 84.0], [5.0, 5.0], TEAL, 1.0);
        }
        "hat" => {
            let (brim, top) = [
                (BURGUNDY, [0x6B, 0x24, 0x30]),
                (TEAL, [0x3A, 0x76, 0x70]),
                (NIGHT, [0x33, 0x2C, 0x26]),
            ][colour.min(2)];
            let mut b = bez(&[[92.0, 122.0], [164.0, 93.0], [236.0, 93.0], [308.0, 122.0]]);
            b.extend(bez(&[
                [308.0, 122.0],
                [303.0, 135.0],
                [260.0, 127.0],
                [200.0, 116.0],
            ]));
            b.extend(bez(&[
                [200.0, 116.0],
                [140.0, 127.0],
                [97.0, 135.0],
                [92.0, 122.0],
            ]));
            s.poly(&b, brim, 1.0);
            let mut crown = bez(&[
                [138.0, 108.0],
                [135.0, 52.0],
                [156.0, 30.0],
                [200.0, 34.0],
                [244.0, 30.0],
                [265.0, 52.0],
                [262.0, 108.0],
            ]);
            crown.extend(bez(&[
                [262.0, 108.0],
                [221.0, 94.0],
                [179.0, 94.0],
                [138.0, 108.0],
            ]));
            s.poly(&crown, top, 1.0);
            let mut band = bez(&[[137.0, 104.0], [179.0, 89.0], [221.0, 89.0], [263.0, 104.0]]);
            band.extend(bez(&[
                [262.0, 90.0],
                [221.0, 75.0],
                [179.0, 75.0],
                [138.0, 90.0],
            ]));
            s.poly(&band, AMBER, 1.0);
        }
        "headset" => {
            let arc = bez(&[[118.0, 200.0], [108.0, 60.0], [292.0, 60.0], [282.0, 200.0]]);
            s.line(&arc, 13.0, NIGHT, 1.0);
            for x in [114.0, 286.0] {
                s.line(&[[x, 192.0], [x, 220.0]], 28.0, AMBER, 1.0);
            }
        }
        "glasses" => {
            let frame = [NIGHT, AMBER, TEAL][colour.min(2)];
            for x in [166.0, 234.0] {
                s.oval([x, 198.0], [29.0, 29.0], INK, tint);
                s.ring([x, 198.0], 29.0, 8.0, frame);
            }
            let bridge = bez(&[
                [195.0, 194.0],
                [198.0, 190.0],
                [202.0, 190.0],
                [205.0, 194.0],
            ]);
            s.line(&bridge, 7.0, frame, 1.0);
            s.line(&[[137.0, 192.0], [123.0, 185.0]], 7.0, frame, 1.0);
            s.line(&[[263.0, 192.0], [277.0, 185.0]], 7.0, frame, 1.0);
            s.line(&[[150.0, 186.0], [162.0, 176.0]], 5.0, INK, 0.7);
            s.line(&[[218.0, 186.0], [230.0, 176.0]], 5.0, INK, 0.7);
        }
        "moustache" => {
            let m = bez(&[
                [200.0, 246.0],
                [186.0, 236.0],
                [160.0, 240.0],
                [146.0, 262.0],
                [168.0, 262.0],
                [184.0, 266.0],
                [200.0, 254.0],
                [216.0, 266.0],
                [232.0, 262.0],
                [254.0, 262.0],
                [240.0, 240.0],
                [214.0, 236.0],
                [200.0, 246.0],
            ]);
            s.poly(&m, HAIR, 1.0);
        }
        "paint" => {
            let mut half = bez(&[
                [130.0, 178.0],
                [130.0, 160.0],
                [150.0, 146.0],
                [200.0, 146.0],
            ]);
            half.extend(bez(&[
                [200.0, 292.0],
                [154.0, 292.0],
                [126.0, 250.0],
                [130.0, 178.0],
            ]));
            s.poly(&half, NIGHT, 0.75);
            s.poly(
                &[
                    [200.0, 214.0],
                    [240.0, 184.0],
                    [268.0, 192.0],
                    [262.0, 232.0],
                    [200.0, 256.0],
                ],
                AMBER,
                0.95,
            );
            s.line(&[[142.0, 226.0], [186.0, 246.0]], 7.0, AMBER, 1.0);
        }
        "sparks" => {
            for [x, y, r] in [
                [82.0, 96.0, 20.0],
                [322.0, 128.0, 26.0],
                [300.0, 250.0, 15.0],
                [96.0, 246.0, 17.0],
                [330.0, 60.0, 12.0],
            ] {
                let k = r * 0.16;
                let star = [
                    [x, y - r],
                    [x + k, y - k],
                    [x + r, y],
                    [x + k, y + k],
                    [x, y + r],
                    [x - k, y + k],
                    [x - r, y],
                    [x - k, y - k],
                ];
                s.poly(&star, [0xFF, 0xE7, 0xB0], 1.0);
            }
        }
        _ => {}
    }
}

/// The nine picture controls, in the order of `Control::ALL`.
pub fn adjust(frame: &mut RgbFrame, v: &[f32; 9]) {
    // The controls arrive in the renderer's units.
    let [
        warm,
        tint,
        exposure,
        contrast,
        highlights,
        shadows,
        saturation,
        sharp,
        noise,
    ] = *v;
    let (warm, tint) = (warm / 4.0, tint * 50.0);
    let (contrast, saturation) = (1.0 + contrast, 1.0 + saturation);
    let (highlights, shadows) = (highlights * 100.0, shadows * 100.0);
    let (sharp, noise) = (sharp * 100.0, noise * 100.0);
    let gains = [1.0 + warm, 1.0 - tint / 250.0, 1.0 - warm];
    let lut: [[u8; 256]; 3] = std::array::from_fn(|c| {
        std::array::from_fn(|i| {
            let mut x = i as f32 * gains[c] + exposure / 2.0 * 255.0;
            x = (x - 127.5) * contrast + 127.5;
            let n = (x / 255.0).clamp(0.0, 1.0);
            x += highlights * 0.9 * n * n + shadows * 0.9 * (1.0 - n) * (1.0 - n);
            x.round().clamp(0.0, 255.0) as u8
        })
    });
    let sat = (saturation * 256.0).round() as i32;
    if sat != 256
        || lut
            .iter()
            .any(|l| l[0] != 0 || l[64] != 64 || l[192] != 192)
    {
        for px in frame.pixels.as_chunks_mut::<3>().0 {
            let [r, g, b] = [
                i32::from(lut[0][px[0] as usize]),
                i32::from(lut[1][px[1] as usize]),
                i32::from(lut[2][px[2] as usize]),
            ];
            let luma = (r * 54 + g * 183 + b * 19) >> 8;
            for (p, c) in px.iter_mut().zip([r, g, b]) {
                *p = (luma + (c - luma) * sat / 256).clamp(0, 255) as u8;
            }
        }
    }
    let amount = sharp / 100.0 - noise / 100.0 * 0.8;
    if amount.abs() > 0.01 {
        neighbours(frame, amount);
    }
}

/// Positive sharpens, negative smooths: each pixel moves away from or towards its neighbours.
fn neighbours(frame: &mut RgbFrame, amount: f32) {
    let row = frame.width as usize * 3;
    let before = frame.pixels.clone();
    let k = (amount * 256.0) as i32;
    for y in 1..frame.height as usize - 1 {
        for i in y * row + 3..(y + 1) * row - 3 {
            let around = (i32::from(before[i - 3])
                + i32::from(before[i + 3])
                + i32::from(before[i - row])
                + i32::from(before[i + row]))
                / 4;
            let v = i32::from(before[i]);
            frame.pixels[i] = (v + (v - around) * k / 256).clamp(0, 255) as u8;
        }
    }
}

/// What Auto would choose for this camera picture.
pub fn auto_values(frame: &RgbFrame) -> [f32; 9] {
    let mut sum = [0.0f32; 3];
    let mut histogram = [0u32; 256];
    let mut n = 0u32;
    for px in frame.pixels.as_chunks::<3>().0.iter().step_by(37) {
        for c in 0..3 {
            sum[c] += f32::from(px[c]);
        }
        let luma = (u32::from(px[0]) * 54 + u32::from(px[1]) * 183 + u32::from(px[2]) * 19) >> 8;
        histogram[luma as usize] += 1;
        n += 1;
    }
    let n = n.max(1);
    let [r, g, b] = sum.map(|s| s / n as f32);
    let luma = (r * 54.0 + g * 183.0 + b * 19.0) / 256.0;
    let percentile = |p: f32| {
        let mut seen = 0;
        histogram
            .iter()
            .position(|c| {
                seen += c;
                seen as f32 >= n as f32 * p
            })
            .unwrap_or(255) as f32
    };
    let (low, high) = (percentile(0.02), percentile(0.98));
    // Half of the grey-world correction: a coloured wall is not a colour cast.
    let warm = (b - r) / (r + b).max(1.0) * 0.5;
    let tint = (g - (r + b) / 2.0) / g.max(1.0) * 50.0;
    [
        (warm * 2.0).clamp(-0.6, 0.6),
        (tint / 50.0).clamp(-0.25, 0.25),
        ((118.0 - luma) / 255.0 * 1.2).clamp(-0.5, 0.6),
        (200.0 / (high - low).max(1.0)).clamp(1.0, 1.2) - 1.0,
        -(high - 235.0).clamp(0.0, 30.0) / 100.0,
        (28.0 - low).clamp(0.0, 30.0) / 100.0,
        0.0,
        0.0,
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> EffectPack {
        EffectPack::parse(include_str!("../../assets/starter-pack.json")).unwrap()
    }

    fn worn(frame: &RgbFrame, mask: &[u8], face: Face, ids: &[&str]) -> Vec<u8> {
        let catalog = catalog(true, &pack());
        let mut out = frame.clone();
        for id in ids {
            let info = catalog.iter().find(|e| e.id == *id).unwrap();
            let around = Around {
                face: Some(face),
                person: Some(mask),
            };
            apply(&mut out, &Piece::new(id), info, &around);
        }
        out.pixels
    }

    #[test]
    fn an_outline_is_filled_with_soft_edges() {
        let mut row = [0.0; 6];
        let square = [[1.5, 0.0], [4.0, 0.0], [4.0, 2.0], [1.5, 2.0]];
        scan(&square, 0, 0, &mut row);
        assert_eq!(row, [0.0, 0.5, 1.0, 1.0, 0.0, 0.0]);
        scan(&square, 0, 2, &mut row);
        assert_eq!(row, [1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        scan(&square, 5, 0, &mut row);
        assert_eq!(row, [0.0; 6]);
    }

    #[test]
    fn every_effect_changes_the_picture() {
        let (frame, mask, face) = demo(0.0);
        for effect in catalog(true, &pack()) {
            // The first pack look of the bundle may be close to neutral, never equal.
            assert_ne!(
                worn(&frame, &mask, face, &[&effect.id]),
                frame.pixels,
                "{}",
                effect.id
            );
        }
    }

    #[test]
    fn order_of_the_stack_matters_and_off_means_off() {
        let (frame, mask, face) = demo(0.0);
        assert_ne!(
            worn(&frame, &mask, face, &["hat", "silver"]),
            worn(&frame, &mask, face, &["silver", "hat"])
        );
        let info = &catalog(true, &pack())[0];
        let mut out = frame.clone();
        let piece = Piece {
            on: false,
            ..Piece::new(&info.id)
        };
        let around = Around {
            face: Some(face),
            person: Some(&mask),
        };
        apply(&mut out, &piece, info, &around);
        assert_eq!(out, frame);
    }

    #[test]
    fn neutral_controls_change_nothing() {
        let (mut frame, ..) = demo(0.0);
        let before = frame.clone();
        adjust(&mut frame, &crate::model::Control::ALL.map(|c| c.range().2));
        assert_eq!(frame, before);
        let auto = auto_values(&frame);
        for c in crate::model::Control::ALL {
            let (lo, hi, _) = c.range();
            assert!((lo..=hi).contains(&auto[c as usize]), "{c:?}");
        }
    }
}
