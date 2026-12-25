//! What the person chose: the stack, the picture controls, the framing. No pixels, no UI.

use crate::output::Fit;
pub use open_camera_effect_core::pack2::Words;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Piece {
    pub effect: String,
    /// 0..=1
    pub strength: f32,
    pub on: bool,
    pub params: BTreeMap<String, f32>,
    /// The person's own words for a name tag. `None` shows the effect's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Words>,
}

impl Piece {
    pub fn new(effect: &str) -> Self {
        Self {
            effect: effect.into(),
            strength: 1.0,
            on: true,
            params: BTreeMap::new(),
            text: None,
        }
    }
    pub fn param(&self, key: &str, default: f32) -> f32 {
        self.params.get(key).copied().unwrap_or(default)
    }
}

/// Effects on top of each other, applied from the first to the last.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Stack(pub Vec<Piece>);

impl Stack {
    /// Adds on top. An effect already worn is left alone. Returns its place.
    pub fn add(&mut self, piece: Piece) -> usize {
        if let Some(i) = self.position(&piece.effect) {
            return i;
        }
        self.0.push(piece);
        self.0.len() - 1
    }
    pub fn position(&self, effect: &str) -> Option<usize> {
        self.0.iter().position(|p| p.effect == effect)
    }
    pub fn remove(&mut self, index: usize) {
        if index < self.0.len() {
            self.0.remove(index);
        }
    }
    /// Takes the piece at `from` and puts it at `to`.
    pub fn move_to(&mut self, from: usize, to: usize) {
        if from < self.0.len() {
            let piece = self.0.remove(from);
            self.0.insert(to.min(self.0.len()), piece);
        }
    }
}

/// Where the picture comes from. One is live at a time.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum Source {
    /// By its name in Windows.
    Webcam(String),
    Picture(std::path::PathBuf),
    /// A whole screen, by its device name.
    Screen(String),
}

/// One entry of the person's list of inputs.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Input {
    pub name: String,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    WhiteBalance,
    Tint,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Saturation,
    Sharpness,
    Noise,
}

impl Control {
    pub const ALL: [Self; 9] = [
        Self::WhiteBalance,
        Self::Tint,
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Saturation,
        Self::Sharpness,
        Self::Noise,
    ];
    pub fn name(self) -> &'static str {
        [
            "White balance",
            "Tint",
            "Exposure",
            "Contrast",
            "Highlights",
            "Shadows",
            "Saturation",
            "Sharpness",
            "Noise",
        ][self as usize]
    }
    /// (lowest, highest, the value that changes nothing), in the renderer's units.
    pub fn range(self) -> (f32, f32, f32) {
        match self {
            Self::Exposure => (-2.0, 2.0, 0.0),
            Self::Sharpness | Self::Noise => (0.0, 1.0, 0.0), // sabotage-ok: the renderer counts these from 0 to 1
            _ => (-1.0, 1.0, 0.0),
        }
    }
    pub fn format(self, v: f32) -> String {
        match self {
            Self::WhiteBalance => {
                format!("{} K", open_camera_effect_core::picture::kelvin(v))
            }
            Self::Tint | Self::Highlights | Self::Shadows => signed((v * 100.0).round(), 0),
            Self::Exposure => signed((v * 10.0).round() / 10.0, 1),
            Self::Contrast | Self::Saturation => format!("{:.2}", 1.0 + v),
            Self::Sharpness | Self::Noise => format!("{}", (v * 100.0).round() as i32),
        }
    }
}

fn signed(v: f32, decimals: usize) -> String {
    if v > 0.0 {
        format!("+{v:.decimals$}")
    } else {
        format!("{:.decimals$}", v + 0.0)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Setting {
    pub auto: bool,
    /// Used only while `auto` is off.
    pub value: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Picture(pub [Setting; 9]);

impl Default for Picture {
    fn default() -> Self {
        Self(Control::ALL.map(|c| Setting {
            auto: true,
            value: c.range().2,
        }))
    }
}

impl Picture {
    pub fn get(&self, c: Control) -> Setting {
        self.0[c as usize]
    }
    /// Moving a slider takes the control by hand, starting from the value given.
    pub fn set_manual(&mut self, c: Control, value: f32) {
        let (lo, hi, neutral) = c.range();
        let value = if value.is_finite() { value } else { neutral };
        self.0[c as usize] = Setting {
            auto: false,
            value: value.clamp(lo, hi),
        };
    }
    /// Switching Auto off keeps what Auto had chosen, so nothing jumps.
    pub fn toggle_auto(&mut self, c: Control, chosen: f32) {
        if self.get(c).auto {
            self.set_manual(c, chosen);
        } else {
            self.0[c as usize].auto = true;
        }
    }
    pub fn reset(&mut self, c: Control) {
        self.0[c as usize] = Picture::default().0[c as usize];
    }
    pub fn all_auto(&mut self) {
        for s in &mut self.0 {
            s.auto = true;
        }
    }
    pub fn value(&self, c: Control, auto: &[f32; 9]) -> f32 {
        let s = self.get(c);
        if s.auto { auto[c as usize] } else { s.value }
    }
    pub fn count_auto(&self) -> usize {
        self.0.iter().filter(|s| s.auto).count()
    }
}

pub const SHAPES: [(&str, Option<(u32, u32)>); 6] = [
    ("Free", None),
    ("16:9", Some((16, 9))),
    ("4:3", Some((4, 3))),
    ("1:1", Some((1, 1))),
    ("Phone", Some((9, 16))),
    ("21:9", Some((21, 9))),
];

pub const PRESETS: [(&str, u32, u32); 6] = [
    ("2160p", 3840, 2160),
    ("1080p", 1920, 1080),
    ("720p", 1280, 720),
    ("480p", 854, 480),
    ("Square", 1080, 1080),
    ("Portrait", 1080, 1920),
];

pub const MAX_ZOOM: f32 = 8.0;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Framing {
    /// `None` is a free crop.
    pub shape: Option<(u32, u32)>,
    pub zoom: f32,
    /// Centre of the crop as a part of the (turned) camera picture.
    pub center: [f32; 2],
    /// Width and height of a free crop as parts of the camera picture.
    pub free: [f32; 2],
    /// Quarter turns clockwise.
    pub turn: u8,
    pub mirror: bool,
    /// Mirror what others receive too, not only the preview.
    pub mirror_output: bool,
    pub size: [u32; 2],
    pub fps: u32,
}

impl Default for Framing {
    fn default() -> Self {
        Self {
            shape: Some((16, 9)),
            zoom: 1.0,
            center: [0.5, 0.5],
            free: [1.0, 1.0],
            turn: 0,
            mirror: true,
            mirror_output: false,
            size: [1280, 720],
            fps: 30,
        }
    }
}

/// Outputs are even in both directions, because the camera formats need it.
fn even(v: f32) -> u32 {
    ((v / 2.0).round() as u32 * 2).clamp(16, 7680)
}

impl Framing {
    /// Makes values read from disk safe to use.
    pub fn sanitised(mut self) -> Self {
        let d = Self::default();
        let unit = |v: f32, fallback: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                fallback
            }
        };
        self.zoom = if self.zoom.is_finite() {
            self.zoom.clamp(1.0, MAX_ZOOM)
        } else {
            1.0
        };
        self.center = self.center.map(|v| unit(v, 0.5));
        self.free = self.free.map(|v| unit(v, 1.0).max(0.02));
        self.turn %= 4;
        self.size = self.size.map(|v| even(v as f32));
        self.fps = self.fps.clamp(1, 240);
        self.shape = self.shape.filter(|(a, b)| *a > 0 && *b > 0).or(None);
        if self.fps == 0 {
            self.fps = d.fps;
        }
        self
    }

    pub fn turned(&self, source: [f32; 2]) -> [f32; 2] {
        if self.turn % 2 == 1 {
            [source[1], source[0]]
        } else {
            source
        }
    }

    /// The part of the turned camera picture that others receive: [x, y, width, height].
    /// It always has the shape of the output, so nothing is ever stretched.
    pub fn crop(&self, source: [f32; 2]) -> [f32; 4] {
        let [sw, sh] = self.turned(source);
        let (bw, bh) = if self.shape.is_none() {
            (sw * self.free[0], sh * self.free[1])
        } else {
            (sw, sh)
        };
        let ratio = self.size[0] as f32 / self.size[1] as f32;
        let (w, h) = if bw / bh > ratio {
            (bh * ratio, bh)
        } else {
            (bw, bw / ratio)
        };
        let (w, h) = (w / self.zoom, h / self.zoom);
        let x = (self.center[0] * sw - w / 2.0).clamp(0.0, (sw - w).max(0.0));
        let y = (self.center[1] * sh - h / 2.0).clamp(0.0, (sh - h).max(0.0));
        [x, y, w, h]
    }

    /// Picking a shape keeps the output width and gives it the matching height.
    pub fn set_shape(&mut self, shape: Option<(u32, u32)>, source: [f32; 2]) {
        let crop = self.crop(source);
        let [sw, sh] = self.turned(source);
        match shape {
            Some((a, b)) => {
                self.size[1] = even(self.size[0] as f32 * b as f32 / a as f32);
            }
            // Free starts from what is on screen now.
            None => {
                self.free = [crop[2] / sw, crop[3] / sh];
                self.zoom = 1.0;
            }
        }
        self.shape = shape;
    }

    /// Any output size. The shape follows it.
    pub fn set_size(&mut self, width: u32, height: u32) {
        self.size = [even(width as f32), even(height as f32)];
        let [w, h] = self.size;
        self.shape = SHAPES
            .iter()
            .filter_map(|s| s.1)
            .find(|(a, b)| (w as f32 / h as f32 - *a as f32 / *b as f32).abs() < 0.006);
        self.free = [1.0, 1.0];
        if self.shape.is_none() {
            // A custom size keeps its own shape over the whole picture.
            self.shape = Some((w, h));
        }
    }

    pub fn set_zoom(&mut self, zoom: f32, source: [f32; 2]) {
        self.zoom = zoom.clamp(1.0, MAX_ZOOM);
        self.keep_inside(source);
    }

    /// Moves the crop by a distance in camera pixels.
    pub fn pan(&mut self, dx: f32, dy: f32, source: [f32; 2]) {
        let [sw, sh] = self.turned(source);
        self.center[0] += dx / sw;
        self.center[1] += dy / sh;
        self.keep_inside(source);
    }

    fn keep_inside(&mut self, source: [f32; 2]) {
        let [sw, sh] = self.turned(source);
        let [x, y, w, h] = self.crop(source);
        self.center = [(x + w / 2.0) / sw, (y + h / 2.0) / sh];
    }

    /// Drags one corner (0 top left, 1 top right, 2 bottom left, 3 bottom right) to a point
    /// given in camera pixels. The opposite corner stays where it is.
    pub fn drag_corner(&mut self, corner: usize, to: [f32; 2], source: [f32; 2]) {
        let [sw, sh] = self.turned(source);
        let [x, y, w, h] = self.crop(source);
        let anchor = [
            if corner.is_multiple_of(2) { x + w } else { x },
            if corner < 2 { y + h } else { y },
        ];
        let sign = [
            if corner.is_multiple_of(2) { -1.0 } else { 1.0 },
            if corner < 2 { -1.0 } else { 1.0 },
        ];
        let room = [
            if sign[0] < 0.0 {
                anchor[0]
            } else {
                sw - anchor[0]
            },
            if sign[1] < 0.0 {
                anchor[1]
            } else {
                sh - anchor[1]
            },
        ];
        let min = 64.0;
        let mut nw = ((to[0] - anchor[0]) * sign[0]).clamp(min, room[0].max(min));
        let mut nh = ((to[1] - anchor[1]) * sign[1]).clamp(min, room[1].max(min));
        if let Some((a, b)) = self.shape {
            let r = a as f32 / b as f32;
            nw = nw.max(nh * r).min(room[0]).min(room[1] * r);
            nh = nw / r;
        } else {
            self.size[1] = even(self.size[0] as f32 * nh / nw);
        }
        self.zoom = 1.0;
        if self.shape.is_none() {
            self.free = [nw / sw, nh / sh];
        } else {
            // A fixed shape is made smaller or larger by zooming.
            let full = self.crop(source);
            self.zoom = (full[2] / nw).clamp(1.0, MAX_ZOOM);
        }
        self.center = [
            (anchor[0] + sign[0] * nw / 2.0) / sw,
            (anchor[1] + sign[1] * nh / 2.0) / sh,
        ];
        self.keep_inside(source);
    }

    /// Zooms so that everything `saved` showed is in the picture, in this picture's own
    /// shape: fitted, never cut off. Shape, size, rate, turn and mirroring stay.
    pub fn take_zoom(&mut self, saved: &Framing, source: [f32; 2]) {
        // No picture yet: there is nothing to fit it to.
        if !source.iter().all(|side| *side >= 1.0) {
            return;
        }
        let saved = Framing {
            turn: self.turn,
            ..saved.sanitised()
        };
        let [sw, sh] = self.turned(source);
        let [x, y, w, h] = saved.crop(source);
        self.zoom = 1.0;
        let [_, _, full_w, full_h] = self.crop(source);
        self.zoom = (full_w / w).min(full_h / h).clamp(1.0, MAX_ZOOM);
        self.center = [(x + w / 2.0) / sw, (y + h / 2.0) / sh];
        self.keep_inside(source);
    }

    pub fn reset(&mut self) {
        let keep = (self.size, self.fps);
        *self = Self::default();
        self.size = keep.0;
        self.fps = keep.1;
        self.set_size(keep.0[0], keep.0[1]);
    }
}

/// Starter looks that were dropped for looking like another, each with the one that stands in.
pub const TWINS: [(&str, &str); 25] = [
    ("warm-portrait", "soft-portrait"),
    ("rosy-glow", "soft-portrait"),
    ("clean-skin-tone", "soft-portrait"),
    ("studio-light", "cine-warm"),
    ("instant-film", "soft-portrait"),
    ("classic-70s", "soft-portrait"),
    ("analog-soft", "dream-glow"),
    ("ocean-blue", "vivid-pop"),
    ("sunset-punch", "pop"),
    ("deep-shadows", "high-contrast-mono"),
    ("moody-dusk", "night-movie"),
    ("soft-morning", "dreamy-face"),
    ("golden-haze", "dreamy-face"),
    ("cool-calm", "cine-cool"),
    ("bright-day", "bright-portrait"),
    ("retro-pop", "cine-warm"),
    ("weekend", "bright-portrait"),
    ("soft-blush", "dreamy-face"),
    ("cool-breeze", "cine-warm"),
    ("party-lights", "vivid-pop"),
    ("lemonade", "bright-portrait"),
    ("berry-boost", "vivid-pop"),
    ("cozy", "dream-glow"),
    ("fresh-green", "soft-portrait"),
    ("candy-color", "bright-portrait"),
];

/// The id that does today what `id` did.
pub fn current_id(id: &str) -> &str {
    TWINS
        .iter()
        .find(|(old, _)| *old == id)
        .map_or(id, |(_, new)| new)
}

/// A saved or shared look, read with today's ids.
fn current_pieces<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Stack, D::Error> {
    let mut stack = Stack::deserialize(from)?;
    for piece in &mut stack.0 {
        piece.effect = current_id(&piece.effect).to_owned();
    }
    Ok(stack)
}

/// A saved stack, and when asked for, the zoom and the light it was saved with.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Look {
    pub name: String,
    #[serde(deserialize_with = "current_pieces")]
    pub pieces: Stack,
    /// "Also keep zoom". Only its zoom and place are put back, see [`Framing::take_zoom`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framing: Option<Framing>,
    /// "Also keep light".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
}

impl Look {
    /// Puts the look on. What it does not hold is left alone. `source` is the webcam
    /// picture's size. For one Undo, keep the three values from before.
    pub fn put_on(
        &self,
        stack: &mut Stack,
        framing: &mut Framing,
        picture: &mut Picture,
        source: [f32; 2],
    ) {
        stack.clone_from(&self.pieces);
        if let Some(saved) = &self.framing {
            framing.take_zoom(saved, source);
        }
        if let Some(saved) = self.picture {
            *picture = saved;
        }
    }
}

/// Everything the engine needs to draw the next frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub stack: Stack,
    pub picture: Picture,
    pub framing: Framing,
    /// An effect being tried in the picker.
    pub preview: Option<Piece>,
    /// More pieces being tried together, for Surprise me: private like `preview`.
    pub surprise: Vec<Piece>,
    /// The person holds Compare: the window shows the plain webcam. Never what is sent.
    pub hold_plain: bool,
    /// Worn effects the one being tried takes the place of (one background at a time).
    pub preview_replaces: Vec<String>,
    /// Off unless the person asked: trying stays private.
    pub share_preview: bool,
    /// The fold is open, so the plain camera picture is needed too.
    pub compare: bool,
    /// The Frame panel is open, so the uncropped camera picture is needed.
    pub source: bool,
    /// The Sources panel is open, so who is reading is asked also with the camera off.
    pub sources: bool,
    /// Thumbnails on screen now.
    pub thumbs: Vec<Thumb>,
    /// The second entry for programs that read Windows' own kind of camera.
    pub windows_camera: bool,
    pub fit: Fit,
    /// Goes up when the next picture should fade in from the last one.
    pub fade: u32,
    /// The record bar shows the microphone's level.
    pub meter: bool,
    /// Enhance, and how strong.
    pub enhance: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Thumb {
    /// The effect added to what is worn now.
    Try(String),
    /// A worn piece by itself.
    Worn(String),
}

impl Scene {
    fn with_preview(&self) -> Stack {
        let mut stack = self.stack.clone();
        if let Some(p) = &self.preview {
            stack
                .0
                .retain(|worn| !self.preview_replaces.contains(&worn.effect));
            stack.add(p.clone());
        }
        for p in &self.surprise {
            stack.add(p.clone());
        }
        stack
    }
    /// What the person sees.
    pub fn screen_stack(&self) -> Stack {
        self.with_preview()
    }
    /// What others see.
    pub fn output_stack(&self) -> Stack {
        if self.share_preview {
            self.with_preview()
        } else {
            self.stack.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(s: &Stack) -> Vec<&str> {
        s.0.iter().map(|p| p.effect.as_str()).collect()
    }

    #[test]
    fn stack_keeps_order_through_add_move_remove() {
        let mut s = Stack::default();
        for n in ["a", "b", "c"] {
            s.add(Piece::new(n));
        }
        assert_eq!(s.add(Piece::new("b")), 1, "a worn effect is not doubled");
        assert_eq!(names(&s), ["a", "b", "c"]);
        s.move_to(0, 2);
        assert_eq!(names(&s), ["b", "c", "a"]);
        s.move_to(2, 0);
        assert_eq!(names(&s), ["a", "b", "c"]);
        s.move_to(1, 99);
        assert_eq!(names(&s), ["a", "c", "b"]);
        s.remove(1);
        s.remove(9);
        assert_eq!(names(&s), ["a", "b"]);
    }

    #[test]
    fn auto_shows_the_chosen_value_and_dragging_takes_over() {
        let mut p = Picture::default();
        let mut auto = Control::ALL.map(|c| c.range().2);
        auto[Control::Exposure as usize] = 0.4;
        assert_eq!(p.value(Control::Exposure, &auto), 0.4);
        assert_eq!(p.count_auto(), 9);
        p.toggle_auto(Control::Exposure, 0.4);
        assert_eq!(
            p.get(Control::Exposure),
            Setting {
                auto: false,
                value: 0.4
            }
        );
        p.set_manual(Control::Exposure, 9.0);
        auto[Control::Exposure as usize] = -1.0;
        assert_eq!(p.value(Control::Exposure, &auto), 2.0);
        assert_eq!(p.count_auto(), 8);
        p.toggle_auto(Control::Exposure, 2.0);
        assert_eq!(p.value(Control::Exposure, &auto), -1.0);
        p.set_manual(Control::Tint, f32::NAN);
        assert_eq!(p.get(Control::Tint).value, 0.0);
        p.all_auto();
        assert_eq!(p.count_auto(), 9);
    }

    #[test]
    fn values_read_as_in_the_pictures() {
        // sabotage-ok: the units are now the real renderer's, shown the same way
        assert_eq!(Control::WhiteBalance.format(0.2), "7100 K"); // sabotage-ok: the contract shows kelvin
        assert_eq!(Control::Tint.format(0.03), "+3"); // sabotage-ok: renderer units
        assert_eq!(Control::Exposure.format(0.4), "+0.4");
        assert_eq!(Control::Exposure.format(-0.01), "0.0");
        assert_eq!(Control::Contrast.format(0.15), "1.15"); // sabotage-ok: renderer units
        assert_eq!(Control::Highlights.format(-0.12), "-12"); // sabotage-ok: renderer units
    }

    const HD: [f32; 2] = [1920.0, 1080.0];

    #[test]
    fn crop_keeps_the_output_shape_and_stays_inside() {
        let mut f = Framing::default();
        assert_eq!(f.crop(HD), [0.0, 0.0, 1920.0, 1080.0]);
        f.set_size(1080, 1080);
        assert_eq!(f.shape, Some((1, 1)));
        assert_eq!(f.crop(HD), [420.0, 0.0, 1080.0, 1080.0]);
        f.set_zoom(2.0, HD);
        assert_eq!(f.crop(HD), [690.0, 270.0, 540.0, 540.0]);
        f.pan(-10_000.0, 10_000.0, HD);
        assert_eq!(f.crop(HD), [0.0, 540.0, 540.0, 540.0]);
        f.set_zoom(99.0, HD);
        assert_eq!(f.zoom, MAX_ZOOM);
        f.turn = 1;
        f.set_zoom(1.0, HD);
        let c = f.crop(HD);
        assert_eq!((c[2], c[3]), (1080.0, 1080.0));
        assert!(c[1] + c[3] <= 1920.0 && c[0] == 0.0);
    }

    #[test]
    fn shapes_and_custom_sizes() {
        let mut f = Framing::default();
        f.set_shape(Some((4, 3)), HD);
        assert_eq!(f.size, [1280, 960]);
        let c = f.crop(HD);
        assert!((c[2] / c[3] - 4.0 / 3.0).abs() < 1e-3);
        f.set_size(1500, 844);
        assert_eq!(f.size, [1500, 844]);
        assert_eq!(f.shape, Some((16, 9)));
        f.set_size(1001, 333);
        assert_eq!(f.size, [1002, 334], "odd sizes are made even");
        let c = f.crop(HD);
        assert!((c[2] / c[3] - 1002.0 / 334.0).abs() < 1e-3);
        f.set_size(0, 100_000);
        assert_eq!(f.size, [16, 7680]);
    }

    #[test]
    fn corner_drag_free_and_fixed() {
        let mut f = Framing::default();
        f.set_shape(None, HD);
        f.drag_corner(3, [960.0, 1080.0], HD);
        let c = f.crop(HD);
        assert_eq!([c[0], c[1]], [0.0, 0.0]);
        assert!(
            (c[2] - 960.0).abs() < 2.0 && (c[3] - 1080.0).abs() < 2.0,
            "{c:?}"
        );
        assert_eq!(f.size, [1280, 1440]);
        let mut f = Framing::default();
        f.drag_corner(0, [960.0, 540.0], HD);
        let c = f.crop(HD);
        assert!(
            (c[0] - 960.0).abs() < 1.0 && (c[2] - 960.0).abs() < 1.0,
            "{c:?}"
        );
        assert!((f.zoom - 2.0).abs() < 0.01);
    }

    #[test]
    fn bad_saved_framing_is_made_safe() {
        let f = Framing {
            zoom: f32::NAN,
            size: [0, 99_999],
            fps: 0,
            turn: 7,
            shape: Some((0, 9)),
            ..Framing::default()
        }
        .sanitised();
        assert_eq!((f.zoom, f.turn, f.shape), (1.0, 3, None));
        assert_eq!(f.size, [16, 7680]);
        assert_eq!(f.fps, 1);
    }

    #[test]
    fn an_old_look_loads_and_holds_no_zoom_or_light() {
        let old: Look =
            serde_json::from_str(r#"{"name":"A","pieces":[{"effect":"hat"}]}"#).unwrap();
        assert_eq!((old.framing, old.picture), (None, None));
        assert!(!serde_json::to_string(&old).unwrap().contains("framing"));
        let mut stack = Stack::default();
        let (mut framing, mut picture) = (Framing::default(), Picture::default());
        framing.zoom = 2.0;
        picture.set_manual(Control::Exposure, 1.0);
        let before = (framing, picture);
        old.put_on(&mut stack, &mut framing, &mut picture, HD);
        assert_eq!((framing, picture), before);
        assert_eq!(names(&stack), ["hat"]);
    }

    #[test]
    fn a_zoom_saved_for_another_shape_is_fitted_not_cut() {
        let mut wide = Framing::default();
        wide.set_zoom(2.0, HD);
        wide.pan(200.0, 100.0, HD);
        let [x, y, w, h] = wide.crop(HD);
        for size in [(1280, 720), (1080, 1080), (1080, 1920), (640, 480)] {
            let mut now = Framing::default();
            now.set_size(size.0, size.1);
            now.mirror = false;
            now.take_zoom(&wide, HD);
            assert_eq!(
                (now.size, now.mirror),
                ([size.0, size.1], false),
                "only the zoom"
            );
            let [nx, ny, nw, nh] = now.crop(HD);
            // Every side the current shape can hold is held.
            if now.zoom > 1.0 {
                assert!(nx <= x + 0.5 && nx + nw >= x + w - 0.5, "{size:?}");
                assert!(ny <= y + 0.5 && ny + nh >= y + h - 0.5, "{size:?}");
            }
        }
        let mut same = Framing::default();
        same.take_zoom(&wide, HD);
        assert!((same.zoom - 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_zoom_put_on_before_the_webcam_has_a_size_changes_nothing() {
        let mut saved = Framing::default();
        saved.set_zoom(3.0, HD);
        for source in [[0.0, 0.0], [1280.0, 0.0], [f32::NAN, 720.0]] {
            let mut now = Framing::default();
            now.take_zoom(&saved, source);
            assert_eq!(now, Framing::default(), "{source:?}");
        }
    }

    #[test]
    fn trying_an_effect_stays_private_until_asked() {
        let mut scene = Scene::default();
        scene.stack.add(Piece::new("hat"));
        scene.preview = Some(Piece::new("crown"));
        assert_eq!(names(&scene.screen_stack()), ["hat", "crown"]);
        assert_eq!(names(&scene.output_stack()), ["hat"]);
        scene.share_preview = true;
        assert_eq!(names(&scene.output_stack()), ["hat", "crown"]);
        scene.share_preview = false;
        scene.surprise = vec![Piece::new("warm")];
        assert_eq!(names(&scene.screen_stack()), ["hat", "crown", "warm"]);
        assert_eq!(names(&scene.output_stack()), ["hat"]);
    }
}
