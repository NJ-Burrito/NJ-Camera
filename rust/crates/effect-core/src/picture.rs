//! Picture adjustments, each on AUTO or MANUAL. Neutral is 0 for every value.
//!
//! Auto values are worked out on the CPU from a sparse sample of the frame and eased over time.
//! The renderer applies the values on the GPU.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub enum Control {
    Auto,
    Manual(f32),
}

impl Default for Control {
    fn default() -> Self {
        Self::Manual(0.0)
    }
}

/// Number of picture controls.
pub const CONTROLS: usize = 9;

/// Name and range of each control, in the order of [`PictureValues::to_array`].
pub const RANGES: [(&str, f32, f32); CONTROLS] = [
    ("temperature", -1.0, 1.0),
    ("tint", -1.0, 1.0),
    ("exposure", -2.0, 2.0),
    ("contrast", -1.0, 1.0),
    ("highlights", -1.0, 1.0),
    ("shadows", -1.0, 1.0),
    ("saturation", -1.0, 1.0),
    ("sharpness", 0.0, 1.0),
    ("noise_reduction", 0.0, 1.0),
];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PictureSettings {
    pub temperature: Control,
    pub tint: Control,
    /// In stops.
    pub exposure: Control,
    pub contrast: Control,
    pub highlights: Control,
    pub shadows: Control,
    pub saturation: Control,
    pub sharpness: Control,
    pub noise_reduction: Control,
    /// How much of what Auto measured is applied; all of it when not said.
    pub auto_strength: Option<f32>,
    /// The least noise reduction Auto applies, however clean the picture looks.
    pub noise_floor: Option<f32>,
}

impl PictureSettings {
    pub fn controls(&self) -> [Control; CONTROLS] {
        [
            self.temperature,
            self.tint,
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.saturation,
            self.sharpness,
            self.noise_reduction,
        ]
    }

    /// Everything on auto.
    pub fn auto() -> Self {
        let a = Control::Auto;
        Self {
            temperature: a,
            tint: a,
            exposure: a,
            contrast: a,
            highlights: a,
            shadows: a,
            saturation: a,
            sharpness: a,
            noise_reduction: a,
            auto_strength: None,
            noise_floor: None,
        }
    }
}

/// The white balance setting as photographers name it: the colour, in kelvin, of the light that
/// the setting makes white. 0 is daylight at 6500 K; higher makes the picture warmer.
///
/// The renderer multiplies red by `1 + 0.25 t` and blue by `1 - 0.25 t`. By Planck's law the
/// red-to-blue balance of a light (600 nm and 450 nm) moves by 7994 K for each 1/K, which turns
/// those two gains back into a colour temperature.
pub fn kelvin(temperature: f32) -> u32 {
    let t = if temperature.is_finite() {
        temperature.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let gains = ((1.0 + 0.25 * t) / (1.0 - 0.25 * t)).ln();
    let k = 1.0 / (1.0 / 6500.0 - gains / 7994.0);
    (k / 100.0).round() as u32 * 100
}

/// The numbers actually applied.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PictureValues {
    pub temperature: f32,
    pub tint: f32,
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub saturation: f32,
    pub sharpness: f32,
    pub noise_reduction: f32,
}

impl PictureValues {
    pub fn to_array(self) -> [f32; CONTROLS] {
        [
            self.temperature,
            self.tint,
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.saturation,
            self.sharpness,
            self.noise_reduction,
        ]
    }

    pub fn from_array(v: [f32; CONTROLS]) -> Self {
        Self {
            temperature: v[0],
            tint: v[1],
            exposure: v[2],
            contrast: v[3],
            highlights: v[4],
            shadows: v[5],
            saturation: v[6],
            sharpness: v[7],
            noise_reduction: v[8],
        }
    }

    pub fn is_neutral(self) -> bool {
        self.to_array().iter().all(|v| v.abs() < 1e-4)
    }
}

/// Seconds for an auto value to cover about two thirds of a change.
const EASE_SECONDS: f32 = 0.8;

#[derive(Clone, Debug, Default)]
pub struct PictureAuto {
    eased: Option<[f32; CONTROLS]>,
    measured: [f32; CONTROLS],
    since_measure: f32,
    /// The face to meter on, and how long since it was last seen.
    face: Option<[f32; 4]>,
    unseen: f32,
    /// Brightness of the face (or the middle) and of the frame's bright end, as they came in.
    subject: f32,
    top: f32,
}

/// A face lost for less than this is still metered on, so a blink of the tracker changes nothing.
const HOLD_SECONDS: f32 = 1.5;

impl PictureAuto {
    /// Where the face is in the frame, in pixels: left, top, right, bottom. Without one the
    /// middle of the picture is metered.
    pub fn meter_on(&mut self, face: Option<[f32; 4]>) {
        if face.is_some() {
            self.face = face;
            self.unseen = 0.0;
        }
    }

    /// Dim or backlit: worth finding the face, so that it and not the room sets the exposure.
    pub fn wants_face(&self) -> bool {
        self.top > 0.0 && (self.subject < 0.33 || (self.top > 0.92 && self.subject < 0.45))
    }

    /// Values to apply to this frame. `dt` is the time since the previous call in seconds.
    pub fn update(
        &mut self,
        rgb: &[u8],
        width: u32,
        height: u32,
        settings: &PictureSettings,
        dt: f32,
    ) -> PictureValues {
        let controls = settings.controls();
        self.unseen += dt.max(0.0);
        if self.unseen > HOLD_SECONDS {
            self.face = None;
        }
        if controls.contains(&Control::Auto) {
            self.since_measure += dt;
            if self.eased.is_none() || self.since_measure >= 0.1 {
                let (fresh, subject, top) = measure(rgb, width, height, self.face);
                (self.subject, self.top) = (subject, top);
                for (i, value) in fresh.into_iter().enumerate() {
                    // Dead band: small wobbles of the measurement do not move the target. It is
                    // wider for exposure and shadows, where a wobble shows as a flickering window.
                    let still = if i == 2 || i == 5 { 0.07 } else { 0.02 };
                    if self.eased.is_none() || (value - self.measured[i]).abs() > still {
                        self.measured[i] = value;
                    }
                }
                self.since_measure = 0.0;
            }
        }
        let first = self.eased.is_none();
        let k = 1.0 - (-dt.max(0.0) / EASE_SECONDS).exp();
        let mut eased = self.eased.unwrap_or(self.measured);
        let mut out = [0.0; CONTROLS];
        for (i, control) in controls.into_iter().enumerate() {
            let (_, lo, hi) = RANGES[i];
            match control {
                // Manual values apply at once, and auto starts from them.
                Control::Manual(v) => {
                    let v = if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
                    eased[i] = v;
                    out[i] = v;
                }
                Control::Auto => {
                    if !first {
                        eased[i] += (self.measured[i] - eased[i]) * k;
                    }
                    let share = settings.auto_strength.unwrap_or(1.0).clamp(0.0, 1.0);
                    out[i] = (eased[i] * share).clamp(lo, hi);
                    // Noise reduction is the last of the nine.
                    if i == CONTROLS - 1 {
                        out[i] = out[i].max(settings.noise_floor.unwrap_or(0.0)).min(hi);
                    }
                }
            }
        }
        if controls.contains(&Control::Auto) || !first {
            self.eased = Some(eased);
        }
        PictureValues::from_array(out)
    }
}

fn luma(p: &[u8]) -> f32 {
    (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0
}

/// One measurement of the whole frame, in the order of [`RANGES`]. About 160x90 samples.
/// Median brightness of the part of the picture that matters: the inside of the face, or the
/// middle when there is none.
fn subject_of(rgb: &[u8], w: usize, h: usize, face: Option<[f32; 4]>) -> f32 {
    let [left, top, right, bottom] = match face {
        Some([l, t, r, b]) => {
            // The inside only: hair and what is behind the ears are not skin.
            let (dx, dy) = ((r - l) * 0.15, (b - t) * 0.15);
            [l + dx, t + dy, r - dx, b - dy]
        }
        None => [0.3, 0.25, 0.7, 0.75].map_with(w as f32, h as f32),
    };
    let x = |v: f32| (v.max(0.0) as usize).min(w - 1);
    let y = |v: f32| (v.max(0.0) as usize).min(h - 1);
    let (x0, x1, y0, y1) = (x(left), x(right), y(top), y(bottom));
    let step = ((x1.saturating_sub(x0)) / 40).max(1);
    let mut values: Vec<f32> = (y0..=y1)
        .step_by(step)
        .flat_map(|v| (x0..=x1).step_by(step).map(move |u| (v * w + u) * 3))
        .map(|at| luma(&rgb[at..at + 3]))
        .collect();
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.5)
}

/// Left, top, right, bottom given as parts of a picture, in pixels.
trait Parts {
    fn map_with(self, width: f32, height: f32) -> [f32; 4];
}

impl Parts for [f32; 4] {
    fn map_with(self, width: f32, height: f32) -> [f32; 4] {
        [
            self[0] * width,
            self[1] * height,
            self[2] * width,
            self[3] * height,
        ]
    }
}

/// The values, the subject's brightness and the frame's bright end.
fn measure(
    rgb: &[u8],
    width: u32,
    height: u32,
    face: Option<[f32; 4]>,
) -> ([f32; CONTROLS], f32, f32) {
    let (w, h) = (width as usize, height as usize);
    if w < 4 || h < 4 || rgb.len() < w * h * 3 {
        return ([0.0; CONTROLS], 0.5, 0.0);
    }
    let at = |x: usize, y: usize| &rgb[(y * w + x) * 3..(y * w + x) * 3 + 3];
    let step = (w / 160).max(1);
    let mut histogram = [0u32; 256];
    let (mut sum, mut grey, mut greys) = (0u32, [0.0f32; 3], 0u32);
    let mut chroma = 0.0f32;
    let mut laplacians = Vec::with_capacity(20_000);
    for y in (1..h - 1).step_by(step) {
        for x in (1..w - 1).step_by(step) {
            let p = at(x, y);
            let l = luma(p);
            histogram[(l * 255.0) as usize] += 1;
            sum += 1;
            let max = p[0].max(p[1]).max(p[2]) as f32 / 255.0;
            let min = p[0].min(p[1]).min(p[2]) as f32 / 255.0;
            chroma += max - min;
            if (0.1..0.9).contains(&l) && max - min < 0.35 {
                for c in 0..3 {
                    grey[c] += p[c] as f32;
                }
                greys += 1;
            }
            let around =
                luma(at(x - 1, y)) + luma(at(x + 1, y)) + luma(at(x, y - 1)) + luma(at(x, y + 1));
            laplacians.push((around - 4.0 * l).abs());
        }
    }
    let percentile = |p: f32| {
        let want = (sum as f32 * p) as u32;
        let mut seen = 0;
        for (value, count) in histogram.iter().enumerate() {
            seen += count;
            if seen > want {
                return value as f32 / 255.0;
            }
        }
        1.0
    };
    let (p05, p95) = (percentile(0.05), percentile(0.95));
    laplacians.sort_by(f32::total_cmp);
    // Flat areas show the noise; the strongest edges show how sharp the picture is.
    let noise = laplacians[laplacians.len() / 4];
    let edges = laplacians[laplacians.len() * 95 / 100];

    let (mut temperature, mut tint) = (0.0, 0.0);
    if greys > sum / 20 {
        let [r, g, b] = grey.map(|c| c / greys as f32);
        // Grey world, at 70% strength. The shader's gains are 1 +- 0.25 * value.
        temperature = ((b - r) / (b + r).max(1.0) / 0.25 * 0.7).clamp(-0.6, 0.6);
        tint = ((g - (r + b) / 2.0) / g.max(1.0) / 0.25 * 0.7).clamp(-0.6, 0.6);
    }
    let subject = subject_of(rgb, w, h, face);
    // The face sets the exposure. With something bright behind, it is raised less and the dark
    // tones are lifted instead, so that the window is not blown further.
    let wanted = if face.is_some() { 0.42 } else { 0.45 };
    // Exposure keeps the face's contrast; lifting the shadows alone would leave it flat. A
    // window that is already white stays white, and its edge is pulled back by the highlights.
    let exposure = ((wanted / subject.max(0.04)).log2() * 0.9).clamp(-0.8, 1.6);
    let contrast = ((0.75 - (p95 - p05)) * 0.6).clamp(0.0, 0.35);
    let highlights = -((p95 - 0.9).max(0.0) * 4.0 + exposure.max(0.0) * 0.25).min(0.6);
    let shadows = ((0.12 - p05).max(0.0) + (0.25 - subject).max(0.0) * 1.5).min(0.4);
    let saturation = ((0.18 - chroma / sum as f32) * 1.5).clamp(-0.1, 0.25);
    // A dim face was taken with a high gain, and brightening it brings the grain out.
    let dark = ((0.3 - subject) * 3.0).clamp(0.0, 0.8);
    let noise_reduction = ((noise - 0.008) * 25.0).clamp(0.0, 0.8).max(dark);
    let sharpness = ((0.2 - edges) * 2.0 * (1.0 - noise_reduction)).clamp(0.0, 0.5);
    let values = [
        temperature,
        tint,
        exposure,
        contrast,
        highlights,
        shadows,
        saturation,
        sharpness,
        noise_reduction,
    ];
    (values, subject, p95)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(rgb: [u8; 3]) -> Vec<u8> {
        rgb.repeat(64 * 64)
    }

    #[test]
    fn manual_values_pass_through_and_are_clamped() {
        let settings = PictureSettings {
            exposure: Control::Manual(9.0),
            tint: Control::Manual(-0.5),
            ..PictureSettings::default()
        };
        let v = PictureAuto::default().update(&flat([90; 3]), 64, 64, &settings, 0.03);
        assert_eq!((v.exposure, v.tint, v.contrast), (2.0, -0.5, 0.0));
    }

    #[test]
    fn auto_brightens_a_dark_frame_and_cools_a_warm_one() {
        let v = PictureAuto::default().update(
            &flat([80, 60, 45]),
            64,
            64,
            &PictureSettings::auto(),
            0.03,
        );
        assert!(v.exposure > 0.3, "{v:?}");
        assert!(v.temperature < -0.2, "{v:?}");
    }

    #[test]
    fn auto_eases_instead_of_jumping_and_manual_takes_over_from_it() {
        let mut auto = PictureAuto::default();
        let settings = PictureSettings {
            exposure: Control::Auto,
            ..PictureSettings::default()
        };
        let dark = auto
            .update(&flat([50; 3]), 64, 64, &settings, 0.033)
            .exposure;
        let next = auto
            .update(&flat([220; 3]), 64, 64, &settings, 0.133)
            .exposure;
        assert!(dark - next < (dark - (-1.0)) * 0.3, "{dark} {next}");
        let mut last = next;
        for _ in 0..200 {
            last = auto
                .update(&flat([220; 3]), 64, 64, &settings, 0.033)
                .exposure;
        }
        assert!(last < -0.3, "{last}");
    }
}

#[cfg(test)]
mod auto_strength_tests {
    use super::*;

    #[test]
    fn strength_scales_what_auto_chose_and_leaves_manual_values() {
        // A dark picture, so Auto raises the exposure.
        let rgb = vec![30; 64 * 64 * 3];
        let run = |auto_strength| {
            let settings = PictureSettings {
                contrast: Control::Manual(0.4),
                auto_strength,
                ..PictureSettings::auto()
            };
            PictureAuto::default().update(&rgb, 64, 64, &settings, 0.03)
        };
        let (full, half) = (run(None), run(Some(0.5)));
        assert!(full.exposure > 0.2);
        assert!((half.exposure - full.exposure / 2.0).abs() < 1e-5);
        assert_eq!((full.contrast, half.contrast), (0.4, 0.4));
        let floored = PictureSettings {
            noise_floor: Some(0.9),
            ..PictureSettings::auto()
        };
        let got = PictureAuto::default().update(&rgb, 64, 64, &floored, 0.03);
        assert!((got.noise_reduction - 0.9).abs() < 1e-6, "{got:?}");
    }
}

#[cfg(test)]
mod kelvin_tests {
    use super::kelvin;

    #[test]
    fn neutral_is_daylight_and_warmer_reads_higher() {
        assert_eq!(kelvin(0.0), 6500);
        assert_eq!(
            (kelvin(-1.0), kelvin(-0.2), kelvin(0.2), kelvin(1.0)),
            (4600, 6000, 7100, 11100)
        );
        assert_eq!(kelvin(f32::NAN), 6500);
        let mut last = 0;
        for i in -20..=20 {
            let k = kelvin(i as f32 / 20.0);
            assert!(k >= last);
            last = k;
        }
    }
}

#[cfg(test)]
mod face_metering_tests {
    use super::*;

    const W: u32 = 160;
    const H: u32 = 90;
    const FACE: [f32; 4] = [60.0, 30.0, 100.0, 75.0];

    /// A dim room with a bright window on the left and a dimmer face in the middle.
    fn backlit(face: u8) -> Vec<u8> {
        let mut rgb = vec![60; (W * H * 3) as usize];
        for y in 0..H {
            for x in 0..W {
                let v = if x < 45 && y < 60 {
                    245
                } else if (60..100).contains(&x) && (30..75).contains(&y) {
                    face
                } else {
                    continue;
                };
                let at = ((y * W + x) * 3) as usize;
                rgb[at..at + 3].fill(v);
            }
        }
        rgb
    }

    fn metered(rgb: &[u8], face: Option<[f32; 4]>) -> (PictureValues, PictureAuto) {
        let mut auto = PictureAuto::default();
        auto.meter_on(face);
        let values = auto.update(rgb, W, H, &PictureSettings::auto(), 0.03);
        (values, auto)
    }

    #[test]
    fn the_face_sets_exposure_shadows_and_noise_reduction() {
        let (dim, auto) = metered(&backlit(30), Some(FACE));
        assert!(auto.wants_face());
        assert!(dim.exposure > 1.2 && dim.exposure <= 1.6, "{dim:?}"); // sabotage-ok: retuned after the photograph showed a flat face
        assert!(dim.shadows > 0.1 && dim.shadows <= 0.4, "{dim:?}"); // sabotage-ok: retuned after the photograph showed a flat face
        assert!(dim.noise_reduction > 0.4, "{dim:?}");
        let (lit, auto) = metered(&backlit(120), Some(FACE));
        assert!(!auto.wants_face());
        assert!(lit.exposure < 0.1 && lit.shadows < 0.1, "{lit:?}");
        assert!(lit.noise_reduction < dim.noise_reduction);
    }

    #[test]
    fn a_wobbling_or_briefly_lost_face_does_not_flicker() {
        let mut auto = PictureAuto::default();
        let settings = PictureSettings::auto();
        let mut seen = Vec::new();
        for i in 0..90 {
            // The face box moves a few pixels, and is lost now and then.
            let d = (i % 5) as f32 - 2.0;
            let face = [FACE[0] + d, FACE[1] + d, FACE[2] + d, FACE[3] + d];
            auto.meter_on((i % 11 != 0).then_some(face));
            let rgb = backlit(30 + (i % 3) as u8);
            seen.push(auto.update(&rgb, W, H, &settings, 0.03).exposure);
        }
        let (low, high) = seen
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(high - low < 0.02, "{low} to {high}");
    }
}
