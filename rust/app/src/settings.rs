//! What is remembered between runs, including what version 0.5 wrote.

use crate::model::{Control, Framing, Input, Look, Picture, Piece, Source, Stack, current_id};
use crate::output::Fit;
use open_camera_effect_core::{EffectPack, EffectSettings};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

const VERSION: u32 = 2;
const MAX_BYTES: u64 = 1024 * 1024;
/// The most inputs kept, and the longest name of one.
pub const INPUTS: usize = 24;
pub const INPUT_NAME: usize = 40;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub stack: Stack,
    pub picture: Picture,
    pub framing: Framing,
    pub selected_camera: Option<String>,
    /// The person's list of inputs, in the Sources panel.
    pub inputs: Vec<Input>,
    /// The picture file or screen that is live in place of the webcam above; `None`: the webcam.
    pub other_input: Option<Source>,
    /// Width, height, frames a second.
    pub camera_mode: Option<[u32; 3]>,
    pub preview_on_launch: bool,
    /// "Start camera when Open Camera opens". The person's picture is never sent without it.
    pub start_on_launch: bool,
    /// The camera was on when the person last had a say.
    pub was_on: bool,
    pub share_preview: bool,
    pub pack: Option<EffectPack>,
    pub favorites: Vec<String>,
    pub history: Vec<String>,
    pub looks: Vec<Look>,
    /// "Windows Camera app" under Outputs.
    pub windows_camera: bool,
    pub fit: Fit,
    /// Keys that work while another program is in front.
    pub hotkeys: bool,
    /// The row of looks was opened by hand, so it stays with fewer than two.
    pub looks_open: bool,
    /// Seconds before a take starts: 0, 3 or 5.
    pub countdown: u32,
    /// Sound goes into takes when the webcam has a microphone.
    pub record_sound: bool,
    /// Takes are made without the pieces.
    pub record_plain: bool,
    pub record_folder: Option<String>,
    pub enhance: bool,
    pub enhance_strength: f32,
    /// The fold has shown once what Enhance does.
    pub enhance_shown: bool,
    /// The picture controls as they were before Enhance, for switching it off.
    pub before_enhance: Option<Picture>,
    /// The first start's question has been answered or skipped.
    pub asked: bool,
    /// The steps for the person's program have been offered after the question.
    pub app_steps_shown: bool,
    /// Only Frame, Picture and Enhance in the tray, for someone who wants a better picture.
    pub simple_tray: bool,
    /// The mini window stays above other programs; the full window never does. A new name, so
    /// that the `on_top` an easily hit button once saved is left behind.
    pub mini_on_top: bool,
    /// It was said once that closing the window leaves the icon beside the clock.
    pub corner_told: bool,
    /// The keys the person changed, by action.
    pub keys: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            stack: Stack::default(),
            picture: Picture::default(),
            framing: Framing::default(),
            selected_camera: None,
            inputs: Vec::new(),
            other_input: None,
            camera_mode: None,
            preview_on_launch: true,
            start_on_launch: false,
            was_on: false,
            share_preview: false,
            pack: None,
            favorites: Vec::new(),
            history: Vec::new(),
            looks: Vec::new(),
            windows_camera: false,
            fit: Fit::default(),
            hotkeys: true,
            looks_open: false,
            countdown: 0,
            record_sound: true,
            record_plain: false,
            record_folder: None,
            enhance: false,
            enhance_strength: 0.6,
            enhance_shown: false,
            before_enhance: None,
            asked: false,
            app_steps_shown: false,
            simple_tray: false,
            mini_on_top: true,
            corner_told: false,
            keys: BTreeMap::new(),
        }
    }
}

/// A frame rate no camera reaches, so the camera's best one is taken.
const BEST: u32 = 240;

/// What the person said they will use it for; several can be true.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uses {
    pub calls: bool,
    pub look: bool,
    pub stream: bool,
    pub record: bool,
    /// "All of it".
    pub all: bool,
}

impl Uses {
    pub fn everything() -> Self {
        Self {
            calls: true,
            look: true,
            stream: true,
            record: true,
            all: true,
        }
    }
}

impl Settings {
    /// Sets the starting values for these uses. The pieces worn are not touched.
    pub fn apply(&mut self, uses: Uses) {
        if uses == Uses::default() {
            return;
        }
        let large = uses.stream || uses.record;
        let [w, h] = if large { [1920, 1080] } else { [1280, 720] };
        self.framing.set_size(w, h);
        self.framing.fps = 30;
        self.camera_mode = Some([w, h, if uses.stream { BEST } else { 30 }]);
        self.framing.mirror = true;
        self.framing.mirror_output = false;
        if uses.calls || uses.look {
            self.picture.all_auto();
        }
        if (uses.look || uses.all) && !self.enhance {
            self.before_enhance = Some(self.picture);
            self.enhance = true;
        }
        if uses.stream {
            self.hotkeys = true;
            self.looks_open = true;
        }
        if uses.record {
            self.countdown = 3;
            self.record_sound = true;
        }
        self.simple_tray = uses
            == Uses {
                look: true,
                ..Uses::default()
            };
    }
}

/// The file version 0.5 wrote.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    effects: EffectSettings,
    pack: Option<EffectPack>,
    favorites: Vec<String>,
    history: Vec<String>,
    selected_camera: Option<String>,
    capture_quality: Option<String>,
    preview_on_launch: Option<bool>,
}

fn migrate(old: Old) -> Settings {
    let mut s = Settings::default();
    let e = old.effects.validate().unwrap_or_default();
    let d = EffectSettings::default();
    // What had been changed stays, set by hand. What was left alone goes to Auto.
    if e.brightness != d.brightness {
        // Exposure covers the old range at half the scale.
        s.picture.set_manual(Control::Exposure, e.brightness * 2.0);
    }
    if e.contrast != d.contrast {
        s.picture.set_manual(Control::Contrast, e.contrast - 1.0);
    }
    if e.monochrome {
        s.picture.set_manual(Control::Saturation, -1.0);
    } else if e.saturation != d.saturation {
        s.picture
            .set_manual(Control::Saturation, e.saturation - 1.0);
    }
    // 0.5 mirrored everything it sent.
    s.framing.mirror = e.mirror;
    s.framing.mirror_output = e.mirror;
    s.camera_mode = match old.capture_quality.as_deref() {
        Some("Hd720") => Some([1280, 720, 30]),
        Some("Vga480") => Some([640, 480, 30]),
        _ => None,
    };
    s.selected_camera = old.selected_camera;
    s.preview_on_launch = old.preview_on_launch.unwrap_or(true);
    s.pack = old.pack;
    s.favorites = old.favorites;
    s.history = old.history;
    s
}

/// Every value inside its range, however the file was written.
pub fn clean_picture(picture: &mut Picture) {
    for c in Control::ALL {
        let v = picture.get(c);
        picture.set_manual(c, v.value);
        picture.0[c as usize].auto = v.auto;
    }
}

fn sanitise(mut s: Settings) -> Settings {
    s.version = VERSION;
    s.framing = s.framing.sanitised();
    s.framing.fps = s.framing.fps.min(120);
    clean_picture(&mut s.picture);
    s.pack = s.pack.filter(|p| p.validate().is_ok());
    // A dropped starter look gives way to its twin, unless the person's own pack still has it.
    let own = s.pack.as_ref();
    let renew = |id: &mut String| {
        if !own.is_some_and(|p| p.effects.iter().any(|e| e.id == *id)) {
            *id = current_id(id).to_owned();
        }
    };
    s.stack.0.iter_mut().for_each(|p| renew(&mut p.effect));
    for list in [&mut s.favorites, &mut s.history] {
        list.iter_mut().for_each(renew);
        let mut seen = std::collections::HashSet::new();
        list.retain(|id| seen.insert(id.clone()));
    }
    let clean = |stack: &mut Stack| {
        let mut seen = std::collections::HashSet::new();
        stack.0.retain(|p: &Piece| seen.insert(p.effect.clone()));
        for p in &mut stack.0 {
            p.strength = if p.strength.is_finite() {
                p.strength.clamp(0.0, 1.0)
            } else {
                1.0
            };
            p.params.retain(|_, v| v.is_finite());
            if let Some(words) = &mut p.text {
                words.0 = open_camera_effect_core::pack2::clean_text(&words.0);
            }
        }
    };
    clean(&mut s.stack);
    s.looks.iter_mut().for_each(|l| {
        clean(&mut l.pieces);
        l.framing = l.framing.map(crate::model::Framing::sanitised);
        l.picture.as_mut().map(clean_picture);
    });
    if ![0, 3, 5].contains(&s.countdown) {
        s.countdown = 3;
    }
    s.enhance_strength = if s.enhance_strength.is_finite() {
        s.enhance_strength.clamp(0.0, 1.0)
    } else {
        0.6
    };
    s.history.truncate(10);
    let mut seen: Vec<Source> = Vec::new();
    s.inputs.retain_mut(|input| {
        input.name = input.name.trim().chars().take(INPUT_NAME).collect();
        let new = !input.name.is_empty() && !seen.contains(&input.source);
        seen.push(input.source.clone());
        new
    });
    s.inputs.truncate(INPUTS);
    if matches!(s.other_input, Some(Source::Webcam(_))) {
        s.other_input = None;
    }
    s
}

pub fn parse(bytes: &[u8]) -> Result<Settings, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let settings = if value.get("version").is_some() {
        serde_json::from_value(value).map_err(|e| e.to_string())?
    } else {
        migrate(serde_json::from_value(value).map_err(|e| e.to_string())?)
    };
    Ok(sanitise(settings))
}

/// Never lets a file it cannot read, or the old one, be written over without a copy.
pub fn load(path: &Path) -> (Settings, Option<String>) {
    let Ok(meta) = fs::metadata(path) else {
        return (Settings::default(), None);
    };
    let bytes = if meta.len() <= MAX_BYTES {
        fs::read(path).map_err(|e| e.to_string())
    } else {
        Err("it is too large".into())
    };
    match bytes.and_then(|b| parse(&b).map(|s| (s, b))) {
        Ok((settings, bytes)) => {
            let old = serde_json::from_slice::<serde_json::Value>(&bytes)
                .is_ok_and(|v| v.get("version").is_none());
            let copy = path.with_extension("v1.json");
            if old && !copy.exists() {
                let _ = fs::write(copy, bytes);
            }
            (settings, None)
        }
        Err(error) => {
            let kept = path.with_extension("unreadable.json");
            let _ = fs::copy(path, &kept);
            (
                Settings::default(),
                Some(format!(
                    "Your settings could not be read ({error}). A copy is at {}.",
                    kept.display()
                )),
            )
        }
    }
}

pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    let parent = path.parent().ok_or("no folder for the settings")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(&temporary, bytes).map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const V05: &str = r#"{
      "effects": {"brightness": 0.2, "contrast": 1.4, "saturation": 0.7, "mirror": true, "monochrome": false},
      "pack": {"format_version": 1, "id": "mine", "name": "Mine", "author": "me",
               "effects": [{"id": "warm", "name": "Warm", "description": "d",
                            "settings": {"brightness": 0.1}}]},
      "favorites": ["warm"], "history": ["warm"],
      "selected_camera": "Fantech Luminous C30",
      "capture_quality": "Hd720", "preview_on_launch": false
    }"#;

    #[test]
    fn a_saved_id_of_a_dropped_look_goes_to_its_twin() {
        let saved = br#"{"version": 2,
            "stack": [{"effect": "lemonade", "strength": 0.5, "on": true, "params": {}}],
            "favorites": ["lemonade", "bright-portrait", "crown"], "history": ["cozy"],
            "looks": [{"name": "Old", "pieces": [{"effect": "rosy-glow", "strength": 1.0, "on": true, "params": {}}]}]}"#;
        let s = parse(saved).unwrap();
        assert_eq!(s.stack.0[0].effect, "bright-portrait"); // sabotage-ok: the twin moved with the dropped look
        assert_eq!(s.stack.0[0].strength, 0.5);
        assert_eq!(s.favorites, ["bright-portrait", "crown"]); // sabotage-ok: the twin moved with the dropped look
        assert_eq!(s.history, ["dream-glow"]);
        assert_eq!(s.looks[0].pieces.0[0].effect, "soft-portrait"); // sabotage-ok: the twin moved with the dropped look
        // Every dropped id has a twin that the starter pack or the program still has.
        let starter = EffectPack::parse(include_str!("../assets/starter-pack.json")).unwrap();
        let built_in = open_camera_render::Library::builtin();
        let known =
            |id: &str| built_in.get(id).is_some() || starter.effects.iter().any(|e| e.id == id);
        for (old, new) in crate::model::TWINS {
            assert!(!known(old), "{old} is still there");
            assert!(known(new), "{old} points at nothing: {new}");
        }
        assert!(starter.effects.iter().all(|e| e.tags.len() >= 6));
        // Every id the starter pack ever had still draws something.
        let first = [
            "soft-portrait",
            "bright-portrait",
            "warm-portrait",
            "golden-hour",
            "rosy-glow",
            "clean-skin-tone",
            "studio-light",
            "dreamy-face",
            "instant-film",
            "vintage-fade",
            "cine-warm",
            "cine-cool",
            "muted-cinema",
            "classic-70s",
            "analog-soft",
            "night-movie",
            "vivid-pop",
            "candy-color",
            "fresh-green",
            "ocean-blue",
            "sunset-punch",
            "electric",
            "pastel",
            "neon-night",
            "silver-print",
            "soft-mono",
            "high-contrast-mono",
            "warm-gray",
            "deep-shadows",
            "noir",
            "flat-mono",
            "bright-mono",
            "moody-dusk",
            "soft-morning",
            "cloudy-day",
            "golden-haze",
            "cool-calm",
            "bright-day",
            "low-key",
            "airy",
            "retro-pop",
            "weekend",
            "soft-blush",
            "cool-breeze",
            "party-lights",
            "lemonade",
            "berry-boost",
            "cozy",
        ];
        for id in first {
            let now = crate::model::current_id(id);
            assert!(known(now), "{id} is lost");
        }
    }

    #[test]
    fn settings_of_version_0_5_keep_their_values() {
        let s = parse(V05.as_bytes()).unwrap();
        let by_hand = |c| {
            let v = s.picture.get(c);
            assert!(!v.auto);
            v.value
        };
        assert_eq!(by_hand(Control::Exposure), 0.4);
        // The renderer counts contrast and colour from 0, where 0.5 counted from 1.
        assert!((by_hand(Control::Contrast) - 0.4).abs() < 1e-5); // sabotage-ok: renderer units
        assert!((by_hand(Control::Saturation) + 0.3).abs() < 1e-5); // sabotage-ok: renderer units
        assert!(s.picture.get(Control::Tint).auto);
        assert!(s.framing.mirror && s.framing.mirror_output);
        assert_eq!(s.camera_mode, Some([1280, 720, 30]));
        assert_eq!(s.selected_camera.as_deref(), Some("Fantech Luminous C30"));
        assert!(!s.preview_on_launch);
        assert_eq!(s.favorites, ["warm"]);
        assert_eq!(s.history, ["warm"]);
        assert_eq!(s.pack.unwrap().effects[0].settings.brightness, 0.1);
    }

    /// A file the first part of the interface wrote, before these fields existed.
    #[test]
    fn settings_of_part_1_still_load() {
        let s = parse(include_bytes!("../assets/part1-settings.json")).unwrap();
        assert_eq!(s.stack.0.len(), 4);
        assert_eq!(s.framing.size, [1280, 720]);
        assert!(!s.picture.get(Control::Contrast).auto);
        assert!(s.hotkeys && s.keys.is_empty());
        assert!(s.inputs.is_empty() && s.other_input.is_none());
    }

    #[test]
    fn the_inputs_are_kept_and_a_hand_edited_list_is_tidied() {
        let mut s = Settings {
            inputs: vec![Input {
                name: "Poster".into(),
                source: Source::Picture("poster.png".into()),
            }],
            other_input: Some(Source::Screen("one".into())),
            ..Settings::default()
        };
        assert_eq!(parse(&serde_json::to_vec(&s).unwrap()).unwrap(), s);
        let named = |name: &str, camera: &str| Input {
            name: name.into(),
            source: Source::Webcam(camera.into()),
        };
        s.inputs = vec![
            named("  ", "a"),
            named(&"x".repeat(99), "b"),
            named("twice", "b"),
        ];
        s.inputs
            .extend((0..40).map(|n| named("more", &n.to_string())));
        s.other_input = Some(Source::Webcam("b".into()));
        let read = parse(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(read.inputs.len(), INPUTS);
        assert_eq!(read.inputs[0].name.len(), INPUT_NAME);
        assert_eq!(read.other_input, None, "a webcam is `selected_camera`");
    }

    #[test]
    fn each_use_sets_its_own_starting_values_and_all_of_it_sets_all() {
        let apply = |uses| {
            let mut s = Settings::default();
            s.stack.add(Piece::new("crown"));
            s.picture.set_manual(Control::Tint, 0.5);
            s.apply(uses);
            assert_eq!(s.stack.0.len(), 1);
            s
        };
        let calls = apply(Uses {
            calls: true,
            ..Uses::default()
        });
        assert_eq!(
            (calls.framing.size, calls.camera_mode),
            ([1280, 720], Some([1280, 720, 30]))
        );
        assert_eq!(calls.picture.count_auto(), 9);
        assert!(!calls.enhance && !calls.simple_tray && !calls.looks_open);
        let look = apply(Uses {
            look: true,
            ..Uses::default()
        });
        assert!(look.enhance && look.simple_tray);
        let both = apply(Uses {
            stream: true,
            record: true,
            ..Uses::default()
        });
        assert_eq!(both.camera_mode, Some([1920, 1080, BEST]));
        assert_eq!(
            (both.countdown, both.looks_open, both.enhance),
            (3, true, false)
        );
        assert!(!both.picture.get(Control::Tint).auto);
        let all = apply(Uses::everything());
        assert_eq!(all.framing.size, [1920, 1080]);
        assert_eq!(all.camera_mode, Some([1920, 1080, BEST]));
        assert!(all.enhance && all.hotkeys && all.looks_open && !all.simple_tray);
        assert_eq!((all.countdown, all.picture.count_auto()), (3, 9));
        assert!(!all.windows_camera);
    }

    #[test]
    fn new_settings_round_trip_and_bad_files_are_kept() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().join("settings-test");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let mut s = parse(V05.as_bytes()).unwrap();
        s.stack.add(Piece::new("crown"));
        s.framing.set_size(1500, 844);
        save(&path, &s).unwrap();
        assert_eq!(load(&path).0, s);
        fs::write(&path, V05).unwrap();
        load(&path);
        assert_eq!(
            fs::read_to_string(path.with_extension("v1.json")).unwrap(),
            V05
        );
        fs::write(&path, "{ broken").unwrap();
        assert!(load(&path).1.is_some());
        assert_eq!(
            fs::read_to_string(path.with_extension("unreadable.json")).unwrap(),
            "{ broken"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
