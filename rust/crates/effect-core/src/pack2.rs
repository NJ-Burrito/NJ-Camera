//! Effect pack version 2: effects made of layers, named parameters and saved looks.
//! Version 1 packs load as packs of one-layer colour effects.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{EffectPack, EffectSettings, PackError, pack::valid_identifier, pack::valid_text};

const MAX_PACK_BYTES: usize = 512 * 1024;
const MAX_EFFECTS: usize = 200;
const MAX_LAYERS: usize = 16;

/// A parameter a UI can list and change.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub step: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WarpKind {
    BigEyes,
    SmallFace,
    Bulge,
    Twirl,
    WideMouth,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    /// Lightens under light paint and darkens under dark paint; mid grey changes nothing.
    SoftLight,
}

/// Where particles start. Those of the frame need no face.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Mouth,
    HeadTop,
    Eyes,
    FrameTop,
    FrameBottom,
    /// Anywhere in the picture.
    Frame,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    #[default]
    MouthOpen,
    Blink,
    Smile,
    BrowsUp,
    Tilt,
    /// Nothing sets it off: it is on as long as the effect is.
    Always,
}

impl Trigger {
    pub const ALL: [Self; 5] = [
        Self::MouthOpen,
        Self::Blink,
        Self::Smile,
        Self::BrowsUp,
        Self::Tilt,
    ];
}

/// What a `style` layer does to the picture. The order is the shader's.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StyleKind {
    Pixelate,
    Posterize,
    Duotone,
    Halftone,
    Sketch,
    Comic,
    Glitch,
    RgbSplit,
    Scanlines,
    Thermal,
    NightVision,
    Mirror,
    Kaleidoscope,
    HueShift,
    NeonEdges,
    Invert,
}

/// Where an overlay or a name tag sits. It is laid on the picture going out, after every
/// other layer, so it is never mirrored or bent.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// Stretched over the whole picture; size and margin mean nothing.
    #[default]
    Full,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

/// Most lines of a name tag, and most characters in one.
pub const TEXT_LINES: usize = 2;
pub const TEXT_CHARS: usize = 40;

/// Words a person typed. `Debug` never shows them, so they cannot end up in a log.
#[derive(Clone, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Words(pub String);

impl std::fmt::Debug for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Words(..)")
    }
}

/// At most [`TEXT_LINES`] lines of [`TEXT_CHARS`] characters, with no control characters.
pub fn clean_text(text: &str) -> String {
    text.split('\n')
        .take(TEXT_LINES)
        .map(|line| {
            line.chars()
                .filter(|c| !c.is_control())
                .take(TEXT_CHARS)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn one() -> f32 {
    1.0
}

fn overlay_size() -> f32 {
    0.2
}

fn overlay_margin() -> f32 {
    0.03
}

fn text_anchor() -> Anchor {
    Anchor::BottomLeft
}

fn text_size() -> f32 {
    0.06
}

fn text_margin() -> f32 {
    0.04
}

fn text_color() -> [f32; 3] {
    [255.0; 3]
}

fn half() -> f32 {
    0.5
}

fn eight() -> f32 {
    8.0
}

fn dark() -> [f32; 3] {
    [26.0, 24.0, 66.0]
}

fn light() -> [f32; 3] {
    [252.0, 236.0, 208.0]
}

/// One drawing step. Lengths of face things are in face widths (cheek to cheek).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Layer {
    Color {
        settings: EffectSettings,
    },
    /// A colour look, applied through a 3D lookup table built from these numbers.
    Look {
        /// Added to dark tones, per channel.
        #[serde(default)]
        shadows: [f32; 3],
        /// Multiplies bright tones, per channel.
        #[serde(default = "white")]
        highlights: [f32; 3],
        #[serde(default = "one")]
        gamma: f32,
        #[serde(default = "one")]
        contrast: f32,
        #[serde(default = "one")]
        saturation: f32,
    },
    Vignette {
        amount: f32,
        radius: f32,
    },
    Grain {
        amount: f32,
        size: f32,
    },
    Bloom {
        amount: f32,
        threshold: f32,
    },
    /// A `.cube` colour table next to the pack.
    Lut {
        file: String,
        #[serde(default = "one")]
        amount: f32,
    },
    Style {
        kind: StyleKind,
        #[serde(default = "one")]
        amount: f32,
        /// Pixels at 720p.
        #[serde(default = "eight")]
        size: f32,
        /// The two colours of `duotone`, `halftone` and `sketch`, red, green, blue 0 to 255.
        #[serde(default = "dark")]
        dark: [f32; 3],
        #[serde(default = "light")]
        light: [f32; 3],
    },
    Warp {
        kind: WarpKind,
        amount: f32,
        #[serde(default = "one")]
        radius: f32,
    },
    /// A picture that follows the head in 3D and is hidden by the head where it is behind it.
    Sprite {
        art: String,
        /// Face landmark the sprite hangs on (0..468).
        landmark: u16,
        /// Right, up, towards the camera, in face widths.
        offset: [f32; 3],
        /// Width and height in face widths.
        size: [f32; 2],
        /// Degrees around the head's up, right and forward axes.
        #[serde(default)]
        yaw: f32,
        #[serde(default)]
        pitch: f32,
        #[serde(default)]
        roll: f32,
        /// Degrees of wrap around the head, 0 = flat.
        #[serde(default)]
        bend: f32,
        /// Flip the picture left to right.
        #[serde(default)]
        flip: bool,
    },
    /// Paint on the face mesh, drawn in the canonical face texture layout.
    Paint {
        art: String,
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default)]
        blend: Blend,
    },
    /// The camera's own background, blurred. `radius` is a fraction of the frame height.
    BackgroundBlur {
        radius: f32,
    },
    /// One plain colour in place of the background, for another program to key out.
    /// Red, green and blue from 0 to 255.
    BackgroundColor {
        color: [f32; 3],
    },
    /// A picture that replaces the background and covers the frame.
    BackgroundImage {
        art: String,
    },
    /// Art on the screen, held to an edge or a corner, over everything.
    Overlay {
        art: String,
        #[serde(default)]
        anchor: Anchor,
        /// Height, in parts of the picture's height; the width follows the art.
        #[serde(default = "overlay_size")]
        size: f32,
        /// Distance from the anchored edges, in parts of the picture's height.
        #[serde(default = "overlay_margin")]
        margin: f32,
        #[serde(default = "one")]
        opacity: f32,
    },
    /// Words over everything: a name tag or a card. A worn piece may bring its own words.
    Text {
        text: String,
        #[serde(default = "text_anchor")]
        anchor: Anchor,
        /// Height of one line, in parts of the picture's height.
        #[serde(default = "text_size")]
        size: f32,
        #[serde(default = "text_margin")]
        margin: f32,
        /// Red, green, blue 0 to 255.
        #[serde(default = "text_color")]
        color: [f32; 3],
        /// A plate behind the words: red, green, blue, opacity, each 0 to 255. Opacity 0: none.
        #[serde(default)]
        plate: [f32; 4],
    },
    /// Dims, greys or tints what is behind the person. Not a room: it goes with one.
    BackgroundTone {
        /// 0 = as it is, 1 = black.
        #[serde(default)]
        dim: f32,
        /// 0 = grey, 1 = as it is, 2 = twice as strong.
        #[serde(default = "one")]
        saturation: f32,
        /// Red, green, blue 0 to 255.
        #[serde(default)]
        tint: [f32; 3],
        /// How much of the tint, 0 to 1.
        #[serde(default)]
        amount: f32,
    },
    /// Soft light on the face only.
    FaceLight {
        #[serde(default = "half")]
        strength: f32,
        /// -1 cool to 1 warm.
        #[serde(default)]
        warmth: f32,
        /// -1 from the left of the picture to 1 from the right; 0 from the front.
        #[serde(default)]
        side: f32,
    },
    Particles {
        art: String,
        #[serde(default)]
        trigger: Trigger,
        count: u16,
        /// Face widths.
        size: f32,
        /// Face widths per second; negative rises.
        fall: f32,
        /// Face widths per second sideways spread.
        spread: f32,
        /// Seconds each particle lives.
        life: f32,
        /// `None`: where the trigger happens (the mouth, the eyes, the brows, the head).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Origin>,
        /// Keeps them from turning.
        #[serde(default)]
        upright: bool,
        /// Behind the head and body, when the person can be told from the room.
        #[serde(default)]
        behind: bool,
    },
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

impl Layer {
    pub fn art(&self) -> Option<&str> {
        match self {
            Self::Sprite { art, .. }
            | Self::Paint { art, .. }
            | Self::Particles { art, .. }
            | Self::BackgroundImage { art }
            | Self::Overlay { art, .. }
            | Self::Lut { file: art, .. } => Some(art),
            _ => None,
        }
    }

    /// Drawn on the picture itself, over everything.
    pub fn on_screen(&self) -> bool {
        matches!(self, Self::Overlay { .. } | Self::Text { .. })
    }

    /// Applies a named parameter. Returns false when this layer has no such parameter.
    ///
    /// `size` scales, `height` and `depth` move, everything else replaces the field.
    pub fn set(&mut self, name: &str, value: f32) -> bool {
        match (self, name) {
            (Self::Color { settings }, "brightness") => settings.brightness = value,
            (Self::Color { settings }, "contrast") => settings.contrast = value,
            (Self::Color { settings }, "saturation") => settings.saturation = value,
            (Self::Look { gamma, .. }, "gamma") => *gamma = value,
            (Self::Look { contrast, .. }, "contrast") => *contrast = value,
            (Self::Look { saturation, .. }, "saturation") => *saturation = value,
            (Self::Vignette { amount, .. }, "vignette") => *amount = value,
            (Self::Vignette { radius, .. }, "radius") => *radius = value,
            (Self::Grain { amount, .. }, "grain") => *amount = value,
            (Self::Bloom { amount, .. }, "bloom") => *amount = value,
            (Self::Warp { amount, .. }, "amount")
            | (Self::Lut { amount, .. }, "amount")
            | (Self::Style { amount, .. }, "amount") => *amount = value,
            (Self::Style { size, .. }, "size") => *size = value,
            (Self::Warp { radius, .. }, "radius") => *radius = value,
            (Self::Sprite { size, offset, .. }, "size") => {
                *size = size.map(|s| s * value);
                offset[1] *= value.sqrt();
            }
            (Self::Sprite { offset, .. }, "height") => offset[1] += value,
            (Self::Sprite { offset, .. }, "depth") => offset[2] += value,
            (Self::Paint { opacity, .. }, "opacity") => *opacity = value,
            (Self::BackgroundBlur { radius }, "blur") => *radius = value,
            (Self::BackgroundColor { color }, "red") => color[0] = value,
            (Self::BackgroundColor { color }, "green") => color[1] = value,
            (Self::BackgroundColor { color }, "blue") => color[2] = value,
            // Names of their own: one slider is applied to every layer of its effect.
            (Self::Overlay { size, .. }, "overlay-size")
            | (Self::Text { size, .. }, "text-size") => *size = value,
            (Self::Overlay { margin, .. }, "overlay-margin")
            | (Self::Text { margin, .. }, "text-margin") => *margin = value,
            (Self::Overlay { opacity, .. }, "overlay-opacity") => *opacity = value,
            (Self::BackgroundTone { dim, .. }, "dim") => *dim = value,
            (Self::BackgroundTone { saturation, .. }, "back-saturation") => *saturation = value,
            (Self::BackgroundTone { amount, .. }, "tint-amount") => *amount = value,
            (Self::FaceLight { strength, .. }, "light") => *strength = value,
            (Self::FaceLight { warmth, .. }, "warmth") => *warmth = value,
            (Self::FaceLight { side, .. }, "side") => *side = value,
            (Self::Particles { size, .. }, "size") => *size *= value,
            (Self::Particles { count, .. }, "count") => *count = value.clamp(0.0, 200.0) as u16,
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default = "crate::pack::default_category")]
    pub category: String,
    /// What people type to find it. Lower case, no repeats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamSpec>,
    pub layers: Vec<Layer>,
}

impl Effect {
    pub fn is_background(&self) -> bool {
        self.layers.iter().any(|l| {
            matches!(
                l,
                Layer::BackgroundBlur { .. }
                    | Layer::BackgroundColor { .. }
                    | Layer::BackgroundImage { .. }
            )
        })
    }

    /// The layers with every parameter applied: the given value, or the default.
    pub fn resolved(&self, values: &BTreeMap<String, f32>) -> Vec<Layer> {
        let mut layers = self.layers.clone();
        // Landmark 10 is the top of the forehead. Height lifts what sits there; a nose
        // drawn with it stays on the face.
        let on_head = |l: &Layer| matches!(l, Layer::Sprite { landmark: 10, .. });
        let worn_on_head = layers.iter().any(on_head);
        for spec in &self.params {
            let value = values
                .get(&spec.name)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(spec.default)
                .clamp(spec.min, spec.max);
            for layer in &mut layers {
                if spec.name == "height" && worn_on_head && !on_head(layer) {
                    continue;
                }
                layer.set(&spec.name, value);
            }
        }
        layers
    }
}

/// One entry of a stack.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StackItem {
    pub effect: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "one")]
    pub strength: f32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f32>,
    /// The person's own words for the effect's text layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Words>,
}

fn yes() -> bool {
    true
}

impl StackItem {
    pub fn new(effect: impl Into<String>) -> Self {
        Self {
            effect: effect.into(),
            enabled: true,
            strength: 1.0,
            params: BTreeMap::new(),
            text: None,
        }
    }
}

/// Effects on top of each other; index 0 is applied first.
/// A background is always drawn before the others, wherever it sits.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Stack {
    pub items: Vec<StackItem>,
}

impl Stack {
    /// Adds on top. A background replaces the one already in the stack.
    pub fn add(&mut self, effect: &Effect, is_background: impl Fn(&str) -> bool) {
        if effect.is_background() {
            self.items.retain(|item| !is_background(&item.effect));
        }
        self.items.push(StackItem::new(&effect.id));
    }

    pub fn remove(&mut self, index: usize) -> Option<StackItem> {
        (index < self.items.len()).then(|| self.items.remove(index))
    }

    /// Moves the item at `from` so that it ends up at `to`.
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from < self.items.len() {
            let item = self.items.remove(from);
            self.items.insert(to.min(self.items.len()), item);
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedLook {
    pub id: String,
    pub name: String,
    pub stack: Stack,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackV2 {
    pub format_version: u32,
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<SavedLook>,
}

impl From<EffectPack> for PackV2 {
    fn from(v1: EffectPack) -> Self {
        Self {
            format_version: 2,
            id: v1.id,
            name: v1.name,
            author: v1.author,
            effects: v1
                .effects
                .into_iter()
                .map(|p| Effect {
                    id: p.id,
                    name: p.name,
                    description: p.description,
                    category: p.category,
                    tags: p.tags,
                    params: Vec::new(),
                    layers: vec![Layer::Color {
                        settings: p.settings,
                    }],
                })
                .collect(),
            looks: Vec::new(),
        }
    }
}

/// At most 16 different tags of 2 to 24 characters, in lower case.
pub(crate) fn valid_tags(tags: &[String]) -> bool {
    let mut seen = HashSet::new();
    tags.len() <= 16
        && tags.iter().all(|t| {
            (2..=24).contains(&t.chars().count())
                && valid_text(t, 96)
                && t.trim() == t
                && t.to_lowercase() == *t
                && seen.insert(t)
        })
}

/// Art names are file names next to the pack or built-in names: no folders, no URLs.
fn valid_art(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl PackV2 {
    /// Reads a version 1 or version 2 pack.
    pub fn parse(json: &str) -> Result<Self, PackError> {
        if json.len() > MAX_PACK_BYTES {
            return Err(PackError::TooLarge);
        }
        let invalid = |e: serde_json::Error| PackError::InvalidJson(e.to_string());
        let value: serde_json::Value = serde_json::from_str(json).map_err(invalid)?;
        if value.get("format_version").and_then(|v| v.as_u64()) == Some(1) {
            return EffectPack::parse(json).map(Self::from);
        }
        let pack: Self = serde_json::from_str(json).map_err(invalid)?;
        pack.validate()?;
        Ok(pack)
    }

    pub fn to_json(&self) -> Result<String, PackError> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| PackError::InvalidJson(e.to_string()))
    }

    pub fn validate(&self) -> Result<(), PackError> {
        if self.format_version != 2 {
            return Err(PackError::UnsupportedVersion(self.format_version));
        }
        if !valid_identifier(&self.id) {
            return Err(PackError::InvalidIdentifier);
        }
        if !valid_text(&self.name, 96) || !valid_text(&self.author, 96) {
            return Err(PackError::InvalidText);
        }
        if (self.effects.is_empty() && self.looks.is_empty())
            || self.effects.len() > MAX_EFFECTS
            || self.looks.len() > MAX_EFFECTS
        {
            return Err(PackError::InvalidPresetCount);
        }
        let mut ids = HashSet::new();
        for effect in &self.effects {
            if !valid_identifier(&effect.id) {
                return Err(PackError::InvalidIdentifier);
            }
            if !valid_text(&effect.name, 96)
                || !valid_text(&effect.description, 512)
                || !valid_text(&effect.category, 48)
            {
                return Err(PackError::InvalidText);
            }
            if !valid_tags(&effect.tags) {
                return Err(PackError::InvalidText);
            }
            if !ids.insert(effect.id.as_str()) {
                return Err(PackError::DuplicatePresetId(effect.id.clone()));
            }
            if effect.layers.is_empty()
                || effect.layers.len() > MAX_LAYERS
                || effect.params.len() > MAX_LAYERS
            {
                return Err(PackError::InvalidSettings);
            }
            for layer in &effect.layers {
                if layer.art().is_some_and(|a| !valid_art(a)) {
                    return Err(PackError::InvalidIdentifier);
                }
                // A colour table is told from a picture by its name.
                let table = |name: &str| name.to_ascii_lowercase().ends_with(".cube");
                if layer
                    .art()
                    .is_some_and(|a| table(a) != matches!(layer, Layer::Lut { .. }))
                {
                    return Err(PackError::InvalidSettings);
                }
                let unit = |v: &f32| (0.0..=1.0).contains(v);
                match layer {
                    Layer::Lut { amount, .. } if !unit(amount) => {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::Style {
                        amount,
                        size,
                        dark,
                        light,
                        ..
                    } if !unit(amount)
                        || !(1.0..=200.0).contains(size)
                        || !dark.iter().chain(light).all(|v| (0.0..=255.0).contains(v)) =>
                    {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::Color { settings } => {
                        settings.validate()?;
                    }
                    Layer::Sprite { landmark, .. } if *landmark >= 468 => {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::Particles { count, life, .. } if *count > 200 || *life <= 0.0 => {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::Overlay {
                        size,
                        margin,
                        opacity,
                        ..
                    } if !unit(size) || !unit(margin) || !unit(opacity) => {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::Text {
                        size,
                        margin,
                        color,
                        plate,
                        ..
                    } if !unit(size)
                        || !unit(margin)
                        || !color.iter().chain(plate).all(|v| (0.0..=255.0).contains(v)) =>
                    {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::Text { text, .. } if clean_text(text) != *text => {
                        return Err(PackError::InvalidText);
                    }
                    Layer::BackgroundTone {
                        dim,
                        saturation,
                        tint,
                        amount,
                    } if !unit(dim)
                        || !(0.0..=2.0).contains(saturation)
                        || !unit(amount)
                        || !tint.iter().all(|v| (0.0..=255.0).contains(v)) =>
                    {
                        return Err(PackError::InvalidSettings);
                    }
                    Layer::FaceLight {
                        strength,
                        warmth,
                        side,
                    } if !unit(strength)
                        || ![warmth, side].iter().all(|v| (-1.0..=1.0).contains(*v)) =>
                    {
                        return Err(PackError::InvalidSettings);
                    }
                    _ => {}
                }
            }
            for p in &effect.params {
                let ordered = p.min <= p.default && p.default <= p.max && p.step > 0.0;
                let used = effect
                    .layers
                    .iter()
                    .any(|l| l.clone().set(&p.name, p.default));
                if !valid_identifier(&p.name) || !ordered || !used {
                    return Err(PackError::InvalidSettings);
                }
            }
        }
        let mut looks = HashSet::new();
        for look in &self.looks {
            if !valid_identifier(&look.id) || !looks.insert(look.id.as_str()) {
                return Err(PackError::InvalidIdentifier);
            }
            if !valid_text(&look.name, 96) {
                return Err(PackError::InvalidText);
            }
            if look.stack.items.len() > 32 {
                return Err(PackError::InvalidPresetCount);
            }
            let mut backgrounds = 0;
            for item in &look.stack.items {
                if !valid_identifier(&item.effect) {
                    return Err(PackError::InvalidIdentifier);
                }
                if !(0.0..=1.0).contains(&item.strength)
                    || !item.params.values().all(|v| v.is_finite())
                    || item.text.as_ref().is_some_and(|t| clean_text(&t.0) != t.0)
                {
                    return Err(PackError::InvalidSettings);
                }
                backgrounds += usize::from(
                    self.effects
                        .iter()
                        .any(|e| e.id == item.effect && e.is_background()),
                );
            }
            if backgrounds > 1 {
                return Err(PackError::InvalidSettings);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = r#"{"format_version":2,"id":"t","name":"T","author":"me",
      "effects":[
        {"id":"hat","name":"Hat","description":"d",
         "params":[{"name":"size","min":0.5,"max":2.0,"default":1.0,"step":0.1}],
         "layers":[{"type":"sprite","art":"hat.svg","landmark":10,"offset":[0,0.3,0],"size":[1,1]}]},
        {"id":"blur","name":"Blur","description":"d","layers":[{"type":"background_blur","radius":0.02}]},
        {"id":"sky","name":"Sky","description":"d","layers":[{"type":"background_image","art":"sky.svg"}]}
      ],
      "looks":[{"id":"mine","name":"Mine","stack":[
        {"effect":"blur"},{"effect":"hat","strength":0.5,"enabled":false,"params":{"size":1.5}}]}]}"#;

    #[test]
    fn a_saved_look_round_trips_with_order_and_parameters() {
        let pack = PackV2::parse(PACK).unwrap();
        let again = PackV2::parse(&pack.to_json().unwrap()).unwrap();
        assert_eq!(pack, again);
        let stack = &again.looks[0].stack;
        assert_eq!(stack.items[0].effect, "blur");
        assert_eq!(stack.items[1].params["size"], 1.5);
        assert!(!stack.items[1].enabled);
    }

    #[test]
    fn stack_keeps_one_background_and_reorders() {
        let pack = PackV2::parse(PACK).unwrap();
        let bg = |id: &str| pack.effects.iter().any(|e| e.id == id && e.is_background());
        let mut stack = Stack::default();
        stack.add(&pack.effects[1], bg);
        stack.add(&pack.effects[0], bg);
        stack.add(&pack.effects[0], bg);
        stack.add(&pack.effects[2], bg);
        let order: Vec<_> = stack.items.iter().map(|i| i.effect.as_str()).collect();
        assert_eq!(order, ["hat", "hat", "sky"]);
        stack.move_item(2, 0);
        assert_eq!(stack.items[0].effect, "sky");
        stack.move_item(0, 99);
        assert_eq!(stack.items[2].effect, "sky");
        assert!(stack.remove(3).is_none());
    }

    #[test]
    fn two_backgrounds_in_a_look_and_paths_in_art_are_refused() {
        let two = PACK.replace(
            r#"{"effect":"blur"},"#,
            r#"{"effect":"blur"},{"effect":"sky"},"#,
        );
        assert_eq!(PackV2::parse(&two), Err(PackError::InvalidSettings));
        for bad in ["../hat.svg", "c:hat.svg", "a/b.svg"] {
            let json = PACK.replace("hat.svg", bad);
            assert_eq!(
                PackV2::parse(&json),
                Err(PackError::InvalidIdentifier),
                "{bad}"
            );
        }
    }

    #[test]
    fn parameters_are_clamped_and_applied() {
        let pack = PackV2::parse(PACK).unwrap();
        let values = BTreeMap::from([("size".to_owned(), 9.0)]);
        let Layer::Sprite { size, .. } = &pack.effects[0].resolved(&values)[0] else {
            panic!("sprite");
        };
        assert_eq!(*size, [2.0, 2.0]);
    }

    #[test]
    fn tags_are_optional_and_bad_ones_are_refused() {
        assert!(PackV2::parse(PACK).unwrap().effects[0].tags.is_empty());
        let tagged = |tags: &str| {
            PackV2::parse(&PACK.replacen(
                r#""name":"Hat","#,
                &format!(r#""name":"Hat","tags":{tags},"#),
                1,
            ))
        };
        let pack = tagged(r#"["hat","black and white"]"#).unwrap();
        assert_eq!(pack.effects[0].tags, ["hat", "black and white"]);
        assert_eq!(PackV2::parse(&pack.to_json().unwrap()).unwrap(), pack);
        let long = format!(r#"["{}"]"#, "a".repeat(25));
        let many: Vec<String> = (0..17).map(|i| format!("tag{i}")).collect();
        let many = serde_json::to_string(&many).unwrap();
        for bad in [
            r#"["a"]"#,
            r#"["Hat"]"#,
            r#"["hat","hat"]"#,
            r#"[" hat"]"#,
            &long,
            &many,
        ] {
            assert_eq!(tagged(bad), Err(PackError::InvalidText), "{bad}");
        }
    }

    #[test]
    fn version_1_packs_still_load() {
        let v1 = r#"{"format_version":1,"id":"a","name":"A","author":"b","effects":[
          {"id":"x","name":"X","description":"d","settings":{"contrast":1.2}}]}"#;
        let pack = PackV2::parse(v1).unwrap();
        assert!(matches!(pack.effects[0].layers[0], Layer::Color { .. }));
    }
}

#[cfg(test)]
mod style_and_lut_tests {
    use super::*;

    fn pack(layer: &str) -> Result<PackV2, PackError> {
        PackV2::parse(&format!(
            r#"{{"format_version":2,"id":"p","name":"P","author":"a","effects":[
            {{"id":"e","name":"E","description":"d","layers":[{layer}]}}]}}"#
        ))
    }

    #[test]
    fn the_new_layers_load_with_defaults_and_without_tags() {
        let p = pack(r#"{"type":"style","kind":"rgb_split"}"#).unwrap();
        assert!(p.effects[0].tags.is_empty());
        assert!(matches!(
            p.effects[0].layers[0],
            Layer::Style {
                kind: StyleKind::RgbSplit,
                amount: 1.0,
                size: 8.0,
                ..
            }
        ));
        assert!(pack(r#"{"type":"lut","file":"a.cube"}"#).is_ok());
    }

    #[test]
    fn bad_numbers_and_paths_in_the_new_layers_are_refused() {
        for layer in [
            r#"{"type":"lut","file":"../a.cube"}"#,
            r#"{"type":"lut","file":"c:\\a.cube"}"#,
            r#"{"type":"lut","file":"a.png"}"#,
            r#"{"type":"lut","file":"a.cube","amount":2}"#,
            r#"{"type":"background_image","art":"a.cube"}"#,
            r#"{"type":"style","kind":"sparkle"}"#,
            r#"{"type":"style","kind":"invert","amount":-1}"#,
            r#"{"type":"style","kind":"pixelate","size":0}"#,
            r#"{"type":"style","kind":"pixelate","size":1e9}"#,
            r#"{"type":"style","kind":"duotone","dark":[0,0,999]}"#,
            r#"{"type":"style","kind":"invert","script":"x"}"#,
        ] {
            assert!(pack(layer).is_err(), "{layer}");
        }
    }
}

#[cfg(test)]
mod background_colour_tests {
    use super::*;

    #[test]
    fn a_colour_is_a_background_and_takes_its_three_numbers() {
        let pack = PackV2::parse(
            r#"{"format_version":2,"id":"p","name":"P","author":"a","effects":[
            {"id":"c","name":"C","description":"d",
             "params":[{"name":"blue","min":0,"max":255,"default":9,"step":1}],
             "layers":[{"type":"background_color","color":[0,177,64]}]}]}"#,
        )
        .unwrap();
        assert!(pack.effects[0].is_background());
        let layers = pack.effects[0].resolved(&BTreeMap::new());
        assert_eq!(
            layers,
            [Layer::BackgroundColor {
                color: [0.0, 177.0, 9.0]
            }]
        );
    }
}

#[cfg(test)]
mod screen_and_light_layer_tests {
    use super::*;

    fn pack(layer: &str, params: &str) -> Result<PackV2, PackError> {
        PackV2::parse(&format!(
            r#"{{"format_version":2,"id":"p","name":"P","author":"a","effects":[
            {{"id":"e","name":"E","description":"d","params":[{params}],"layers":[{layer}]}}]}}"#
        ))
    }

    #[test]
    fn the_four_new_layers_load_and_take_their_sliders() {
        for (layer, name) in [
            (r#"{"type":"overlay","art":"a.svg"}"#, "overlay-size"),
            (r#"{"type":"text","text":"Back soon"}"#, "text-size"),
            (r#"{"type":"background_tone","dim":0.4}"#, "dim"),
            (r#"{"type":"face_light"}"#, "light"),
        ] {
            let slider = format!(r#"{{"name":"{name}","min":0,"max":1,"default":0.3,"step":0.1}}"#);
            let pack = pack(layer, &slider).unwrap_or_else(|e| panic!("{layer}: {e:?}"));
            let effect = &pack.effects[0];
            assert_ne!(effect.resolved(&BTreeMap::new()), effect.layers, "{name}");
            assert!(!effect.is_background(), "{layer}: not a room");
            assert_eq!(PackV2::parse(&pack.to_json().unwrap()).unwrap(), pack);
        }
    }

    #[test]
    fn bad_numbers_and_too_many_words_are_refused() {
        for layer in [
            r#"{"type":"overlay","art":"../a.svg"}"#,
            r#"{"type":"overlay","art":"a.svg","size":2}"#,
            r#"{"type":"overlay","art":"a.svg","anchor":"middle"}"#,
            r#"{"type":"text","text":"a\nb\nc"}"#,
            r#"{"type":"text","text":"a","color":[0,0,999]}"#,
            r#"{"type":"background_tone","saturation":3}"#,
            r#"{"type":"face_light","warmth":-2}"#,
        ] {
            assert!(pack(layer, "").is_err(), "{layer}");
        }
    }

    #[test]
    fn words_are_cut_by_characters_and_never_shown_by_debug() {
        let long = "ن".repeat(45);
        let clean = clean_text(&format!("{long}\tx\nsecond\nthird"));
        assert_eq!(clean, format!("{}\nsecond", "ن".repeat(40)));
        let mut item = StackItem::new("tag");
        item.text = Some(Words("Sam".into()));
        assert!(!format!("{item:?}").contains("Sam"));
    }
}

#[cfg(test)]
mod particle_and_paint_field_tests {
    use super::*;

    #[test]
    fn old_particles_load_unchanged_and_the_new_words_are_read() {
        let pack = |layer: &str| {
            PackV2::parse(&format!(
                r#"{{"format_version":2,"id":"p","name":"P","author":"a","effects":[
                {{"id":"e","name":"E","description":"d","layers":[{layer}]}}]}}"#
            ))
        };
        let old = r#"{"type":"particles","art":"a.svg","count":5,"size":0.1,"fall":1,"spread":1,"life":1}"#;
        let loaded = pack(old).unwrap();
        assert!(matches!(
            loaded.effects[0].layers[0],
            Layer::Particles {
                trigger: Trigger::MouthOpen,
                origin: None,
                upright: false,
                behind: false,
                ..
            }
        ));
        assert!(!loaded.to_json().unwrap().contains("origin"));
        let new = old.replace(
            "\"count\"",
            r#""trigger":"always","origin":"frame_top","upright":true,"behind":true,"count""#,
        );
        assert!(pack(&new).is_ok());
        assert!(pack(&new.replace("frame_top", "sky")).is_err());
        assert!(pack(r#"{"type":"paint","art":"a.svg","blend":"soft_light"}"#).is_ok());
    }
}
