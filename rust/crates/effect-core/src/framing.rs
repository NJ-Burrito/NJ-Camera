//! Framing: which part of the camera picture ends up where in the output.
//!
//! Order: rotate, mirror, crop, aspect, zoom and pan, then fit or fill into the output size.

use serde::{Deserialize, Serialize};

/// Largest output side, and largest pixel count (3840x2160).
pub const MAX_SIDE: u32 = 3840;
pub const MAX_PIXELS: u32 = 3840 * 2160;

/// Output sizes a UI can list. Any other even size up to 3840x2160 works too.
pub const OUTPUT_PRESETS: [(u32, u32); 8] = [
    (640, 360),
    (640, 480),
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (1080, 1920),
    (1080, 1080),
];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum AspectRatio {
    /// The ratio of the crop rectangle itself.
    #[default]
    Free,
    R16x9,
    R4x3,
    R1x1,
    R9x16,
    R21x9,
    Custom(u32, u32),
}

impl AspectRatio {
    pub fn ratio(self) -> Option<f32> {
        let (w, h) = match self {
            Self::Free => return None,
            Self::R16x9 => (16, 9),
            Self::R4x3 => (4, 3),
            Self::R1x1 => (1, 1),
            Self::R9x16 => (9, 16),
            Self::R21x9 => (21, 9),
            Self::Custom(w, h) => (w, h),
        };
        (w > 0 && h > 0).then(|| w as f32 / h as f32)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum FitMode {
    /// Whole picture, black bars where the shapes differ.
    Fit,
    /// Output fully covered, the overflow cut off.
    #[default]
    Fill,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Framing {
    /// x, y, width, height as fractions of the rotated and mirrored picture.
    pub crop: [f32; 4],
    /// 1.0..=8.0
    pub zoom: f32,
    /// -1.0..=1.0 on each axis: how far the zoomed window moves towards an edge.
    pub pan: [f32; 2],
    /// Clockwise quarter turns, 0..=3.
    pub quarter_turns: u8,
    pub mirror: bool,
    pub aspect: AspectRatio,
    /// `None` = the size of the framed picture, rounded to even.
    pub output: Option<(u32, u32)>,
    pub fit: FitMode,
}

impl Default for Framing {
    fn default() -> Self {
        Self {
            crop: [0.0, 0.0, 1.0, 1.0],
            zoom: 1.0,
            pan: [0.0, 0.0],
            quarter_turns: 0,
            mirror: false,
            aspect: AspectRatio::Free,
            output: None,
            fit: FitMode::Fill,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramingError {
    Source,
    Crop,
    Zoom,
    Aspect,
    /// Odd, zero or larger than 3840x2160.
    OutputSize(u32, u32),
}

/// A resolved framing. Pixel coordinates are continuous: pixel `i` covers `i..i+1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub width: u32,
    pub height: u32,
    /// `[a, b, c, d, e, f]`: source = (a*x + b*y + c, d*x + e*y + f) for an output pixel (x, y).
    pub to_source: [f32; 6],
    /// Output rectangle x, y, width, height that shows picture; the rest is black.
    pub content: [f32; 4],
}

impl Mapping {
    pub fn source_of(&self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.to_source;
        [a * x + b * y + c, d * x + e * y + f]
    }

    pub fn output_of(&self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.to_source;
        let det = a * e - b * d;
        let (x, y) = (x - c, y - f);
        [(e * x - b * y) / det, (a * y - d * x) / det]
    }

    /// Source pixels to output pixels, as a length factor.
    pub fn scale(&self) -> f32 {
        let [a, b, _, d, e, _] = self.to_source;
        1.0 / (a * e - b * d).abs().sqrt()
    }

    /// True when the picture is flipped (handedness changed).
    pub fn mirrored(&self) -> bool {
        let [a, b, _, d, e, _] = self.to_source;
        a * e - b * d < 0.0
    }
}

fn even(value: f32) -> u32 {
    ((value / 2.0).round() as u32 * 2).max(2)
}

pub fn check_output(width: u32, height: u32) -> Result<(), FramingError> {
    let ok = width >= 2
        && height >= 2
        && width.is_multiple_of(2)
        && height.is_multiple_of(2)
        && width <= MAX_SIDE
        && height <= MAX_SIDE
        && width * height <= MAX_PIXELS;
    ok.then_some(())
        .ok_or(FramingError::OutputSize(width, height))
}

impl Framing {
    pub fn resolve(&self, source_width: u32, source_height: u32) -> Result<Mapping, FramingError> {
        if source_width == 0 || source_height == 0 {
            return Err(FramingError::Source);
        }
        let (sw, sh) = (source_width as f32, source_height as f32);
        let turns = self.quarter_turns % 4;
        // Size after rotation.
        let (rw, rh) = if turns % 2 == 1 { (sh, sw) } else { (sw, sh) };

        let [cx, cy, cw, ch] = self.crop;
        let valid = self.crop.iter().all(|v| v.is_finite())
            && cx >= 0.0
            && cy >= 0.0
            && cw > 0.0
            && ch > 0.0
            && cx + cw <= 1.0001
            && cy + ch <= 1.0001;
        if !valid {
            return Err(FramingError::Crop);
        }
        if !(1.0..=8.0).contains(&self.zoom) || !self.pan.iter().all(|v| v.is_finite()) {
            return Err(FramingError::Zoom);
        }

        // Window in rotated pixels.
        let (mut x, mut y, mut w, mut h) = (cx * rw, cy * rh, cw * rw, ch * rh);
        match (self.aspect, self.aspect.ratio()) {
            (AspectRatio::Free, _) => {}
            (_, None) => return Err(FramingError::Aspect),
            (_, Some(ratio)) => {
                if w / h > ratio {
                    let new = h * ratio;
                    x += (w - new) / 2.0;
                    w = new;
                } else {
                    let new = w / ratio;
                    y += (h - new) / 2.0;
                    h = new;
                }
            }
        }
        // Zoom and pan inside it.
        let (zw, zh) = (w / self.zoom, h / self.zoom);
        x += (w - zw) / 2.0 * (1.0 + self.pan[0].clamp(-1.0, 1.0));
        y += (h - zh) / 2.0 * (1.0 + self.pan[1].clamp(-1.0, 1.0));
        (w, h) = (zw, zh);

        let (width, height) = match self.output {
            Some((width, height)) => (width, height),
            None => {
                // Natural size of the window before zoom, shrunk into the limits.
                let (nw, nh) = (w * self.zoom, h * self.zoom);
                let limit = (MAX_SIDE as f32 / nw.max(nh))
                    .min((MAX_PIXELS as f32 / (nw * nh)).sqrt())
                    .min(1.0);
                (even(nw * limit), even(nh * limit))
            }
        };
        check_output(width, height)?;
        let (ow, oh) = (width as f32, height as f32);

        let content = match self.fit {
            FitMode::Fill => {
                // Cut the window to the output's shape.
                let ratio = ow / oh;
                if w / h > ratio {
                    let new = h * ratio;
                    x += (w - new) / 2.0;
                    w = new;
                } else {
                    let new = w / ratio;
                    y += (h - new) / 2.0;
                    h = new;
                }
                [0.0, 0.0, ow, oh]
            }
            FitMode::Fit => {
                let k = (ow / w).min(oh / h);
                let (dw, dh) = (w * k, h * k);
                [(ow - dw) / 2.0, (oh - dh) / 2.0, dw, dh]
            }
        };

        // output pixel -> rotated pixel
        let kx = w / content[2];
        let ky = h / content[3];
        let (mut ax, mut tx) = (kx, x - content[0] * kx);
        let (ey, ty) = (ky, y - content[1] * ky);
        if self.mirror {
            (ax, tx) = (-ax, rw - tx);
        }
        // rotated pixel -> source pixel (clockwise turns)
        let to_source = match turns {
            0 => [ax, 0.0, tx, 0.0, ey, ty],
            1 => [0.0, ey, ty, -ax, 0.0, sh - tx],
            2 => [-ax, 0.0, sw - tx, 0.0, -ey, sh - ty],
            _ => [0.0, -ey, sw - ty, ax, 0.0, tx],
        };
        Ok(Mapping {
            width,
            height,
            to_source,
            content,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01,
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn default_framing_is_the_identity() {
        let m = Framing::default().resolve(1280, 720).unwrap();
        assert_eq!((m.width, m.height), (1280, 720));
        close(m.source_of(0.5, 0.5), [0.5, 0.5]);
        close(m.source_of(1279.5, 719.5), [1279.5, 719.5]);
    }

    #[test]
    fn crop_and_mirror_pick_the_right_source_pixels() {
        let mut f = Framing {
            crop: [0.25, 0.5, 0.5, 0.5],
            ..Framing::default()
        };
        let m = f.resolve(400, 200).unwrap();
        assert_eq!((m.width, m.height), (200, 100));
        close(m.source_of(0.0, 0.0), [100.0, 100.0]);
        close(m.source_of(200.0, 100.0), [300.0, 200.0]);
        f.mirror = true;
        let m = f.resolve(400, 200).unwrap();
        assert!(m.mirrored());
        // The crop is taken from the mirrored picture.
        close(m.source_of(0.0, 0.0), [300.0, 100.0]);
    }

    #[test]
    fn a_quarter_turn_swaps_sides_and_turns_clockwise() {
        let f = Framing {
            quarter_turns: 1,
            ..Framing::default()
        };
        let m = f.resolve(400, 200).unwrap();
        assert_eq!((m.width, m.height), (200, 400));
        // Top-left of the output is the bottom-left of the source.
        close(m.source_of(0.0, 0.0), [0.0, 200.0]);
        close(m.source_of(200.0, 0.0), [0.0, 0.0]);
        for turns in 0..4 {
            let f = Framing {
                quarter_turns: turns,
                mirror: turns % 2 == 0,
                ..Framing::default()
            };
            let m = f.resolve(400, 200).unwrap();
            let p = m.source_of(30.0, 70.0);
            close(m.output_of(p[0], p[1]), [30.0, 70.0]);
        }
    }

    #[test]
    fn custom_sizes_and_aspects() {
        let mut f = Framing {
            aspect: AspectRatio::R1x1,
            output: Some((1234, 568)),
            fit: FitMode::Fit,
            ..Framing::default()
        };
        let m = f.resolve(1280, 720).unwrap();
        assert_eq!((m.width, m.height), (1234, 568));
        assert_eq!(m.content, [333.0, 0.0, 568.0, 568.0]);
        f.fit = FitMode::Fill;
        assert_eq!(
            f.resolve(1280, 720).unwrap().content,
            [0.0, 0.0, 1234.0, 568.0]
        );
        f.output = None;
        f.aspect = AspectRatio::Custom(2, 1);
        let m = f.resolve(1280, 720).unwrap();
        assert_eq!((m.width, m.height), (1280, 640));
        for bad in [(101, 100), (100, 0), (3842, 100), (3840, 3840)] {
            f.output = Some(bad);
            assert_eq!(
                f.resolve(1280, 720),
                Err(FramingError::OutputSize(bad.0, bad.1))
            );
        }
        for good in OUTPUT_PRESETS {
            f.output = Some(good);
            assert!(f.resolve(1280, 720).is_ok());
        }
    }

    #[test]
    fn zoom_and_pan_stay_inside_the_picture() {
        let f = Framing {
            zoom: 2.0,
            pan: [1.0, -1.0],
            ..Framing::default()
        };
        let m = f.resolve(1280, 720).unwrap();
        close(m.source_of(1280.0, 0.0), [1280.0, 0.0]);
        close(m.source_of(0.0, 720.0), [640.0, 360.0]);
    }
}
