//! The engine: a worker thread takes the newest scene and camera frame, a second thread finds the
//! face, and `open_camera_render` draws on the same graphics device as the window. The
//! interface never waits for any of it.

use super::demo::{self, Demo};
use super::slow;
use super::surprise;
use super::{
    Command, DeviceControl, EffectInfo, Engine, Group, Mode, ParamSpec, PerApp, Shown, Status,
    User, camera, controls,
    record::{self, MicState, Studio},
};
use crate::model::{Control, Framing, Picture, Piece, Scene, Source, Stack, Thumb};
use crate::output::{Fit, Format, InUse, Output, Reader};
use crate::own::{self, Own, Wear};
use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions, pos2};
use eframe::egui_wgpu::{self, wgpu};
use open_camera_effect_core::{
    EffectPack, RgbFrame,
    framing::{AspectRatio, FitMode, Framing as CoreFraming},
    pack2::{self, Effect, Layer, Trigger},
    picture::{Control as CoreControl, PictureSettings},
};
use open_camera_face::{Face, Mask, Segmenter, Tracker};
use open_camera_render::{Frame, Library, Renderer, Scene as RenderScene, SharedFrame};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender, SyncSender},
};
use std::thread;
use std::time::{Duration, Instant};

/// The preview is drawn no larger than this; photos, recordings and the camera get the full size.
const SCREEN_MAX: f32 = 1920.0; // sabotage-ok: the GPU draws it, so the preview can be full HD
/// How long minimised, with nobody watching, before the camera is let go.
const SLEEP_AFTER: Duration = Duration::from_secs(3);
/// Seconds one look takes to become the next.
const FADE: f32 = 0.25;
/// How long the still stays when the program closes while on air.
const CLOSING_STILL: Duration = Duration::from_millis(900);
const RETRY: Duration = Duration::from_secs(3);
/// Who is reading; the real question takes two seconds to answer.
const ASK_READERS_EVERY: Duration = Duration::from_secs(5);
/// Who has the camera loaded, while somebody is kept on the still: quick to answer.
const ASK_LOADED_EVERY: Duration = Duration::from_millis(500);
const THUMB: u32 = 200; // sabotage-ok: the size the renderer was timed at
/// How long the stills of the effect list wait for a face and a mask before they are drawn
/// without: loading both models takes under a second.
const STILLS_WAIT: Duration = Duration::from_secs(3);

/// The graphics device shared with the window.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Where textures are made known to the window; `None` without one.
    pub window: Option<Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>>,
}

#[derive(Default)]
struct Results {
    screen: Option<Shown>,
    plain: Option<Shown>,
    source: Option<ColorImage>,
    thumbs: HashMap<Thumb, Shown>,
    status: Option<Status>,
}

pub struct Options {
    /// The demo portrait instead of a camera.
    pub demo: bool,
    /// Holds the demo still, for pictures that must be the same every time.
    pub still: bool,
    /// The demo portrait in a dim room with a bright window behind.
    pub dark: bool,
    /// A folder of pictures the demo plays instead of its portrait.
    pub feed: Option<std::path::PathBuf>,
    pub gpu: Gpu,
    pub output: Box<dyn Output>,
    /// A picture file or a screen live in place of the webcam.
    pub input: Option<Source>,
    pub camera: Option<String>,
    pub mode: Option<Mode>,
    pub studio: Arc<dyn Studio>,
    /// Where the person's own files are kept; `None` keeps none.
    pub own: Option<std::path::PathBuf>,
}

/// A take being made.
struct Recording {
    recorder: Box<dyn record::Recorder>,
    size: [u32; 2],
    plain: bool,
    paused: bool,
    /// Held, paused, until the countdown ends.
    go: Option<Instant>,
}

/// A recorder being opened on a thread of its own: opening takes a second, at times several.
struct Starting {
    opened: Receiver<Result<Box<dyn record::Recorder>, String>>,
    size: [u32; 2],
    plain: bool,
    go: Instant,
}

/// A take nobody wanted: finished and put in the Recycle Bin.
fn discard(recorder: Box<dyn record::Recorder>) {
    let binned = recorder
        .stop()
        .and_then(|path| crate::shell::recycle(&path));
    if let Err(e) = binned {
        eprintln!("A cancelled take was left behind: {e}");
    }
}

/// Every effect of the library as the interface lists it.
pub fn catalog(library: &Library) -> Vec<EffectInfo> {
    library.effects().iter().map(info).collect()
}

/// The built-in effects and the looks of one pack. A look with the name of a built-in effect
/// is left out, so the built-in one is not replaced by a plain colour change.
pub fn library(pack: &EffectPack) -> Library {
    let mut library = Library::builtin();
    let mut pack = pack.clone();
    pack.effects.retain(|e| library.get(&e.id).is_none());
    if !pack.effects.is_empty()
        && let Ok(json) = pack.to_json()
        && let Err(e) = library.load_pack(&json, None)
    {
        eprintln!("The effect pack was left out: {e}");
    }
    library
}

/// [`library`] with the person's own files on top, and what of them was skipped.
fn with_own(pack: &EffectPack, dir: Option<&Path>) -> (Library, Vec<Own>, Vec<String>) {
    let mut library = library(pack);
    let (own, problems) = dir.map_or_else(Default::default, |d| own::load(&mut library, d));
    (library, own, problems)
}

fn info(effect: &Effect) -> EffectInfo {
    let has = |f: fn(&Layer) -> bool| effect.layers.iter().any(f);
    let hint = effect.layers.iter().find_map(|l| match l {
        Layer::Particles { trigger, .. } => match trigger {
            Trigger::MouthOpen => Some("open your mouth"),
            Trigger::Blink => Some("blink"),
            Trigger::Smile => Some("smile"),
            Trigger::BrowsUp => Some("raise your eyebrows"),
            Trigger::Tilt => Some("tilt your head"),
            Trigger::Always => None,
        },
        _ => None,
    });
    // A background is always a room: only one of those is worn at a time.
    let group = if effect.is_background() {
        Group::Room
    } else if effect.category == "Style" || has(Layer::on_screen) {
        Group::Style
    } else if has(|l| matches!(l, Layer::Warp { .. })) {
        Group::Shape
    // Landmark 10 is the top of the forehead: what hangs there is worn on the head.
    } else if has(|l| matches!(l, Layer::Sprite { landmark: 10, .. })) {
        Group::Head
    } else if has(|l| {
        matches!(
            l,
            Layer::Sprite { .. }
                | Layer::Paint { .. }
                | Layer::Particles { .. }
                | Layer::FaceLight { .. }
        )
    }) {
        Group::Face
    } else {
        Group::Colour
    };
    let params = effect
        .params
        .iter()
        .map(|p| ParamSpec {
            key: p.name.clone(),
            label: match p.name.as_str() {
                "vignette" => "Dark edges".into(),
                "bloom" => "Glow".into(),
                "saturation" => "Colour".into(),
                "blur" => "Blur".into(),
                "overlay-size" | "text-size" => "Size".into(),
                "overlay-margin" | "text-margin" => "Margin".into(),
                "overlay-opacity" => "Opacity".into(),
                "back-saturation" => "Colour behind".into(),
                "tint-amount" => "Tint".into(),
                "light" => "Light".into(),
                other => {
                    let mut letters = other.chars();
                    letters
                        .next()
                        .map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
                }
            },
            min: p.min,
            max: p.max,
            default: p.default,
        })
        .collect();
    EffectInfo {
        id: effect.id.clone(),
        name: effect.name.clone(),
        group,
        tags: effect.tags.clone(),
        description: effect.description.clone(),
        params,
        hint,
    }
}

fn core_stack(stack: &Stack) -> pack2::Stack {
    pack2::Stack {
        items: stack
            .0
            .iter()
            .map(|p| pack2::StackItem {
                effect: p.effect.clone(),
                enabled: p.on,
                strength: p.strength,
                params: p.params.clone(),
                text: p
                    .text
                    .as_ref()
                    .map(|t| pack2::Words(pack2::clean_text(&t.0))),
            })
            .collect(),
    }
}

/// With Enhance on, what Auto does is scaled by its strength, and a little sharpening and noise
/// reduction are added where the person has not set their own.
const ENHANCE_SHARPNESS: f32 = 0.35;
const ENHANCE_NOISE: f32 = 0.3;

fn core_picture(picture: &Picture, enhance: Option<f32>) -> PictureSettings {
    let get = |c| {
        let s = picture.get(c);
        if s.auto {
            CoreControl::Auto
        } else {
            CoreControl::Manual(s.value)
        }
    };
    let gentle = |c, most| match enhance {
        Some(strength) if picture.get(c).auto => CoreControl::Manual(most * strength),
        _ => get(c),
    };
    PictureSettings {
        auto_strength: enhance,
        temperature: get(Control::WhiteBalance),
        tint: get(Control::Tint),
        exposure: get(Control::Exposure),
        contrast: get(Control::Contrast),
        highlights: get(Control::Highlights),
        shadows: get(Control::Shadows),
        saturation: get(Control::Saturation),
        sharpness: gentle(Control::Sharpness, ENHANCE_SHARPNESS),
        // Auto goes on following the darkness; Enhance only sets the least.
        noise_reduction: get(Control::Noise),
        noise_floor: enhance.map(|strength| ENHANCE_NOISE * strength),
    }
}

/// A size the renderer accepts, with the same shape.
fn limit(size: [u32; 2], longest: f32) -> [u32; 2] {
    let (w, h) = (size[0].max(2) as f32, size[1].max(2) as f32);
    let k = (longest / w.max(h))
        .min((3840.0 * 2160.0 / (w * h)).sqrt())
        .min(1.0);
    [w, h].map(|v| ((v * k / 2.0).round() as u32 * 2).max(2))
}

/// The renderer's framing for the part `crop` of the turned picture. The renderer mirrors the
/// picture first and crops afterwards, so a mirrored crop is counted from the other side.
fn core_framing(
    framing: &Framing,
    source: [f32; 2],
    crop: [f32; 4],
    size: [u32; 2],
    mirror: bool,
) -> CoreFraming {
    let [rw, rh] = framing.turned(source);
    let (w, h) = ((crop[2] / rw).min(1.0), (crop[3] / rh).min(1.0));
    let x = (crop[0] / rw).clamp(0.0, 1.0 - w);
    let y = (crop[1] / rh).clamp(0.0, 1.0 - h);
    let x = if mirror { (1.0 - x - w).max(0.0) } else { x };
    CoreFraming {
        crop: [x, y, w, h],
        zoom: 1.0,
        pan: [0.0, 0.0],
        quarter_turns: framing.turn,
        mirror,
        aspect: AspectRatio::Free,
        output: Some((size[0], size[1])),
        fit: FitMode::Fill,
    }
}

/// A square around the face in the turned picture, with room for a hat; without a face, the
/// middle of the crop.
fn face_square(face: Option<&Face>, turns: u8, source: [f32; 2], crop: [f32; 4]) -> [f32; 4] {
    let [sw, sh] = source;
    let (w, h) = if turns % 2 == 1 { (sh, sw) } else { (sw, sh) };
    let Some(face) = face else {
        let side = crop[2].min(crop[3]);
        return [
            crop[0] + (crop[2] - side) / 2.0,
            crop[1] + (crop[3] - side) / 2.0,
            side,
            side,
        ];
    };
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in &face.landmarks {
        let (x, y) = match turns % 4 {
            0 => (p[0], p[1]),
            1 => (sh - p[1], p[0]),
            2 => (sw - p[0], sh - p[1]),
            _ => (p[1], sw - p[0]),
        };
        bounds = [
            bounds[0].min(x),
            bounds[1].min(y),
            bounds[2].max(x),
            bounds[3].max(y),
        ];
    }
    let side = ((bounds[2] - bounds[0]).max(bounds[3] - bounds[1]) * 2.3)
        .min(w)
        .min(h)
        .max(2.0);
    let cx = (bounds[0] + bounds[2]) / 2.0;
    let cy = (bounds[1] + bounds[3]) / 2.0 - side * 0.1;
    [
        (cx - side / 2.0).clamp(0.0, w - side),
        (cy - side / 2.0).clamp(0.0, h - side),
        side,
        side,
    ]
}

/// A texture of ours that the window can draw.
#[derive(Default)]
struct Slot {
    view: Option<wgpu::TextureView>,
    id: Option<TextureId>,
}

impl Slot {
    fn show(&mut self, gpu: &Gpu, view: &wgpu::TextureView) -> TextureId {
        if self.view.as_ref() != Some(view) {
            self.view = Some(view.clone());
            if let Some(window) = &gpu.window {
                let mut window = window.write();
                let filter = wgpu::FilterMode::Linear;
                match self.id {
                    Some(id) => {
                        window.update_egui_texture_from_wgpu_texture(&gpu.device, view, filter, id)
                    }
                    None => {
                        self.id = Some(window.register_native_texture(&gpu.device, view, filter));
                    }
                }
            }
        }
        self.id.unwrap_or_default()
    }
}

fn whole() -> egui::Rect {
    egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// One renderer and the texture it is shown through. Made when first needed.
#[derive(Default)]
struct Canvas {
    renderer: Option<Renderer>,
    slot: Slot,
}

impl Canvas {
    fn render(
        &mut self,
        gpu: &Gpu,
        shared: &SharedFrame,
        library: &Library,
        frame: &RgbFrame,
        scene: &RenderScene,
    ) -> Result<&mut Renderer, String> {
        let renderer = self.renderer.get_or_insert_with(|| {
            let mut renderer = Renderer::new(gpu.device.clone(), gpu.queue.clone());
            renderer.share_frame(shared.clone());
            renderer
        });
        let frame = Frame {
            rgb: &frame.pixels,
            width: frame.width,
            height: frame.height,
        };
        renderer
            .render(library, &frame, scene)
            .map_err(|e| format!("The picture could not be drawn ({e}). Restart Open Camera."))?;
        Ok(renderer)
    }

    /// Lets go of the renderer and its textures.
    fn free(&mut self, gpu: &Gpu) {
        if let (Some(id), Some(window)) = (self.slot.id, &gpu.window) {
            window.write().free_texture(&id);
        }
        *self = Self::default();
    }

    fn hold(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            renderer.hold();
        }
    }

    fn fade(&mut self, amount: f32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.set_fade(amount);
        }
    }

    fn shown(&mut self, gpu: &Gpu) -> Option<Shown> {
        let view = self.renderer.as_ref()?.output()?.1;
        Some(Shown {
            id: self.slot.show(gpu, view),
            uv: whole(),
        })
    }

    /// The thumbnails of `ids` on this canvas's last picture.
    fn thumbs(&mut self, gpu: &Gpu, library: &Library, ids: &[&str], budget: usize) -> Vec<Shown> {
        let Some(renderer) = &mut self.renderer else {
            return Vec::new();
        };
        renderer.set_thumbnail_width(THUMB);
        let Ok(atlas) = renderer.thumbnails(library, ids, budget) else {
            return Vec::new();
        };
        let size = atlas.texture.size();
        let (w, h) = (size.width as f32, size.height as f32);
        let id = self.slot.show(gpu, atlas.view);
        atlas
            .cells
            .iter()
            .map(|&[x, y, cw, ch]| Shown {
                id,
                uv: egui::Rect::from_min_max(
                    pos2(x as f32 / w, y as f32 / h),
                    pos2((x + cw) as f32 / w, (y + ch) as f32 / h),
                ),
            })
            .collect()
    }
}

/// Keeps only what hangs together with a tracked face (the model also marks loose things
/// beside the person) and softens the edge. `heads` are parts of the mask's width and height.
fn tidy(mask: &mut Mask, heads: &[[f32; 2]]) {
    let (w, h) = (mask.width as usize, mask.height as usize);
    if heads.is_empty() || w == 0 || mask.data.len() != w * h {
        return;
    }
    // Cells whose whole neighbourhood is person: what only touches the body by a thin join,
    // or is itself thin, falls away from this core.
    let square = |i: usize, r: usize| {
        let (x, y) = (i % w, i / w);
        (y.saturating_sub(r)..=(y + r).min(h - 1))
            .flat_map(move |v| (x.saturating_sub(r)..=(x + r).min(w - 1)).map(move |u| v * w + u))
    };
    let core: Vec<bool> = (0..w * h)
        .map(|i| square(i, 3).all(|j| mask.data[j] >= 128))
        .collect();
    let mut keep = vec![false; w * h];
    let mut next: Vec<usize> = heads
        .iter()
        .map(|p| {
            let x = ((p[0] * w as f32) as usize).min(w - 1);
            let y = ((p[1] * h as f32) as usize).min(h - 1);
            y * w + x
        })
        .collect();
    while let Some(i) = next.pop() {
        if keep[i] || !core[i] {
            continue;
        }
        keep[i] = true;
        next.extend(square(i, 1));
    }
    // Grown back over the body's own edge and hair, a little further than it was shrunk.
    let cleaned: Vec<u8> = (0..w * h)
        .map(|i| {
            if square(i, 4).any(|j| keep[j]) {
                mask.data[i]
            } else {
                0
            }
        })
        .collect();
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0;
            for v in [y.saturating_sub(1), y, (y + 1).min(h - 1)] {
                for u in [x.saturating_sub(1), x, (x + 1).min(w - 1)] {
                    sum += u32::from(cleaned[v * w + u]);
                }
            }
            mask.data[y * w + x] = (sum / 9) as u8;
        }
    }
}

struct Job {
    frame: Arc<RgbFrame>,
    turns: u8,
    mask: bool,
    seconds: f64,
}

#[derive(Clone)]
struct Tracked {
    faces: Vec<Face>,
    mask: Option<Mask>,
    error: Option<String>,
    /// When the picture they were found in was taken.
    seconds: f64,
}

/// Tracking is not asked for more often than this; drawing goes on at its own rate, with the
/// landmarks carried forward in between. Jobs only go out with a camera picture, so this is
/// 30 a second from a 30 or a 60 picture camera.
const TRACK_EVERY: Duration = Duration::from_millis(30);
/// The person mask is found on every second of those jobs, 15 a second; the shader fits it
/// to the picture's edges.
const MASK_EVERY: f64 = 0.06;
/// With nothing going out, the preview alone does with fewer findings.
const TRACK_EVERY_AT_REST: Duration = Duration::from_millis(45);
/// Finding the face only to set the exposure for it needs far fewer looks.
const TRACK_TO_METER: Duration = Duration::from_millis(200);
/// A model leaves memory when nothing has needed it for this long.
const UNLOAD_AFTER: Duration = Duration::from_secs(20); // sabotage-ok: the owner asked for 20 s
/// Landmarks are not carried further ahead than this.
const PREDICT_MOST: f64 = 0.1;

/// Where the faces are at `seconds`, going on as they moved between the last two findings.
fn predict(before: Option<&Tracked>, last: &Tracked, seconds: f64) -> Vec<Face> {
    let mut faces = last.faces.clone();
    let Some(before) = before else { return faces };
    let span = last.seconds - before.seconds;
    let ahead = (seconds - last.seconds).clamp(0.0, PREDICT_MOST);
    if span <= 0.0 || span > 0.5 {
        return faces;
    }
    let k = (ahead / span).min(1.5) as f32;
    for face in &mut faces {
        let Some(old) = before.faces.iter().find(|f| f.id == face.id) else {
            continue;
        };
        for (point, was) in face.landmarks.iter_mut().zip(&old.landmarks) {
            for (now, then) in point.iter_mut().zip(was) {
                *now += (*now - then) * k;
            }
        }
    }
    faces
}

/// A model that is loaded when first asked for and dropped when left alone.
struct Kept<T> {
    model: Option<Result<T, open_camera_face::Error>>,
    used: Instant,
}

impl<T> Kept<T> {
    fn new() -> Self {
        Self {
            model: None,
            used: Instant::now(),
        }
    }

    fn get(
        &mut self,
        load: fn() -> Result<T, open_camera_face::Error>,
    ) -> &mut Result<T, open_camera_face::Error> {
        self.used = Instant::now();
        self.model.get_or_insert_with(load)
    }

    fn rest(&mut self) {
        if self.used.elapsed() >= UNLOAD_AFTER {
            self.model = None;
        }
    }
}

/// Faces and the person mask on a thread of their own.
struct Tracking {
    jobs: SyncSender<Job>,
    done: Receiver<Tracked>,
    busy: bool,
    sent: Option<Instant>,
    last: Option<Tracked>,
    before: Option<Tracked>,
}

impl Tracking {
    fn start() -> Self {
        let (jobs, inbox) = mpsc::sync_channel::<Job>(1);
        let (outbox, done) = mpsc::channel();
        let body = move || {
            let mut tracker = Kept::<Tracker>::new();
            let mut segmenter = Kept::<Segmenter>::new();
            // The mask of the last run and when its picture was taken.
            let mut last_mask: Option<(f64, Mask)> = None;
            loop {
                tracker.rest();
                segmenter.rest();
                if segmenter.model.is_none() {
                    last_mask = None;
                }
                let job = match inbox.recv_timeout(Duration::from_secs(1)) {
                    Ok(job) => job,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                let f = &job.frame;
                let mut error = None;
                let mut faces = Vec::new();
                match tracker.get(Tracker::new) {
                    Ok(t) => {
                        t.set_quarter_turns(job.turns);
                        match t.track(&f.pixels, f.width, f.height, job.seconds) {
                            Ok(found) => faces = found.to_vec(),
                            Err(e) => error = Some(e.to_string()),
                        }
                    }
                    Err(e) => error = Some(e.to_string()),
                }
                let mut mask = None;
                if job.mask {
                    let model = segmenter.get(Segmenter::new);
                    let due = last_mask
                        .as_ref()
                        .is_none_or(|(at, _)| !(0.0..MASK_EVERY).contains(&(job.seconds - at)));
                    if due {
                        match model {
                            Ok(s) => match s.segment(&f.pixels, f.width, f.height) {
                                Ok(found) => {
                                    let mut found = found.clone();
                                    let heads: Vec<[f32; 2]> = faces
                                        .iter()
                                        .map(|face| {
                                            // Landmark 1 is the tip of the nose.
                                            let nose = face.landmarks[1];
                                            [nose[0] / f.width as f32, nose[1] / f.height as f32]
                                        })
                                        .collect();
                                    tidy(&mut found, &heads);
                                    last_mask = Some((job.seconds, found));
                                }
                                Err(e) => error = Some(e.to_string()),
                            },
                            Err(e) => error = Some(e.to_string()),
                        }
                    }
                    mask = last_mask.as_ref().map(|(_, m)| m.clone());
                }
                let tracked = Tracked {
                    faces,
                    mask,
                    error,
                    seconds: job.seconds,
                };
                if outbox.send(tracked).is_err() {
                    break;
                }
            }
        };
        let _ = thread::Builder::new().name("tracking".into()).spawn(body);
        Self {
            jobs,
            done,
            busy: false,
            sent: None,
            last: None,
            before: None,
        }
    }

    /// Hands over a picture when the thread is free, and takes what is ready. Never waits.
    /// Returns what was newly found.
    fn step(&mut self, job: Option<Job>, every: Duration) -> Option<&Tracked> {
        let mut new = false;
        while let Ok(tracked) = self.done.try_recv() {
            self.busy = false;
            self.before = self.last.replace(tracked);
            new = true;
        }
        if let Some(job) = job
            && !self.busy
            && self.sent.is_none_or(|t| t.elapsed() >= every)
            && self.jobs.try_send(job).is_ok()
        {
            self.busy = true;
            self.sent = Some(Instant::now());
        }
        self.last.as_ref().filter(|_| new)
    }

    /// The faces and mask for a picture taken at `seconds`.
    fn at(&self, seconds: f64) -> (Vec<Face>, Option<Mask>) {
        match &self.last {
            Some(last) => (
                predict(self.before.as_ref(), last, seconds),
                last.mask.clone(),
            ),
            None => Default::default(),
        }
    }

    /// Nothing needs faces now: what was found is forgotten, so it cannot come back stale.
    fn forget(&mut self) {
        (self.last, self.before) = (None, None);
    }
}

/// The picture being worked on: a camera frame and what is known about it.
#[derive(Clone)]
struct Current {
    frame: Arc<RgbFrame>,
    faces: Vec<Face>,
    mask: Option<Mask>,
    seconds: f64,
}

/// Hide me takes effect where it is pressed, not when the worker gets to the command: a
/// picture being drawn at that moment is dropped instead of sent.
fn press(hide: &AtomicBool, command: &Command) {
    match command {
        Command::Hide(on) => hide.store(*on, Ordering::SeqCst),
        Command::ToggleHide => {
            hide.fetch_xor(true, Ordering::SeqCst);
        }
        _ => {}
    }
}

pub struct Local {
    hide: Arc<AtomicBool>,
    catalog: Vec<EffectInfo>,
    /// The effects themselves, for what the catalog does not say.
    library: Library,
    pack: EffectPack,
    own_dir: Option<std::path::PathBuf>,
    own: Vec<Own>,
    /// What was skipped at the start, in words.
    skipped: Vec<String>,
    commands: Option<Sender<Command>>,
    results: Arc<Mutex<Results>>,
    worker: Option<thread::JoinHandle<()>>,
    status: Status,
    screen: Option<Shown>,
    plain: Option<Shown>,
    source: Option<TextureHandle>,
    thumbs: HashMap<Thumb, Shown>,
}

impl Local {
    pub fn new(options: Options, pack: &EffectPack, ctx: egui::Context) -> Self {
        let (loaded, own, skipped) = with_own(pack, options.own.as_deref());
        let catalog = catalog(&loaded);
        let own_dir = options.own.clone();
        let pack = pack.clone();
        let kept = pack.clone();
        let (commands, inbox) = mpsc::channel();
        let results = Arc::new(Mutex::new(Results::default()));
        let (shared, pack) = (results.clone(), pack.clone());
        let hide: Arc<AtomicBool> = Arc::default();
        let flag = hide.clone();
        let wake = commands.clone();
        let body = move || {
            let mut worker = Worker::new(options, &pack, shared, ctx);
            worker.hide = flag;
            worker.wake = Some(wake);
            worker.run(inbox);
        };
        let worker = thread::Builder::new()
            .name("engine".into())
            .spawn(body)
            .expect("the engine thread starts");
        Self {
            hide,
            catalog,
            library: loaded,
            pack: kept,
            own_dir,
            own,
            skipped,
            commands: Some(commands),
            results,
            worker: Some(worker),
            status: Status::default(),
            screen: None,
            plain: None,
            source: None,
            thumbs: HashMap::new(),
        }
    }
}

impl Local {
    /// The files of the person's that did not load at the start, in words.
    pub fn skipped(&self) -> Option<String> {
        (!self.skipped.is_empty()).then(|| {
            format!(
                "Not loaded from your files: {}. Remove it in the data folder or add it again.",
                self.skipped.join("; ")
            )
        })
    }

    fn reload(&mut self) {
        let (library, own, _) = with_own(&self.pack, self.own_dir.as_deref());
        self.catalog = catalog(&library);
        self.library = library;
        self.own = own;
        self.send(Command::Reload);
    }
}

impl Engine for Local {
    fn catalog(&self) -> &[EffectInfo] {
        &self.catalog
    }
    fn own(&self) -> &[Own] {
        &self.own
    }
    fn add_own(&mut self, file: &Path, wear: Option<Wear>) -> Result<Own, String> {
        let dir = self.own_dir.clone().ok_or("this run keeps no files")?;
        let library = with_own(&self.pack, Some(&dir)).0;
        let added = own::add(&dir, file, wear, &library)?;
        self.reload();
        Ok(added)
    }
    fn remove_own(&mut self, folder: &str) -> Result<(), String> {
        let dir = self.own_dir.clone().ok_or("this run keeps no files")?;
        own::remove(&dir, folder, crate::shell::recycle)?;
        self.reload();
        Ok(())
    }
    fn send(&mut self, command: Command) {
        press(&self.hide, &command);
        if let Some(c) = &self.commands {
            let _ = c.send(command);
        }
    }
    fn remote(&self) -> Option<Box<dyn Fn(Command) + Send>> {
        let commands = self.commands.clone()?;
        let hide = self.hide.clone();
        Some(Box::new(move |command| {
            press(&hide, &command);
            let _ = commands.send(command);
        }))
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let new = std::mem::take(&mut *self.results.lock().unwrap());
        if let Some(image) = new.source {
            match &mut self.source {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.source = Some(ctx.load_texture("source", image, TextureOptions::LINEAR));
                }
            }
        }
        if let Some(status) = new.status {
            self.status = status;
            self.screen = new.screen;
            self.plain = new.plain;
            self.thumbs = new.thumbs;
        }
    }
    fn status(&self) -> &Status {
        &self.status
    }
    fn screen(&self) -> Option<Shown> {
        self.screen
    }
    fn plain(&self) -> Option<Shown> {
        self.plain
    }
    fn source(&self) -> Option<Shown> {
        self.source.as_ref().map(|t| Shown {
            id: t.id(),
            uv: whole(),
        })
    }
    fn default_text(&self, id: &str) -> Option<String> {
        self.library.get(id)?.layers.iter().find_map(|l| match l {
            Layer::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
    }
    fn surprise(&self, worn: &Stack, seed: u64) -> Vec<Piece> {
        surprise::pick(&self.catalog, &self.library, worn, seed)
    }
    fn thumb(&self, which: &Thumb) -> Option<Shown> {
        self.thumbs.get(which).copied()
    }
}

impl Drop for Local {
    /// Closing the channel makes the worker finish: still picture out, recording closed.
    fn drop(&mut self) {
        // The hotkeys hold a sender of their own, so closing ours is not enough.
        self.send(Command::Quit);
        self.commands = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The pictures in the effect list: each drawn once for what is worn, not live, and kept while
/// the list is open. Drawing two dozen effects sixty times a second, with both models running
/// for them, was the most expensive thing the program did.
#[derive(Default)]
struct Stills {
    /// What is worn in them.
    stack: Stack,
    /// Those in sight.
    wanted: Vec<String>,
    /// When something in sight began to wait for its picture.
    since: Option<Instant>,
    /// Every effect there is: each has its own place in one texture, so that scrolling moves none.
    all: Vec<String>,
    drawn: HashSet<String>,
    /// Kept while a new one is awaited.
    shown: HashMap<String, Shown>,
}

impl Stills {
    fn ask(&mut self, scene: &Scene) {
        let tries = || {
            scene.thumbs.iter().filter_map(|t| match t {
                Thumb::Try(id) => Some(id),
                Thumb::Worn(_) => None,
            })
        };
        if tries().next().is_none() {
            *self = Self::default();
            return;
        }
        if self.stack != scene.stack {
            self.stack = scene.stack.clone();
            self.drawn.clear();
        }
        if !self.wanted.iter().eq(tries()) {
            self.wanted = tries().cloned().collect();
        }
        if self.next().is_none() {
            self.since = None;
        } else if self.since.is_none() {
            self.since = Some(Instant::now());
        }
    }

    /// The next one in sight without its picture. One is drawn per camera picture: all at once
    /// would hold the camera up.
    fn next(&self) -> Option<&String> {
        self.wanted.iter().find(|id| !self.drawn.contains(*id))
    }
}

struct Worker {
    dark: bool,
    hide: Arc<AtomicBool>,
    library: Library,
    pack: EffectPack,
    own_dir: Option<std::path::PathBuf>,
    gpu: Gpu,
    results: Arc<Mutex<Results>>,
    ctx: egui::Context,
    demo: Option<Demo>,
    still: bool,
    output: Box<dyn Output>,
    /// The Windows camera switch and fit last given to the output.
    windows_camera: Option<bool>,
    fit: Option<Fit>,
    /// Who is reading, asked on a thread of its own.
    readers: Arc<Mutex<Vec<Reader>>>,
    asked_readers: Option<Instant>,
    scene: Scene,
    status: Status,
    wanted: Option<Mode>,
    wanted_camera: Option<String>,
    /// A picture file or a screen live in place of the webcam.
    other: Option<Source>,
    /// Programs the person keeps on the still picture, by name, for this run.
    stills_for: BTreeSet<String>,
    /// Their processes, given to the camera with every picture.
    blocked: Vec<u32>,
    /// Who has the camera loaded, asked while somebody is kept on the still.
    loaded: Arc<Mutex<Vec<Reader>>>,
    asked_loaded: Option<Instant>,
    /// When each reading program was first seen.
    since: HashMap<String, Instant>,
    started: bool,
    capture: Option<camera::Capture>,
    feed: Option<demo::Feed>,
    feed_from: Option<std::path::PathBuf>,
    /// Wakes the worker from another thread.
    wake: Option<Sender<Command>>,
    /// Something changed that wants drawing even without a new picture.
    dirty: bool,
    drawn_at: Instant,
    minimised: Option<Instant>,
    asleep: bool,
    /// What the window was last given, kept when a tick draws nothing.
    shown: (Option<Shown>, Option<Shown>, HashMap<Thumb, Shown>),
    /// When the picture waiting to be read back was drawn, and its size.
    ahead: Option<(Instant, [u32; 2])>,
    tracking: Tracking,
    /// The newest camera frame, and the one on screen with its faces.
    newest: Option<Arc<RgbFrame>>,
    current: Option<Current>,
    /// What goes out, and what is shown too unless the preview differs from it.
    /// The camera picture on the card, uploaded once for all canvases.
    frames: SharedFrame,
    main: Canvas,
    preview: Canvas,
    plain: Canvas,
    tries: Canvas,
    worn: Canvas,
    /// The tray's thumbnails as last drawn, what they were drawn for, and how long ago.
    worn_shown: Vec<(Thumb, Shown)>,
    worn_for: (Vec<Thumb>, u32),
    stills: Stills,
    clock: Instant,
    want_on_air: bool,
    /// The demo's webcam is pretending to be gone.
    demo_lost: Option<super::Lost>,
    tried_at: Option<Instant>,
    output_format: Option<Format>,
    studio: Arc<dyn Studio>,
    starting: Option<Starting>,
    recording: Option<Recording>,
    /// The take being finished, on a thread of its own.
    saving: Option<thread::JoinHandle<Result<std::path::PathBuf, String>>>,
    camera_link: String,
    /// The camera the microphone was last looked for.
    mic_of: Option<String>,
    mic_checked: bool,
    meter: Option<Box<dyn record::Meter>>,
    /// The picture without pieces, for a take "without effects".
    bare: Canvas,
    recorded_at: Option<Instant>,
    sent_at: Option<Instant>,
    photo: Option<std::path::PathBuf>,
    still_picture: ([u32; 2], Arc<Vec<u8>>),
    /// When the last change of look began.
    fading: Option<Instant>,
    /// Draws the worn effects again, one left out, to time them; never shown or sent.
    probe: Canvas,
    watch: slow::Watch,
    meters: Meters,
}

/// What is counted for the Status view.
struct Meters {
    since: Instant,
    /// The webcam's arrivals when last counted.
    arrived: u64,
    /// Arrivals so far, and pictures never drawn.
    counts: [u64; 2],
    sampled: Option<Instant>,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            arrived: 0,
            counts: [0; 2],
            sampled: None,
        }
    }
}

/// How often a picture is waited for, to know how long one takes.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

impl Worker {
    fn new(
        options: Options,
        pack: &EffectPack,
        results: Arc<Mutex<Results>>,
        ctx: egui::Context,
    ) -> Self {
        Self {
            hide: Arc::default(),
            library: with_own(pack, options.own.as_deref()).0,
            pack: pack.clone(),
            watch: slow::Watch::remembering(options.own.as_ref().map(|d| d.join("slow-told.txt"))),
            own_dir: options.own,
            gpu: options.gpu,
            results,
            ctx,
            demo: options
                .demo
                .then(|| Demo::new(options.dark, options.feed.as_deref())),
            feed_from: options.feed,
            dark: options.dark,
            still: options.still,
            output: options.output,
            windows_camera: None,
            fit: None,
            readers: Arc::default(),
            asked_readers: None,
            scene: Scene::default(),
            status: Status::default(),
            wanted: options.mode,
            wanted_camera: options.camera,
            other: options.input,
            stills_for: BTreeSet::new(),
            blocked: Vec::new(),
            loaded: Arc::default(),
            asked_loaded: None,
            since: HashMap::new(),
            started: false,
            capture: None,
            feed: None,
            wake: None,
            dirty: true,
            drawn_at: Instant::now(),
            minimised: None,
            asleep: false,
            shown: Default::default(),
            ahead: None,
            tracking: Tracking::start(),
            newest: None,
            current: None,
            frames: SharedFrame::default(),
            main: Canvas::default(),
            preview: Canvas::default(),
            plain: Canvas::default(),
            tries: Canvas::default(),
            worn: Canvas::default(),
            worn_shown: Vec::new(),
            worn_for: (Vec::new(), 0),
            stills: Stills::default(),
            clock: Instant::now(),
            want_on_air: false,
            demo_lost: None,
            tried_at: None,
            output_format: None,
            studio: options.studio,
            starting: None,
            recording: None,
            saving: None,
            camera_link: String::new(),
            mic_of: None,
            mic_checked: false,
            meter: None,
            bare: Canvas::default(),
            recorded_at: None,
            sent_at: None,
            photo: None,
            still_picture: Default::default(),
            fading: None,
            probe: Canvas::default(),
            meters: Meters::default(),
        }
    }

    fn period(&self) -> Duration {
        Duration::from_secs(1) / self.status.mode.map_or(30, |m| m.fps.clamp(1, 240)) // sabotage-ok: the owner asked for no rate cap; the test edits are for reading back one picture late
    }

    fn run(mut self, inbox: Receiver<Command>) {
        let mut next = Instant::now();
        loop {
            // A camera wakes the worker itself; the timer is for when nothing arrives, and for
            // the held demo picture.
            let idle = if self.capture.is_some() || self.feed.is_some() {
                Duration::from_millis(100)
            } else {
                self.period()
            };
            match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Command::Quit) => break,
                Ok(Command::Frame) => {}
                Ok(command) => {
                    self.handle(command);
                    self.dirty = true;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            self.tick();
            next = Instant::now() + idle;
        }
        self.close();
    }

    fn hidden(&self) -> bool {
        self.hide.load(Ordering::SeqCst)
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Scene(scene) => {
                if scene.sources && !self.scene.sources {
                    self.list_sources();
                }
                if scene.fade != self.scene.fade {
                    self.main.hold();
                    self.preview.hold();
                    self.fading = Some(Instant::now());
                }
                self.scene = *scene;
            }
            Command::Start => self.open(false),
            // While the webcam is lost only that webcam is tried: never another by itself.
            Command::Refresh if self.status.lost.is_some() => self.tried_at = None,
            Command::Refresh => self.open(true),
            Command::Camera(name) => {
                self.other = None;
                self.wanted_camera = Some(name);
                self.open(true);
            }
            Command::Input(Source::Webcam(name)) => self.handle(Command::Camera(name)),
            Command::Input(source) => {
                self.other = Some(source);
                self.open(true);
            }
            Command::ListSources => self.list_sources(),
            Command::Still(name, on) => {
                if on {
                    self.stills_for.insert(name);
                } else {
                    self.stills_for.remove(&name);
                }
                self.asked_loaded = None;
                self.ask_readers();
            }
            Command::Mode(mode) => {
                self.wanted = Some(mode);
                if self.demo.is_some() {
                    // As a camera would: the rate asked for if it has it, else its best.
                    self.status.mode = self
                        .status
                        .modes
                        .iter()
                        .filter(|m| (m.width, m.height) == (mode.width, mode.height))
                        .max_by_key(|m| (m.fps == mode.fps, m.fps))
                        .copied()
                        .or(Some(mode));
                    self.feed_demo();
                } else {
                    self.open(true);
                }
            }
            Command::Control { id, value, auto } => self.control(id, value, auto),
            Command::OnAir(on) => {
                self.want_on_air = on;
                self.status.problem = None;
                if !on {
                    self.stop_output();
                }
            }
            Command::Hide(_) | Command::ToggleHide => self.hide_changed(),
            Command::Quit | Command::Frame => {}
            Command::Retry => self.tried_at = None,
            Command::DemoLost(why) => {
                self.demo_lost = why;
                if let Some(why) = why
                    && self.demo.is_some()
                {
                    self.lose(why);
                }
            }
            Command::Minimised(on) => self.minimised = on.then(Instant::now),
            // shortcut: pictures pause while Windows asks; move off this thread if it shows.
            Command::Install => match (self.output.needs_filter(), self.output.install()) {
                (first, Ok(())) => {
                    self.status.problem = None;
                    self.status.note = Some("The camera is installed.".into());
                    // OBS was standing in; from now on it is our own.
                    if self.demo.is_none() && !self.output.needs_filter() {
                        self.stop_output();
                        self.output = Box::<crate::output::VcamOutput>::default();
                    }
                    // Start was pressed and led here: it starts by itself, unless Windows
                    // was told no. An update of an installed one starts nothing.
                    if first {
                        self.want_on_air = !self.output.needs_filter();
                    }
                }
                (_, Err(e)) => {
                    self.status.problem =
                        Some(format!("The camera was not installed: {e}. Try again."));
                }
            },
            Command::Record(Some(take)) => self.start_recording(take),
            Command::Record(None) => self.stop_recording(),
            Command::Pause(on) => {
                if let Some(r) = &mut self.recording {
                    r.paused = on;
                    if on {
                        r.recorder.pause();
                    } else {
                        r.recorder.resume();
                    }
                }
            }
            Command::Forget => self.status.saved = None,
            Command::SlowSeen => self.status.slow = None,
            Command::Photo(path) => self.photo = Some(path),
            Command::Reload => {
                self.library = with_own(&self.pack, self.own_dir.as_deref()).0;
                // Another list has other places.
                self.stills = Stills::default();
            }
        }
    }

    /// Acts at once, between two frames: the still is out before the next picture is drawn.
    fn hide_changed(&mut self) {
        self.status.hidden = self.hidden();
        if self.status.hidden
            && let Some(f) = self.output_format
        {
            let still = self.still_at(f.width, f.height);
            if let Err(e) = self.output.push_rgba(&still) {
                self.status.problem = Some(e);
            }
            self.sent_at = Some(Instant::now());
        }
    }

    fn still_at(&mut self, width: u32, height: u32) -> Arc<Vec<u8>> {
        if self.still_picture.0 != [width, height] {
            self.still_picture = ([width, height], Arc::new(crate::still::rgba(width, height)));
        }
        self.still_picture.1.clone()
    }

    fn start_recording(&mut self, take: super::Take) {
        if self.recording.is_some() || self.starting.is_some() {
            return;
        }
        self.status.problem = None;
        let framing = self.scene.framing;
        // Video wants even sides, which `limit` gives.
        let size = limit(framing.size, 3840.0);
        let microphone = match &self.status.microphone {
            MicState::Available(m) if take.sound => Some(m.clone()),
            _ => None,
        };
        if let Err(e) = std::fs::create_dir_all(&take.folder) {
            self.status.problem = Some(format!("Recording did not start: {e}."));
            return;
        }
        let settings = record::Settings {
            path: record::file_name(&take.folder, crate::shell::now()),
            width: size[0],
            height: size[1],
            fps: framing.fps,
            microphone,
        };
        let (send, opened) = mpsc::channel();
        let studio = self.studio.clone();
        thread::spawn(move || {
            // Cancelled meanwhile: nobody takes it, so it is thrown away here.
            if let Err(mpsc::SendError(Ok(recorder))) = send.send(studio.start(settings)) {
                discard(recorder);
            }
        });
        self.status.saved = None;
        self.starting = Some(Starting {
            opened,
            size,
            plain: take.plain,
            go: take.at,
        });
    }

    fn stop_recording(&mut self) {
        // Still opening: letting go of the channel is enough.
        self.starting = None;
        let Some(recording) = self.recording.take() else {
            return;
        };
        if recording.go.is_some() {
            thread::spawn(move || discard(recording.recorder));
            return;
        }
        self.finish_saving();
        self.saving = Some(thread::spawn(move || recording.recorder.stop()));
    }

    /// Waits for the take being finished, if any, and says how it went.
    fn finish_saving(&mut self) {
        let Some(saving) = self.saving.take() else {
            return;
        };
        let done = saving
            .join()
            .unwrap_or_else(|_| Err("the recorder stopped unexpectedly".into()));
        match done {
            Ok(path) => {
                let name = path.file_name().map(std::ffi::OsStr::to_string_lossy);
                self.status.note = Some(format!("Video saved: {}", name.unwrap_or_default()));
                self.status.saved = Some(path);
            }
            Err(e) => {
                self.status.problem =
                    Some(format!("The video was not saved: {e}. Try another folder."));
            }
        }
    }

    /// The recorder once it has opened, held paused until the countdown ends.
    fn follow_start(&mut self) {
        if let Some(starting) = &self.starting {
            match starting.opened.try_recv() {
                Ok(Ok(recorder)) => {
                    let early = Instant::now() < starting.go;
                    if early {
                        recorder.pause();
                    }
                    self.recorded_at = None;
                    self.recording = Some(Recording {
                        recorder,
                        size: starting.size,
                        plain: starting.plain,
                        paused: false,
                        go: early.then_some(starting.go),
                    });
                    self.starting = None;
                }
                Ok(Err(e)) => {
                    self.status.problem = Some(format!("Recording did not start: {e}"));
                    self.starting = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status.problem = Some("Recording did not start.".into());
                    self.starting = None;
                }
            }
        }
        if let Some(r) = &mut self.recording
            && r.go.is_some_and(|go| Instant::now() >= go)
        {
            r.go = None;
            r.recorder.resume();
        }
    }

    /// The take's state, the webcam's microphone and its level.
    fn listen(&mut self) {
        self.follow_start();
        if let Some(r) = &self.recording
            && let Some(reason) = r.recorder.status().stopped
        {
            self.stop_recording();
            self.finish_saving();
            self.status.problem = Some(reason);
        }
        if self.saving.as_ref().is_some_and(|s| s.is_finished()) {
            self.finish_saving();
        }
        self.status.take = self
            .recording
            .as_ref()
            .filter(|r| r.go.is_none())
            .map(|r| (r.recorder.status(), r.paused));
        self.status.starting =
            self.starting.is_some() || self.recording.as_ref().is_some_and(|r| r.go.is_some());
        // Looked for again when the webcam changes, and each time the bar is opened.
        let opened = self.scene.meter && !self.mic_checked;
        if opened || self.mic_of != self.status.camera {
            self.mic_of.clone_from(&self.status.camera);
            self.status.microphone = if self.mic_of.is_some() {
                self.studio.microphone(&self.camera_link)
            } else {
                MicState::None
            };
            self.meter = None;
        }
        self.mic_checked = self.scene.meter;
        match &self.status.microphone {
            // The microphone is in use only while the bar shows it.
            MicState::Available(m) if self.scene.meter => {
                if self.meter.is_none() {
                    self.meter = self.studio.meter(m).ok();
                }
            }
            _ => self.meter = None,
        }
        self.status.level = self.meter.as_ref().map_or(0.0, |m| m.level());
    }

    /// Starts the chosen camera; with `again` also looks for cameras anew.
    fn open(&mut self, again: bool) {
        self.status.problem = None;
        self.status.lost = None;
        if self.demo.is_some() {
            self.status.cameras = vec!["Demo camera".into()];
            // Another input is only pretended: the demo's picture stays.
            self.status.camera = self.other.is_none().then(|| "Demo camera".into());
            self.status.modes = [(1920, 1080), (1280, 720), (640, 480)]
                .iter()
                .flat_map(|&(width, height)| {
                    [24, 30, 60, 90, 120].map(|fps| Mode { width, height, fps })
                })
                .collect();
            let wanted = self.wanted;
            self.status.mode.get_or_insert(wanted.unwrap_or(Mode {
                width: 1280, // sabotage-ok: the demo starts at 720p30
                height: 720, // sabotage-ok: the demo starts at 720p30
                fps: 30,
            }));
            if self.status.controls.is_empty() {
                self.status.controls = demo_controls();
            }
            self.started = true;
            self.feed_demo();
            return;
        }
        // Stop the old stream before asking Windows about cameras.
        self.capture = None;
        self.newest = None;
        self.current = None;
        self.started = false;
        self.status.modes.clear();
        self.status.mode = None;
        self.status.controls.clear();
        if self.other.is_some() {
            self.status.camera = None;
            // No webcam, so no microphone of one.
            self.camera_link.clear();
            self.open_other();
            return;
        }
        let cameras = match camera::list() {
            Ok(list) => list,
            Err(e) => {
                self.status.problem = Some(e);
                return;
            }
        };
        self.status.cameras = cameras.iter().map(|c| c.0.clone()).collect();
        let wanted = self.wanted_camera.clone();
        let found = cameras
            .iter()
            .find(|c| Some(&c.0) == wanted.as_ref())
            .or(cameras.first());
        let Some((name, index, link)) = found else {
            self.status.camera = None;
            self.status.problem = Some("No webcam was found. Plug one in, then press F5.".into());
            return;
        };
        if let Some(w) = &wanted
            && w != name
            && again
        {
            self.status.problem = Some(format!("{w} is not connected, so {name} is in use."));
        }
        self.status.camera = Some(name.clone());
        self.camera_link.clone_from(link);
        let wake = self.waker();
        self.capture = Some(camera::Capture::start(
            name.clone(),
            index.clone(),
            self.wanted,
            wake,
        ));
        self.started = true;
    }

    fn open_other(&mut self) {
        let wake = self.waker();
        self.capture = match self.other.clone() {
            Some(Source::Picture(path)) => Some(camera::Capture::picture(path, wake)),
            Some(Source::Screen(device)) => Some(camera::Capture::screen(device, wake)),
            _ => None,
        };
        self.started = self.capture.is_some();
    }

    fn list_sources(&mut self) {
        if self.demo.is_some() {
            self.status.screens = vec!["Demo screen".into()];
            return;
        }
        if let Ok(cameras) = camera::list() {
            self.status.cameras = cameras.into_iter().map(|c| c.0).collect();
        }
        self.status.screens = super::screen::list();
    }

    /// The running webcam stopped. It is remembered by name and tried again.
    fn lose(&mut self, why: super::Lost) {
        self.capture = None;
        self.feed = None;
        self.newest = None;
        self.current = None;
        self.ahead = None;
        self.shown = Default::default();
        self.status.lost = Some(why);
        self.tried_at = Some(Instant::now());
        // The still goes out at once.
        self.sent_at = None;
    }

    /// Every 3 s, or at once when asked. It stays lost until a picture arrives.
    fn retry(&mut self) {
        if self.status.lost.is_none()
            || self.asleep
            || self.tried_at.is_some_and(|t| t.elapsed() < RETRY)
        {
            return;
        }
        self.tried_at = Some(Instant::now());
        if self.demo.is_some() {
            if self.demo_lost.is_none() {
                self.feed_demo();
            }
            return;
        }
        if self.capture.is_some() {
            return;
        }
        if self.other.is_some() {
            self.open_other();
            return;
        }
        let (Some(name), Ok(cameras)) = (self.status.camera.clone(), camera::list()) else {
            return;
        };
        self.status.cameras = cameras.iter().map(|c| c.0.clone()).collect();
        match cameras.into_iter().find(|c| c.0 == name) {
            Some((name, index, link)) => {
                self.camera_link = link;
                let wake = self.waker();
                self.capture = Some(camera::Capture::start(name, index, self.wanted, wake));
            }
            None => self.status.lost = Some(super::Lost::Unplugged),
        }
    }

    /// Others see the still while there is no picture to send.
    fn still_while_lost(&mut self) {
        let fps = self.scene.framing.fps.max(1);
        let due = |last: Option<Instant>| {
            last.is_none_or(|t| t.elapsed() >= Duration::from_secs(1) / fps)
        };
        if self.status.lost.is_none() {
            return;
        }
        if self.want_on_air && due(self.sent_at) {
            self.send_still();
        }
        if let Some(size) = self
            .recording
            .as_ref()
            .filter(|r| !r.paused && r.go.is_none() && due(self.recorded_at))
            .map(|r| r.size)
        {
            let still = self.still_at(size[0], size[1]);
            self.record_frame(&still, size, size, Instant::now());
        }
    }

    fn waker(&self) -> Box<dyn Fn() + Send> {
        let wake = self.wake.clone();
        Box::new(move || {
            if let Some(w) = &wake {
                let _ = w.send(Command::Frame);
            }
        })
    }

    /// The demo delivers like a camera, except when held still for a picture or a test.
    fn feed_demo(&mut self) {
        if self.still || self.wake.is_none() {
            return;
        }
        let Some(mode) = self.status.mode else { return };
        if self.feed.as_ref().is_none_or(|f| f.mode != mode) {
            self.feed = None;
            let from = self.feed_from.as_deref();
            self.feed = Some(demo::Feed::start(mode, self.dark, from, self.waker()));
        }
    }

    /// Minimised with nobody to send to: the camera is let go after a moment, and taken again
    /// when the window comes back.
    fn sleep_or_wake(&mut self) {
        let wanted = self.want_on_air
            || self.recording.is_some()
            || self.starting.is_some()
            || self.photo.is_some();
        let away = self
            .minimised
            .is_some_and(|since| since.elapsed() >= SLEEP_AFTER);
        if away && !wanted && !self.asleep {
            self.asleep = true;
            (self.capture, self.feed) = (None, None);
            (self.newest, self.current) = (None, None);
        } else if self.asleep && (self.minimised.is_none() || wanted) {
            self.asleep = false;
            if self.started && self.status.lost.is_none() {
                self.open(false);
            }
        }
    }

    fn control(&mut self, id: u32, value: i32, auto: bool) {
        if self.demo.is_none() {
            let Some(name) = self.status.camera.clone() else {
                return;
            };
            if let Err(e) = controls::set(&name, id, value, auto) {
                self.status.problem = Some(e);
            }
        }
        if let Some(c) = self.status.controls.iter_mut().find(|c| c.id == id) {
            c.value = value;
            c.auto = auto;
        }
    }

    /// A new camera frame, if there is one.
    fn read_camera(&mut self) -> Option<RgbFrame> {
        if let Some(feed) = &self.feed {
            let mut latest = feed.latest.lock().unwrap();
            self.meters.counts = [latest.arrived, latest.dropped];
            return latest.frame.take();
        }
        if let Some(demo) = &self.demo {
            if self.asleep || self.demo_lost.is_some() {
                return None;
            }
            let mode = self.status.mode.filter(|_| self.started)?;
            return Some(demo.frame(0.6, mode.width, mode.height));
        }
        let capture = self.capture.as_ref()?;
        let mut latest = capture.latest.lock().unwrap();
        self.meters.counts = [latest.arrived, latest.dropped];
        let frame = latest.frame.take();
        if let Some(error) = latest.error.take() {
            drop(latest);
            if self.other.is_some() {
                self.status.problem = Some(error);
                self.lose(super::Lost::Gone);
                return None;
            }
            // Still listed: somebody else has it. Gone from the list: unplugged.
            let listed = camera::list().is_ok_and(|all| {
                all.iter()
                    .any(|c| Some(&c.0) == self.status.camera.as_ref())
            });
            self.lose(if listed {
                super::Lost::Busy
            } else {
                super::Lost::Unplugged
            });
            return None;
        }
        let first = self.status.modes.is_empty() && !latest.modes.is_empty();
        if first {
            self.status.modes = latest.modes.clone();
            self.status.mode = latest.mode;
        }
        drop(latest);
        if first && let Some(name) = &self.status.camera {
            self.status.controls = controls::list(name);
        }
        frame
    }

    /// Who is reading, and which processes are to get the still picture.
    fn ask_readers(&mut self) {
        let running = self.output.running();
        let wanted = running || self.scene.sources;
        let due = |last: Option<Instant>, every| last.is_none_or(|t: Instant| t.elapsed() > every);
        let ask = |ask: InUse, into: &Arc<Mutex<Vec<Reader>>>| {
            let into = into.clone();
            thread::spawn(move || {
                // A question that failed keeps the last answer: an empty one would show the
                // person again to a program kept on the still.
                if let Ok(found) = ask() {
                    *into.lock().unwrap() = found;
                }
            });
        };
        if let Some(in_use) = self.output.cameras_in_use()
            && wanted
            && due(self.asked_readers, ASK_READERS_EVERY)
        {
            self.asked_readers = Some(Instant::now());
            ask(in_use, &self.readers);
        }
        // A program kept on the still has a new number when it starts again.
        if let Some(loaded) = self.output.loaded_by()
            && running
            && !self.stills_for.is_empty()
            && due(self.asked_loaded, ASK_LOADED_EVERY)
        {
            self.asked_loaded = Some(Instant::now());
            ask(loaded, &self.loaded);
        }
        let readers = if wanted {
            self.readers.lock().unwrap().clone()
        } else {
            Vec::new()
        };
        let names = crate::output::names(&readers);
        self.since.retain(|name, _| names.contains(name));
        self.status.users = names
            .iter()
            .map(|name| {
                let mine = || readers.iter().filter(|r| &r.name == name);
                // One process of it that cannot be kept on the still is enough for no switch.
                let control = [PerApp::Windows, PerApp::Update, PerApp::Unknown]
                    .into_iter()
                    .find(|c| mine().any(|r| r.control == *c))
                    .unwrap_or(PerApp::Yes);
                User {
                    name: name.clone(),
                    since: *self.since.entry(name.clone()).or_insert_with(Instant::now),
                    control,
                    still: self.stills_for.contains(name),
                }
            })
            .collect();
        // Worked out anew each time: a number may pass to another program.
        let loaded = self.loaded.lock().unwrap();
        self.blocked.clear();
        for r in readers.iter().chain(loaded.iter()) {
            if self.stills_for.contains(&r.name) && !self.blocked.contains(&r.pid) {
                self.blocked.push(r.pid);
            }
        }
        drop(loaded);
        self.status.readers = if running { names } else { Vec::new() };
    }

    /// The effects drawn or about to be.
    fn drawn_effects(&self) -> Vec<String> {
        let worn = self
            .scene
            .screen_stack()
            .0
            .into_iter()
            .chain(self.scene.output_stack().0)
            .filter(|p| p.on)
            .map(|p| p.effect);
        // A still that is drawn needs nothing found any more.
        let tried = (self.stills.wanted.iter())
            .filter(|id| !self.stills.drawn.contains(*id))
            .cloned();
        worn.chain(tried).collect()
    }

    /// Whether anything on screen or going out has one of these layers.
    fn draws(&self, which: fn(&Layer) -> bool) -> bool {
        self.drawn_effects().iter().any(|id| {
            self.library
                .get(id)
                .is_some_and(|e| e.layers.iter().any(which))
        })
    }

    /// Whether anything needs to know the person from what is behind them.
    fn needs_mask(&self) -> bool {
        self.draws(|l| {
            matches!(
                l,
                Layer::BackgroundBlur { .. }
                    | Layer::BackgroundColor { .. }
                    | Layer::BackgroundImage { .. }
                    | Layer::BackgroundTone { .. }
                    | Layer::FaceLight { .. }
                    | Layer::Warp { .. }
                    | Layer::Particles { behind: true, .. }
            )
        })
    }

    fn meters_a_face(&self) -> bool {
        let auto = |c| self.scene.picture.get(c).auto;
        (auto(Control::Exposure) || auto(Control::Shadows))
            && self
                .main
                .renderer
                .as_ref()
                .is_some_and(Renderer::wants_face)
    }

    /// Whether anything follows a face or the mask. A colour look alone does not, and
    /// neither does art on the screen.
    fn needs_faces(&self) -> bool {
        self.needs_mask()
            || self.draws(|l| {
                matches!(
                    l,
                    Layer::Sprite { .. }
                        | Layer::Paint { .. }
                        | Layer::Warp { .. }
                        | Layer::Particles { .. }
                )
            })
    }

    fn tick(&mut self) {
        self.sleep_or_wake();
        self.stills.ask(&self.scene);
        self.retry();
        let frame = self.read_camera();
        let fresh = frame.is_some();
        self.still_while_lost();
        if let Some(frame) = frame {
            self.status.lost = None;
            self.frames.next();
            self.newest = Some(Arc::new(frame));
        }
        let seconds = self.clock.elapsed().as_secs_f64();
        // In a dim or backlit room the face is found even with nothing worn, to expose for it.
        let meter = self.meters_a_face();
        let needed = self.needs_faces() || meter;
        if !needed {
            self.tracking.forget();
        }
        let job = (fresh && needed).then(|| Job {
            frame: self.newest.clone().expect("a fresh picture"),
            turns: self.scene.framing.turn,
            mask: self.needs_mask(),
            seconds,
        });
        let every = if !self.needs_faces() {
            TRACK_TO_METER
        } else if self.want_on_air || self.recording.is_some() {
            TRACK_EVERY
        } else {
            TRACK_EVERY_AT_REST
        };
        if let Some(found) = self.tracking.step(job, every)
            && let Some(e) = &found.error
        {
            self.status.problem = Some(format!("Face tracking stopped ({e})."));
        }
        if let Some(since) = self.fading {
            let left = 1.0 - since.elapsed().as_secs_f32() / FADE;
            self.main.fade(left);
            self.preview.fade(left);
            if left <= 0.0 {
                self.fading = None;
            }
        }
        // Only a new picture is drawn and sent; a change is drawn again on the last one when no
        // new one is coming.
        let again = self.dirty && self.drawn_at.elapsed() >= Duration::from_millis(100);
        let mut drew = false;
        if (fresh || again)
            && !self.asleep
            && let Some(frame) = self.newest.clone()
        {
            let (faces, mask) = self.tracking.at(seconds);
            let current = Current {
                frame,
                faces,
                mask,
                seconds,
            };
            self.status.source = [current.frame.width as f32, current.frame.height as f32];
            let mut results = Results::default();
            // A picture that also draws a still of the effect list says nothing about the worn ones.
            let sample = fresh
                && self.stills.next().is_none()
                && self
                    .meters
                    .sampled
                    .is_none_or(|t| t.elapsed() >= SAMPLE_EVERY);
            let began = Instant::now();
            match self.draw(&current, &mut results, fresh) {
                Ok(()) => drew = true,
                Err(e) => self.status.problem = Some(e),
            }
            if sample && let Some(renderer) = &self.main.renderer {
                // Once a second the card is waited for: only then is the time a whole one.
                renderer.wait();
                self.timed_picture(began.elapsed().as_secs_f32() * 1000.0);
            }
            if fresh && let Err(e) = self.probe_slow(&current) {
                self.status.problem = Some(e);
            }
            self.current = Some(current);
            if results.screen.is_some() {
                self.shown = (results.screen, results.plain, results.thumbs);
            }
            if let Some(source) = results.source {
                self.results.lock().unwrap().source = Some(source);
            }
            self.dirty = false;
            self.drawn_at = Instant::now();
            if fresh {
                self.status.frame += 1;
            }
        }
        if self.current.is_none() {
            self.status.source = [1280.0, 720.0];
            if self.newest.is_none() {
                self.shown = Default::default();
            }
        }
        let was = (
            self.status.take.clone(),
            self.status.starting,
            self.status.on_air,
        );
        self.status.on_air = self.output.running();
        self.count_pictures();
        self.status.installed = self.output.is_installed();
        self.status.needs_filter = self.output.needs_filter();
        self.status.old_camera = self.output.old_camera();
        self.status.obs = self.output.is_obs();
        self.status.available = self.output.is_available();
        self.ask_readers();
        self.listen();
        self.status.hidden = self.hidden();
        let changed = was
            != (
                self.status.take.clone(),
                self.status.starting,
                self.status.on_air,
            );
        let mut slot = self.results.lock().unwrap();
        *slot = Results {
            screen: self.shown.0,
            plain: self.shown.1,
            thumbs: self.shown.2.clone(),
            status: Some(self.status.clone()),
            // A source picture not collected yet is kept.
            source: slot.source.take(),
        };
        drop(slot);
        // Nothing new, nothing repainted.
        if (drew || changed || !fresh) && self.minimised.is_none() {
            self.ctx.request_repaint();
        }
    }

    /// The effects on, in what is shown or what goes out.
    fn worn(&self) -> Vec<String> {
        let on = self.scene.stack.0.iter().filter(|p| p.on);
        on.map(|p| p.effect.clone()).collect()
    }

    fn timed_picture(&mut self, ms: f32) {
        self.meters.sampled = Some(Instant::now());
        self.status.picture_ms = ms;
        let worn = self.worn();
        let allowed = self.period().as_secs_f32() * 1000.0;
        self.watch.sample(ms, allowed, &worn);
        if let Some(slow) = &self.status.slow
            && slow.effect.as_ref().is_some_and(|id| !worn.contains(id))
        {
            self.status.slow = None;
        }
    }

    /// One picture of the variant the slow effect watch asks for, timed on a canvas of its
    /// own. Costs nothing unless pictures have been slow for a while.
    fn probe_slow(&mut self, current: &Current) -> Result<(), String> {
        let Some(without) = self.watch.next() else {
            self.probe.free(&self.gpu);
            return Ok(());
        };
        let mut stack = self.scene.stack.clone();
        stack.0.retain(|p| Some(&p.effect) != without.as_ref());
        let framing = self.scene.framing;
        let frame = &*current.frame;
        let source = [frame.width as f32, frame.height as f32];
        let size = self.main_size();
        if size[0] == 0 {
            return Ok(());
        }
        let view = core_framing(&framing, source, framing.crop(source), size, framing.mirror);
        let picture = core_picture(&self.scene.picture, self.scene.enhance);
        let stack = core_stack(&stack);
        let render = RenderScene {
            faces: &current.faces,
            mask: current.mask.as_ref(),
            stack: &stack,
            framing: &view,
            picture: &picture,
            time: current.seconds,
        };
        // The card is clear of other work first, so only this picture is timed.
        if let Some(renderer) = &self.probe.renderer {
            renderer.wait();
        }
        let began = Instant::now();
        let renderer = self
            .probe
            .render(&self.gpu, &self.frames, &self.library, frame, &render)?;
        renderer.wait();
        let ms = began.elapsed().as_secs_f32() * 1000.0;
        let now = crate::shell::now();
        if let Some(slow) = self.watch.timed(ms, [now[0], now[1], now[2]]) {
            self.status.slow = Some(slow);
        }
        Ok(())
    }

    fn count_pictures(&mut self) {
        self.status.sent = self
            .output_format
            .filter(|_| self.output.running())
            .map(|f| Mode {
                width: f.width,
                height: f.height,
                fps: f.fps,
            });
        let [arrived, dropped] = self.meters.counts;
        self.status.dropped = dropped;
        let passed = self.meters.since.elapsed().as_secs_f32();
        if passed >= 1.0 {
            // A webcam opened again counts from nothing.
            self.status.webcam_fps = arrived.saturating_sub(self.meters.arrived) as f32 / passed;
            self.meters.arrived = arrived;
            self.meters.since = Instant::now();
        }
    }

    /// Draws the picture: once when what is shown is what goes out, mirrored by the window.
    fn draw(
        &mut self,
        current: &Current,
        results: &mut Results,
        fresh: bool,
    ) -> Result<(), String> {
        let framing = self.scene.framing;
        let frame = &*current.frame;
        let source = [frame.width as f32, frame.height as f32];
        let crop = framing.crop(source);
        let screen_stack = self.scene.screen_stack();
        let out_stack = self.scene.output_stack();
        let taking = self.recording.as_ref().is_some_and(|r| !r.plain);
        let delivering = self.want_on_air || taking || self.photo.is_some();
        let seen = self.minimised.is_none();
        let size = if taking || self.photo.is_some() {
            limit(framing.size, 3840.0)
        } else if self.want_on_air {
            let f = Format::fitted(framing.size[0], framing.size[1], framing.fps);
            [f.width, f.height]
        } else {
            limit(framing.size, SCREEN_MAX)
        };
        let mirrored = framing.mirror && (!delivering || framing.mirror_output);
        let stack = if delivering {
            &out_stack
        } else {
            &screen_stack
        };
        if delivering || seen {
            self.render_picture(false, stack, mirrored, size, crop, current)?;
        }
        // What goes out is not mirrored, so words shown by flipping it would read backwards:
        // the window then gets a picture of its own.
        let words_flipped = mirrored != framing.mirror && self.has_screen_layers(&out_stack);
        let other = delivering && (screen_stack != out_stack || words_flipped);
        let hold = self.scene.hold_plain && seen;
        if seen {
            let renderer = if other {
                let view = limit(framing.size, SCREEN_MAX);
                self.render_picture(true, &screen_stack, framing.mirror, view, crop, current)?;
                &mut self.preview
            } else {
                &mut self.main
            };
            if let Some(mut shown) = renderer.shown(&self.gpu) {
                // What goes out is not mirrored; the person sees it as in a mirror.
                if !other && mirrored != framing.mirror {
                    shown.uv = egui::Rect {
                        min: pos2(1.0, 0.0),
                        max: pos2(0.0, 1.0),
                    };
                }
                results.screen = Some(shown);
            }
        }
        if !other {
            self.preview.free(&self.gpu);
        }

        if (self.scene.compare && seen) || hold {
            let view = limit(framing.size, SCREEN_MAX);
            let plain_view = core_framing(&framing, source, crop, view, framing.mirror);
            let none = pack2::Stack::default();
            let untouched = PictureSettings::default();
            let plain = RenderScene {
                faces: &current.faces,
                mask: None,
                stack: &none,
                framing: &plain_view,
                picture: &untouched,
                time: current.seconds,
            };
            self.plain
                .render(&self.gpu, &self.frames, &self.library, frame, &plain)?;
            results.plain = self.plain.shown(&self.gpu);
            // Held: the window shows the plain webcam. What is sent is not touched.
            if hold {
                results.screen = results.plain;
            }
        } else {
            self.plain.free(&self.gpu);
        }
        if self.scene.source && seen {
            let turned = turn(frame, framing.turn);
            let k = (1280.0 / turned.width.max(turned.height) as f32).min(1.0);
            let small = [turned.width, turned.height].map(|v| (v as f32 * k) as u32);
            let all = [0.0, 0.0, turned.width as f32, turned.height as f32];
            let mut whole = resample(&turned.pixels, turned.width, 3, all, small);
            if framing.mirror {
                mirror(&mut whole, small[0], 3);
            }
            results.source = Some(ColorImage::from_rgb(small.map(|v| v as usize), &whole));
        }
        if seen {
            self.thumbs(current, crop, results)?;
        }
        // A picture drawn again is not sent again.
        if fresh {
            self.deliver(crop, current)?;
        }
        Ok(())
    }

    fn has_screen_layers(&self, stack: &Stack) -> bool {
        stack.0.iter().filter(|p| p.on).any(|p| {
            self.library
                .get(&p.effect)
                .is_some_and(|e| e.layers.iter().any(Layer::on_screen))
        })
    }

    /// One render on the main canvas, or on the preview's when `preview`.
    fn render_picture(
        &mut self,
        preview: bool,
        stack: &Stack,
        mirror: bool,
        size: [u32; 2],
        crop: [f32; 4],
        current: &Current,
    ) -> Result<(), String> {
        let framing = self.scene.framing;
        let frame = &*current.frame;
        let source = [frame.width as f32, frame.height as f32];
        let view = core_framing(&framing, source, crop, size, mirror);
        let stack = core_stack(stack);
        let picture = core_picture(&self.scene.picture, self.scene.enhance);
        let render = RenderScene {
            faces: &current.faces,
            mask: current.mask.as_ref(),
            stack: &stack,
            framing: &view,
            picture: &picture,
            time: current.seconds,
        };
        let canvas = if preview {
            &mut self.preview
        } else {
            &mut self.main
        };
        let renderer = canvas.render(&self.gpu, &self.frames, &self.library, frame, &render)?;
        self.status.auto = renderer.picture_values().to_array();
        Ok(())
    }

    /// Thumbnails: a still of each effect to try on what is worn, and each worn one by
    /// itself, a few times a second.
    fn thumbs(
        &mut self,
        current: &Current,
        crop: [f32; 4],
        results: &mut Results,
    ) -> Result<(), String> {
        let framing = self.scene.framing;
        let frame = &*current.frame;
        let source = [frame.width as f32, frame.height as f32];
        let square = face_square(current.faces.first(), framing.turn, source, crop);
        let view = core_framing(&framing, source, square, [THUMB, THUMB], framing.mirror);
        let picture = core_picture(&self.scene.picture, self.scene.enhance);
        let seconds = self.clock.elapsed().as_secs_f64();
        let (faces_needed, mask_needed) = (self.needs_faces(), self.needs_mask());
        for (canvas, tried) in [(&mut self.tries, true), (&mut self.worn, false)] {
            let wanted: Vec<&Thumb> = self
                .scene
                .thumbs
                .iter()
                .filter(|t| matches!(t, Thumb::Try(_)) == tried)
                .collect();
            if wanted.is_empty() {
                canvas.free(&self.gpu);
                continue;
            }
            if tried {
                let next = self.stills.next().cloned();
                let found = (!faces_needed || !current.faces.is_empty())
                    && (!mask_needed || current.mask.is_some());
                let late = self
                    .stills
                    .since
                    .is_some_and(|t| t.elapsed() >= STILLS_WAIT);
                if let Some(next) = next
                    && (found || late)
                {
                    if self.stills.all.is_empty() {
                        let effects = catalog(&self.library);
                        self.stills.all = effects.into_iter().map(|e| e.id).collect();
                    }
                    let render = RenderScene {
                        faces: &current.faces,
                        mask: current.mask.as_ref(),
                        stack: &core_stack(&self.scene.stack),
                        framing: &view,
                        picture: &picture,
                        time: seconds,
                    };
                    let renderer =
                        canvas.render(&self.gpu, &self.frames, &self.library, frame, &render)?;
                    let at = self.stills.all.iter().position(|id| *id == next);
                    if let Some(at) = at {
                        renderer.draw_thumbnail_next(at);
                        let all: Vec<&str> = self.stills.all.iter().map(String::as_str).collect();
                        let cells = canvas.thumbs(&self.gpu, &self.library, &all, 1);
                        if let Some(cell) = cells.get(at) {
                            self.stills.shown.insert(next.clone(), *cell);
                        }
                        // What was drawn for this one still is not needed again; what is
                        // worn is in every one. Kept, the list grew with every effect.
                        let worn: Vec<&str> = (self.scene.stack.0.iter())
                            .filter_map(|p| self.library.get(&p.effect))
                            .flat_map(|e| e.layers.iter().filter_map(Layer::art))
                            .collect();
                        if let Some(renderer) = &mut canvas.renderer {
                            renderer.keep_art(&worn);
                        }
                    }
                    self.stills.drawn.insert(next);
                }
                results
                    .thumbs
                    .extend(self.stills.wanted.iter().filter_map(|id| {
                        let shown = self.stills.shown.get(id)?;
                        Some((Thumb::Try(id.clone()), *shown))
                    }));
                continue;
            }
            let same = self.worn_for.0.iter().eq(wanted.iter().copied());
            if same && self.worn_for.1 < 10 && !self.worn_shown.is_empty() {
                self.worn_for.1 += 1;
                results.thumbs.extend(self.worn_shown.iter().cloned());
                continue;
            }
            let budget = if same { 1 } else { usize::MAX };
            self.worn_for = (wanted.iter().copied().cloned().collect(), 0);
            let ids: Vec<&str> = wanted
                .iter()
                .map(|t| match t {
                    Thumb::Try(id) | Thumb::Worn(id) => id.as_str(),
                })
                .collect();
            let render = RenderScene {
                faces: &current.faces,
                mask: current.mask.as_ref(),
                stack: &pack2::Stack::default(),
                framing: &view,
                picture: &picture,
                time: seconds,
            };
            canvas.render(&self.gpu, &self.frames, &self.library, frame, &render)?;
            let shown = canvas.thumbs(&self.gpu, &self.library, &ids, budget);
            self.worn_shown = wanted.into_iter().cloned().zip(shown).collect();
            results.thumbs.extend(self.worn_shown.iter().cloned());
        }
        Ok(())
    }

    /// Gives what was drawn to the camera, the take and the photo. The camera and the take
    /// are read back one picture late, so that nothing waits for the graphics card.
    fn deliver(&mut self, crop: [f32; 4], current: &Current) -> Result<(), String> {
        if !self.want_on_air && self.recording.is_none() && self.photo.is_none() {
            self.ahead = None;
            return Ok(());
        }
        let framing = self.scene.framing;
        let fps = framing.fps.max(1);
        // Due a little early, so that a camera at the output's own rate loses no picture.
        let due = |last: Option<Instant>| {
            last.is_none_or(|t| t.elapsed() >= Duration::from_secs(1).mul_f32(0.75) / fps)
        };
        let mut send = self.want_on_air && due(self.sent_at);
        let take = self
            .recording
            .as_ref()
            .filter(|r| !r.paused && r.go.is_none() && due(self.recorded_at))
            .map(|r| (r.size, r.plain));
        if send && self.hidden() {
            self.send_still();
            send = false;
        }
        let shared = take.filter(|t| !t.1 && !self.hidden());
        if send || shared.is_some() {
            let drawn = (Instant::now(), self.main_size());
            let before = self.ahead.replace(drawn);
            // Taken out while its bytes are used where the card left them.
            let mut renderer = self.main.renderer.take().ok_or("nothing was drawn")?;
            let got = renderer.read_rgba_next_with(|rgba, width, height| {
                let Some((at, was)) = before else { return };
                // A picture of another size would restart the camera for one frame.
                if [width, height] != was || was != drawn.1 {
                    return;
                }
                // Asked again: Hide me may have been pressed since it was drawn.
                if send && self.hidden() {
                    self.send_still();
                } else if send {
                    self.sent_at = Some(Instant::now());
                    if let Err(e) = self.send_out(rgba, width, height) {
                        self.stop_output();
                        self.want_on_air = false;
                        self.status.problem = Some(format!("Camera stopped: {e}"));
                    }
                }
                if let Some((to, _)) = shared {
                    self.record_frame(rgba, [width, height], to, at);
                }
            });
            self.main.renderer = Some(renderer);
            got.map_err(|e| format!("The picture could not be read back ({e})."))?;
        }
        if self.photo.is_some()
            && let Some(mut renderer) = self.main.renderer.take()
        {
            let got = renderer.read_rgba_with(|rgba, width, height| {
                self.ahead = None;
                self.save_photo(rgba, width, height);
            });
            self.main.renderer = Some(renderer);
            got.map_err(|e| format!("The picture could not be read back ({e})."))?;
        }
        // What others would see: hidden means hidden in the take too.
        if let Some((size, plain)) = take {
            if self.hidden() {
                let still = self.still_at(size[0], size[1]);
                self.record_frame(&still, size, size, Instant::now());
            } else if plain {
                // Without effects: a render of its own, with no pieces on.
                let none = pack2::Stack::default();
                let frame = &*current.frame;
                let source = [frame.width as f32, frame.height as f32];
                let mirror = framing.mirror && framing.mirror_output;
                let view = core_framing(&framing, source, crop, size, mirror);
                let picture = core_picture(&self.scene.picture, self.scene.enhance);
                let render = RenderScene {
                    faces: &[],
                    mask: None,
                    stack: &none,
                    framing: &view,
                    picture: &picture,
                    time: current.seconds,
                };
                self.bare
                    .render(&self.gpu, &self.frames, &self.library, frame, &render)?;
                let mut renderer = self.bare.renderer.take().ok_or("nothing was drawn")?;
                let got = renderer.read_rgba_next_with(|rgba, w, h| {
                    self.record_frame(rgba, [w, h], size, Instant::now());
                });
                self.bare.renderer = Some(renderer);
                got.map_err(|e| format!("The picture could not be read back ({e})."))?;
            }
        } else if self.recording.is_none() {
            self.bare.free(&self.gpu);
        }
        Ok(())
    }

    fn main_size(&self) -> [u32; 2] {
        let renderer = self.main.renderer.as_ref();
        renderer
            .and_then(|r| r.output())
            .map_or([0, 0], |(t, _)| [t.width(), t.height()])
    }

    /// A take keeps the size it began with.
    fn record_frame(&mut self, rgba: &[u8], from: [u32; 2], to: [u32; 2], at: Instant) {
        let Some(r) = &self.recording else { return };
        self.recorded_at = Some(Instant::now());
        self.status.encoder = r.recorder.encoder();
        if from == to {
            r.recorder.push_rgba(rgba, at);
        } else {
            let all = [0.0, 0.0, from[0] as f32, from[1] as f32];
            r.recorder
                .push_rgba(&resample(rgba, from[0], 4, all, to), at);
        }
    }

    fn save_photo(&mut self, rgba: &[u8], width: u32, height: u32) {
        let Some(path) = self.photo.take() else {
            return;
        };
        let saved = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                image::save_buffer(&path, rgba, width, height, image::ColorType::Rgba8)
                    .map_err(|e| e.to_string())
            });
        match saved {
            Ok(()) => {
                let name = path.file_name().map(std::ffi::OsStr::to_string_lossy);
                self.status.note = Some(format!("Photo saved: {}", name.unwrap_or_default()));
                self.status.photo = Some(path);
            }
            Err(e) => {
                self.status.problem = Some(format!(
                    "The photo was not saved: {e}. Check the Pictures folder."
                ));
            }
        }
    }

    fn send_still(&mut self) {
        self.sent_at = Some(Instant::now());
        let f = self.scene.framing;
        let format = Format::fitted(f.size[0], f.size[1], f.fps);
        let still = self.still_at(format.width, format.height);
        if let Err(e) = self.send_out(&still, format.width, format.height) {
            self.stop_output();
            self.want_on_air = false;
            self.status.problem = Some(format!("Camera stopped: {e}"));
        }
    }

    /// Starts or restarts the camera when its size changed, keeps the extra cameras as
    /// asked, and sends one frame.
    fn send_out(&mut self, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
        let fps = self.scene.framing.fps;
        let format = Format::fitted(width, height, fps);
        if !self.output.running() || self.output_format != Some(format) {
            self.stop_output();
            self.output.start(format)?;
            self.output_format = Some(format);
        }
        // Without the shared camera the Windows one is the only one, so it is left alone.
        if self.windows_camera != Some(self.scene.windows_camera) && !self.output.needs_filter() {
            // Remembered even when refused, so it is not asked again every frame.
            self.windows_camera = Some(self.scene.windows_camera);
            if let Err(e) = self.output.set_windows_camera(self.scene.windows_camera) {
                self.status.problem = Some(e);
            }
        }
        if self.fit != Some(self.scene.fit) {
            self.fit = Some(self.scene.fit);
            self.output.set_fit(self.scene.fit);
        }
        // Before every picture: a camera just restarted has not been told yet.
        self.output.set_blocked(&self.blocked);
        if [format.width, format.height] == [width, height] {
            return self.output.push_rgba(rgba);
        }
        // Larger than the camera takes: made smaller for it, not for photos.
        let all = [0.0, 0.0, width as f32, height as f32];
        let small = resample(rgba, width, 4, all, [format.width, format.height]);
        self.output.push_rgba(&small)
    }

    /// Readers of the shared camera see the calm still once nothing feeds it.
    fn stop_output(&mut self) {
        self.output.stop();
        self.output_format = None;
        self.windows_camera = None;
        self.fit = None;
    }

    fn close(&mut self) {
        if let Some(f) = self.output_format {
            // Others see the calm still for a moment before the camera goes.
            let still = self.still_at(f.width, f.height);
            let end = Instant::now() + CLOSING_STILL;
            while Instant::now() < end && self.output.push_rgba(&still).is_ok() {
                thread::sleep(self.period());
            }
            self.stop_output();
        }
        self.stop_recording();
        self.finish_saving();
        self.capture = None;
    }
}

fn demo_controls() -> Vec<DeviceControl> {
    let control = |id, name, min, max, value| DeviceControl {
        default: Some(value),
        id,
        name,
        min,
        max,
        step: 1,
        value,
        auto: true,
        can_auto: true,
    };
    vec![
        control(6, "Focus", 0, 100, 35),
        control(109, "Gain", 0, 64, 8),
        control(4, "Shutter", -11, 0, -6),
    ]
}

/// Takes the part `rect` of a picture and makes it `size` large, blending neighbours.
fn resample(src: &[u8], width: u32, channels: usize, rect: [f32; 4], size: [u32; 2]) -> Vec<u8> {
    let sw = width as usize;
    let sh = src.len() / channels / sw;
    let [dw, dh] = size.map(|v| v as usize);
    let mut out = vec![0; dw * dh * channels];
    // For each destination column: the two source columns and the weight of the second.
    let axis = |i: usize, from: f32, len: f32, to: usize, limit: usize| {
        let at = (from + (i as f32 + 0.5) * len / to as f32 - 0.5).clamp(0.0, (limit - 1) as f32);
        let a = at as usize;
        (a, (a + 1).min(limit - 1), ((at - a as f32) * 256.0) as u32)
    };
    let columns: Vec<_> = (0..dw).map(|x| axis(x, rect[0], rect[2], dw, sw)).collect();
    for (y, row) in out.chunks_exact_mut(dw * channels).enumerate() {
        let (y0, y1, fy) = axis(y, rect[1], rect[3], dh, sh);
        let (top, bottom) = (&src[y0 * sw * channels..], &src[y1 * sw * channels..]);
        for (&(x0, x1, fx), px) in columns.iter().zip(row.chunks_exact_mut(channels)) {
            for (c, p) in px.iter_mut().enumerate() {
                let mix = |line: &[u8]| {
                    u32::from(line[x0 * channels + c]) * (256 - fx)
                        + u32::from(line[x1 * channels + c]) * fx
                };
                *p = ((mix(top) * (256 - fy) + mix(bottom) * fy) >> 16) as u8;
            }
        }
    }
    out
}

fn mirror(pixels: &mut [u8], width: u32, channels: usize) {
    for row in pixels.chunks_exact_mut(width as usize * channels) {
        let n = width as usize;
        for x in 0..n / 2 {
            for c in 0..channels {
                row.swap(x * channels + c, (n - 1 - x) * channels + c);
            }
        }
    }
}

/// Quarter turns clockwise.
fn turn(frame: &RgbFrame, quarters: u8) -> std::borrow::Cow<'_, RgbFrame> {
    if quarters.is_multiple_of(4) {
        return std::borrow::Cow::Borrowed(frame);
    }
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (nw, nh) = if quarters % 2 == 1 { (h, w) } else { (w, h) };
    let mut pixels = vec![0; frame.pixels.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match quarters % 4 {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            let (to, from) = ((y * nw + x) * 3, (sy * w + sx) * 3);
            pixels[to..to + 3].copy_from_slice(&frame.pixels[from..from + 3]);
        }
    }
    std::borrow::Cow::Owned(RgbFrame {
        width: nw as u32,
        height: nh as u32,
        pixels,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A device of the tests' own; the window shares its own with the engine.
    use super::super::Lost;

    /// One device for all the tests. Making one while another test's engine thread ends can
    /// deadlock inside the NVIDIA Vulkan driver (it loads a library while the ending thread
    /// holds the loader and waits for the driver).
    fn gpu() -> Gpu {
        static SHARED: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
        SHARED
            .get_or_init(|| {
                let instance =
                    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
                let adapter =
                    pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&Default::default())).unwrap();
                Gpu {
                    device,
                    queue,
                    window: None,
                }
            })
            .clone()
    }

    pub(crate) fn pack() -> EffectPack {
        EffectPack::parse(include_str!("../../assets/starter-pack.json")).unwrap()
    }

    pub(crate) fn options(output: Box<dyn Output>) -> Options {
        Options {
            demo: true,
            still: true,
            dark: false,
            feed: None,
            gpu: gpu(),
            output,
            camera: None,
            input: None,
            mode: None,
            studio: Arc::new(record::StandIn::Usual),
            own: None,
        }
    }
    #[test]
    fn resample_turn_and_mirror() {
        let frame = RgbFrame {
            width: 2,
            height: 1,
            pixels: vec![10, 10, 10, 200, 200, 200],
        };
        let same = resample(&frame.pixels, 2, 3, [0.0, 0.0, 2.0, 1.0], [2, 1]);
        assert_eq!(same, frame.pixels);
        let turned = turn(&frame, 1);
        assert_eq!((turned.width, turned.height), (1, 2));
        assert_eq!(turned.pixels, frame.pixels);
        assert_eq!(turn(&frame, 3).pixels, [200, 200, 200, 10, 10, 10]);
        let mut flipped = frame.pixels.clone();
        mirror(&mut flipped, 2, 3);
        assert_eq!(flipped, [200, 200, 200, 10, 10, 10]);
    }

    /// Writes down what the worker asks of the cameras.
    struct Recording(Arc<Mutex<Vec<String>>>, bool);

    impl Recording {
        fn note(&self, what: String) {
            self.0.lock().unwrap().push(what);
        }
    }

    impl Output for Recording {
        fn start(&mut self, f: Format) -> Result<(), String> {
            self.1 = true;
            self.note(format!("start {}x{}", f.width, f.height));
            Ok(())
        }
        fn set_windows_camera(&mut self, on: bool) -> Result<(), String> {
            self.note(format!("windows camera {on}"));
            Ok(())
        }
        fn push_rgba(&mut self, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
        fn stop(&mut self) {
            if std::mem::take(&mut self.1) {
                self.note("stop".into());
            }
        }
        fn running(&self) -> bool {
            self.1
        }
    }

    #[test]
    fn the_windows_camera_follows_its_switch() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let output = Box::new(Recording(asked.clone(), false));
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.scene.windows_camera = true;
        worker.handle(Command::Start);
        worker.handle(Command::OnAir(true));
        worker.tick();
        worker.sent_at = None;
        worker.tick();
        worker.handle(Command::OnAir(false));
        assert_eq!(
            *asked.lock().unwrap(),
            ["start 1280x720", "windows camera true", "stop"]
        );
        asked.lock().unwrap().clear();
        worker.handle(Command::OnAir(true));
        worker.sent_at = None;
        worker.tick();
        worker.sent_at = None;
        worker.tick();
        worker.close();
        assert_eq!(
            *asked.lock().unwrap(),
            ["start 1280x720", "windows camera true", "stop"]
        );
    }

    /// Remembers the first pixel of every picture sent out.
    struct Pixels(Arc<Mutex<Vec<[u8; 4]>>>, bool);

    impl Output for Pixels {
        fn start(&mut self, _: Format) -> Result<(), String> {
            self.1 = true;
            Ok(())
        }
        fn push_rgba(&mut self, p: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().push([p[0], p[1], p[2], p[3]]);
            Ok(())
        }
        fn stop(&mut self) {
            self.1 = false;
        }
        fn running(&self) -> bool {
            self.1
        }
    }

    #[test]
    fn a_lost_webcam_is_said_sends_the_still_and_is_tried_again() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = Box::new(Pixels(sent.clone(), false));
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        worker.handle(Command::OnAir(true));
        worker.tick();
        worker.sent_at = None;
        worker.tick();
        worker.handle(Command::DemoLost(Some(Lost::Busy)));
        sent.lock().unwrap().clear();
        worker.tick();
        assert_eq!(worker.status.lost, Some(Lost::Busy));
        let still = *crate::still::rgba(1280, 720).first_chunk::<4>().unwrap();
        assert_eq!(
            sent.lock().unwrap().last(),
            Some(&still),
            "others get the still"
        );
        // It comes back: the next try, 3 s on, finds it.
        worker.demo_lost = None;
        worker.tried_at = Instant::now().checked_sub(RETRY);
        worker.tick();
        worker.tick();
        assert_eq!(worker.status.lost, None);
    }

    /// As a PC before installing: the first try is refused at Windows' question.
    struct Installing(Arc<Mutex<u32>>, bool);

    impl Output for Installing {
        fn needs_filter(&self) -> bool {
            *self.0.lock().unwrap() < 2
        }
        fn install(&mut self) -> Result<(), String> {
            let mut tries = self.0.lock().unwrap();
            *tries += 1;
            if *tries < 2 {
                Err("Windows did not finish the installation".into())
            } else {
                Ok(())
            }
        }
        fn start(&mut self, _: Format) -> Result<(), String> {
            self.1 = true;
            Ok(())
        }
        fn push_rgba(&mut self, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
        fn stop(&mut self) {
            self.1 = false;
        }
        fn running(&self) -> bool {
            self.1
        }
    }

    #[test]
    fn it_starts_after_the_install_and_not_after_a_no() {
        let output = Box::new(Installing(Arc::default(), false));
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        for expected in [false, true] {
            worker.handle(Command::Install);
            worker.tick();
            worker.sent_at = None;
            worker.tick();
            assert_eq!(worker.status.on_air, expected);
        }
    }

    #[test]
    fn hiding_sends_the_still_at_once_and_keeps_sending_it() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = Box::new(Pixels(sent.clone(), false));
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        worker.handle(Command::OnAir(true));
        worker.tick();
        worker.sent_at = None;
        worker.tick();
        let live = sent.lock().unwrap()[0];
        let still = *crate::still::rgba(1280, 720).first_chunk::<4>().unwrap();
        assert_ne!(live, still);
        press(&worker.hide, &Command::ToggleHide);
        worker.handle(Command::ToggleHide);
        // Before any further frame is drawn.
        assert_eq!(*sent.lock().unwrap().last().unwrap(), still);
        worker.sent_at = None;
        worker.tick();
        assert_eq!(*sent.lock().unwrap().last().unwrap(), still);
        press(&worker.hide, &Command::Hide(false));
        worker.handle(Command::Hide(false));
        worker.sent_at = None;
        worker.tick();
        worker.sent_at = None;
        worker.tick();
        assert_ne!(*sent.lock().unwrap().last().unwrap(), still);
        sent.lock().unwrap().clear();
        let start = Instant::now();
        worker.close();
        assert!(start.elapsed() >= CLOSING_STILL);
        let after = sent.lock().unwrap().clone();
        assert!(after.len() > 5 && after.iter().all(|p| *p == still));
        assert!(!worker.output.running());
    }

    /// Keeps every picture sent, whole.
    struct Whole(Arc<Mutex<Vec<Vec<u8>>>>, bool);

    impl Output for Whole {
        fn start(&mut self, _: Format) -> Result<(), String> {
            self.1 = true;
            Ok(())
        }
        fn set_windows_camera(&mut self, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn push_rgba(&mut self, rgba: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().push(rgba.to_vec());
            Ok(())
        }
        fn stop(&mut self) {
            self.1 = false;
        }
        fn running(&self) -> bool {
            self.1
        }
    }

    /// A worker on air wearing `scene`, a few pictures on, and what it sent last.
    fn on_air(scene: Scene) -> (Worker, Vec<u8>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = Box::new(Whole(sent.clone(), false));
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        worker.handle(Command::OnAir(true));
        worker.handle(Command::Scene(Box::new(scene)));
        for _ in 0..3 {
            worker.sent_at = None;
            worker.tick();
        }
        let last = sent.lock().unwrap().last().cloned().expect("sent");
        (worker, last)
    }

    fn read(canvas: &mut Canvas) -> Vec<u8> {
        let renderer = canvas.renderer.as_mut().expect("drawn");
        renderer.read_rgba().unwrap().0.to_vec()
    }

    #[test]
    fn holding_compare_shows_the_plain_webcam_and_never_changes_what_is_sent() {
        let mut scene = Scene::default();
        scene.stack.add(Piece::new("green-room"));
        // Every control by hand: what Auto chooses eases in by the clock.
        for control in Control::ALL {
            scene.picture.set_manual(control, control.range().2);
        }
        scene.picture.set_manual(Control::Exposure, 0.8);
        let (_, without) = on_air(scene.clone());
        scene.hold_plain = true;
        let (mut worker, holding) = on_air(scene);
        assert_eq!(holding, without);
        // What the window is given instead is neither what goes out nor the same effect.
        assert_ne!(read(&mut worker.plain), read(&mut worker.main));
        worker.scene.hold_plain = false;
        worker.tick();
        assert!(
            worker.plain.renderer.is_none(),
            "let go, nothing more is drawn"
        );
    }

    #[test]
    fn the_status_says_what_is_sent_and_names_no_one() {
        let (mut worker, _) = on_air(Scene::default());
        worker.status.camera = Some("Sam's phone".into());
        worker.meters.since -= Duration::from_secs(2);
        worker.tick();
        let status = &worker.status;
        assert_eq!(status.sent.map(|m| (m.width, m.height)), Some((1280, 720)));
        assert!(status.picture_ms > 0.0);
        let report = status.report();
        assert!(report.contains("1280x720 at 30"), "{report}");
        assert!(!report.contains("Sam"), "{report}");
    }

    #[test]
    fn slow_pictures_time_what_is_worn_and_take_nothing_off() {
        let mut scene = Scene::default();
        scene.stack.add(Piece::new("green-room"));
        let (mut worker, _) = on_air(scene.clone());
        for _ in 0..5 {
            worker.timed_picture(500.0);
        }
        for _ in 0..12 {
            worker.sent_at = None;
            worker.tick();
        }
        let slow = worker.status.slow.clone().expect("a notice");
        assert!(slow.effect.as_deref().is_none_or(|id| id == "green-room"));
        assert_eq!(worker.scene.stack, scene.stack);
        assert!(worker.probe.renderer.is_none(), "done, and let go");
        worker.handle(Command::SlowSeen);
        assert_eq!(worker.status.slow, None);
    }

    #[test]
    fn a_name_tag_is_not_read_backwards_in_the_window() {
        let mut scene = Scene::default();
        scene.stack.add(Piece::new("tag"));
        let (mut worker, _) = on_air(scene);
        assert!(worker.preview.renderer.is_none());
        worker
            .library
            .load_pack(
                r#"{"format_version":2,"id":"t","name":"t","author":"t","effects":[
                    {"id":"tag","name":"t","description":"t",
                     "layers":[{"type":"text","text":"Sample"}]}]}"#,
                None,
            )
            .unwrap();
        worker.tick();
        // Sent the right way round, and the window has a mirrored picture of its own.
        assert_ne!(read(&mut worker.preview), read(&mut worker.main));
    }

    #[test]
    fn a_saved_photo_is_named_in_the_words_and_can_be_shown() {
        let folder = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("photo-test");
        let output = Box::<crate::output::NoOutput>::default();
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        let path = folder.join("Open Camera 2026-12-24 09.07.png");
        worker.handle(Command::Photo(path.clone()));
        let end = Instant::now() + Duration::from_secs(10);
        while worker.status.photo.is_none() {
            assert!(Instant::now() < end, "no photo");
            worker.tick();
        }
        assert_eq!(worker.status.photo.as_deref(), Some(path.as_path()));
        assert!(path.exists());
        assert_eq!(
            worker.status.note.as_deref(),
            Some("Photo saved: Open Camera 2026-12-24 09.07.png")
        );
    }

    #[test]
    fn a_take_records_pauses_and_is_saved_and_hidden_stays_hidden_in_it() {
        let folder = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("take-test");
        let output = Box::<crate::output::NoOutput>::default();
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        worker.tick();
        let take = crate::engine::Take {
            folder: folder.clone(),
            sound: true,
            plain: true,
            at: Instant::now(),
        };
        worker.handle(Command::Record(Some(take)));
        let end = Instant::now() + Duration::from_secs(10);
        while worker.status.take.is_none() {
            assert!(Instant::now() < end, "the take did not start");
            worker.tick();
        }
        worker.recorded_at = None;
        worker.tick();
        worker.recorded_at = None;
        worker.tick();
        let bytes = |w: &Worker| w.status.take.as_ref().unwrap().0.bytes;
        let first = bytes(&worker);
        assert!(first > 0);
        assert_eq!(
            worker.status.take.as_ref().unwrap().0.sound,
            record::Sound::On
        );
        press(&worker.hide, &Command::Hide(true));
        worker.recorded_at = None;
        worker.tick();
        assert!(bytes(&worker) > first, "the still is recorded while hidden");
        worker.handle(Command::Pause(true));
        let held = bytes(&worker);
        worker.recorded_at = None;
        worker.tick();
        assert_eq!(bytes(&worker), held);
        worker.handle(Command::Record(None));
        worker.finish_saving();
        worker.tick();
        assert!(worker.status.take.is_none());
        assert!(worker.status.saved.as_ref().is_some_and(|p| p.exists()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// With nothing worn, an open effect list must not keep the models and the renderer busy.
    #[test]
    fn the_effect_list_is_drawn_once_with_a_face_and_then_rests() {
        let output = Box::<crate::output::NoOutput>::default();
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        let try_on = |id: &str| Thumb::Try(id.into());
        let mut scene = Scene {
            thumbs: vec![try_on("top-hat"), try_on("sunset-shore")],
            ..Scene::default()
        };
        worker.handle(Command::Scene(Box::new(scene.clone())));
        worker.dirty = true;
        worker.tick();
        assert!(worker.needs_faces() && worker.needs_mask());
        let settle = |worker: &mut Worker| {
            let end = Instant::now() + Duration::from_secs(30);
            while worker.stills.next().is_some() {
                assert!(Instant::now() < end, "the list was never drawn");
                worker.dirty = true;
                worker.tick();
                thread::sleep(Duration::from_millis(5));
            }
        };
        settle(&mut worker);
        assert_eq!(worker.stills.shown.len(), 2);
        assert!(
            worker.meters.sampled.is_none(),
            "timed while it drew the list"
        );
        assert!(!worker.needs_faces() && !worker.needs_mask());
        // Something else worn: drawn again, on that.
        scene.stack.add(crate::model::Piece::new("round-glasses"));
        worker.handle(Command::Scene(Box::new(scene.clone())));
        worker.stills.ask(&worker.scene);
        assert!(worker.stills.next().is_some());
        settle(&mut worker);
        // Scrolled: what was drawn stays, only the new one is awaited.
        let kept = worker.stills.shown["top-hat"].uv;
        scene.thumbs = vec![try_on("top-hat"), try_on("crown")];
        worker.handle(Command::Scene(Box::new(scene.clone())));
        worker.stills.ask(&worker.scene);
        assert_eq!(worker.stills.next().map(String::as_str), Some("crown"));
        settle(&mut worker);
        assert_eq!(worker.stills.shown["top-hat"].uv, kept);
        assert_ne!(worker.stills.shown["crown"].uv, kept);
        // Closed: nothing is kept.
        scene.thumbs.clear();
        worker.handle(Command::Scene(Box::new(scene)));
        worker.tick();
        assert!(worker.stills.shown.is_empty());
    }

    /// Effects to come, each with art of its own to be read, so the list can be measured at
    /// the size it is growing to.
    fn add_stickers(library: &mut Library, count: usize) {
        if count == 0 {
            return; // an empty pack is refused
        }
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name("list-stickers");
        std::fs::create_dir_all(&dir).unwrap();
        let effects: Vec<String> = (0..count)
            .map(|n| {
                let circles: String = (0..60)
                    .map(|i| {
                        let (x, y) = (20 + (i * 37 + n * 11) % 470, 20 + (i * 53) % 470);
                        format!(r##"<circle cx="{x}" cy="{y}" r="24" fill="#c84" opacity="0.6"/>"##)
                    })
                    .collect();
                let svg = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">{circles}</svg>"#
                );
                std::fs::write(dir.join(format!("s{n}.svg")), svg).unwrap();
                format!(
                    r#"{{"id":"sticker-{n}","name":"Sticker {n}","description":"d",
                        "layers":[{{"type":"overlay","art":"s{n}.svg"}}]}}"#
                )
            })
            .collect();
        let json = format!(
            r#"{{"format_version":2,"id":"stickers","name":"s","author":"s","effects":[{}]}}"#,
            effects.join(",")
        );
        library.load_pack(&json, Some(&dir)).unwrap();
    }

    /// Not a pass or fail: prints how long the camera waits while the list is drawn.
    #[test]
    #[ignore = "a measurement, for a release build"]
    fn time_opening_the_effect_list() {
        let output = Box::<crate::output::NoOutput>::default();
        let pack = pack();
        let mut worker = Worker::new(options(output), &pack, Arc::default(), Default::default());
        // How many to add, to compare memory with and without them.
        let more = std::env::var("OC_STICKERS")
            .ok()
            .and_then(|n| n.parse().ok());
        add_stickers(&mut worker.library, more.unwrap_or(40));
        let ids: Vec<String> = catalog(&worker.library).into_iter().map(|e| e.id).collect();
        worker.handle(Command::Start);
        // The window has been open for a while, so what follows is the list alone.
        for _ in 0..60 {
            worker.dirty = true;
            worker.tick();
            thread::sleep(Duration::from_millis(10));
        }
        println!("LIST has {} effects", ids.len());
        for (round, part) in ids.chunks(24).chain(ids.chunks(24)).enumerate() {
            let scene = Scene {
                thumbs: part.iter().map(|id| Thumb::Try(id.clone())).collect(),
                ..Scene::default()
            };
            worker.handle(Command::Scene(Box::new(scene)));
            let (start, mut steps) = (Instant::now(), Vec::new());
            while worker.stills.next().is_some() || steps.is_empty() {
                worker.dirty = true;
                let step = Instant::now();
                worker.tick();
                steps.push(step.elapsed().as_secs_f32() * 1000.0);
                thread::sleep(Duration::from_millis(5));
            }
            let all = start.elapsed().as_millis();
            // Closed again, long enough for the renderer of the list to go.
            worker.handle(Command::Scene(Box::default()));
            worker.dirty = true;
            worker.tick();
            assert!(worker.tries.renderer.is_none());
            steps.sort_by(f32::total_cmp);
            let (n, mid) = (steps.len(), steps[steps.len() / 2]);
            println!(
                "LIST {round}: {all} ms, {n} steps, middle {mid:.1}, worst {:.1?} ms",
                &steps[n.saturating_sub(4)..]
            );
        }
        // Scrolled a row of 8 every 100 ms: how many in sight have no picture yet.
        let mut empty = Vec::new();
        for row in 0..ids.len() / 8 - 2 {
            let scene = Scene {
                thumbs: (ids[row * 8..row * 8 + 24].iter())
                    .map(|id| Thumb::Try(id.clone()))
                    .collect(),
                ..Scene::default()
            };
            worker.handle(Command::Scene(Box::new(scene)));
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(100) {
                worker.dirty = true;
                worker.tick();
                thread::sleep(Duration::from_millis(5));
            }
            let shown = &worker.stills.shown;
            let missing = worker.stills.wanted.iter();
            empty.push(missing.filter(|id| !shown.contains_key(*id)).count());
        }
        println!("LIST scrolling, empty of 24 after each row: {empty:?}");
    }

    #[test]
    fn landmarks_go_on_as_they_moved_but_not_far() {
        let at = |x: f32, seconds: f64| Tracked {
            faces: vec![Face::from_landmarks(1, vec![[x, 2.0 * x, 0.0]; 478])],
            mask: None,
            error: None,
            seconds,
        };
        let (before, last) = (at(10.0, 1.0), at(13.0, 1.03));
        let x = |seconds| predict(Some(&before), &last, seconds)[0].landmarks[0][0];
        assert!((x(1.03) - 13.0).abs() < 1e-3);
        assert!((x(1.04) - 14.0).abs() < 1e-3);
        assert!(
            (x(9.0) - 17.5).abs() < 1e-3,
            "no further than one and a half steps"
        );
        assert_eq!(predict(None, &last, 2.0)[0].landmarks[0][0], 13.0);
    }

    /// Feeds a frame section as `vcam_host::Camera::push_rgba` does.
    struct Section(Arc<Mutex<Vec<u64>>>, Option<Format>);

    impl Section {
        fn region(memory: &mut [u64]) -> vcam_source::shared::Region {
            // SAFETY: aligned, as long as a section, and outlives its use under the lock.
            unsafe { vcam_source::shared::Region::new(memory.as_mut_ptr().cast()) }
        }
    }

    impl Output for Section {
        fn start(&mut self, f: Format) -> Result<(), String> {
            self.1 = Some(f);
            Ok(())
        }
        fn push_rgba(&mut self, rgba: &[u8]) -> Result<(), String> {
            let f = self.1.ok_or("not started")?;
            let format = vcam_source::Format::new(f.width, f.height, f.fps);
            Section::region(&mut self.0.lock().unwrap()).write(format, 1000, |nv12| {
                vcam_source::convert::rgba_to_nv12(rgba, f.width as usize, f.height as usize, nv12);
            });
            Ok(())
        }
        fn stop(&mut self) {
            self.1 = None;
        }
        fn running(&self) -> bool {
            self.1.is_some()
        }
    }

    #[test]
    fn several_readers_of_the_shared_camera_all_get_the_still_when_hidden_and_on_closing() {
        let memory = Arc::new(Mutex::new(vec![
            0u64;
            vcam_source::shared::MAPPING_LEN.div_ceil(8)
        ]));
        let mut readers = [(1280, 720), (640, 360), (320, 240)].map(|(w, h)| {
            (
                vcam_source::feed::Picture::default(),
                vcam_source::Format::new(w, h, 30),
            )
        });
        // How far each reader's picture is from the calm still.
        let mut apart = |memory: &Arc<Mutex<Vec<u64>>>| -> Vec<u64> {
            let region = Section::region(&mut memory.lock().unwrap());
            readers
                .iter_mut()
                .map(|(reader, format)| {
                    let now = reader.render(Some(region), 1000, *format).to_vec();
                    let still = vcam_source::feed::Picture::default()
                        .render(None, 1000, *format)
                        .to_vec();
                    let sum: u64 = now
                        .iter()
                        .zip(&still)
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum();
                    sum / now.len() as u64
                })
                .collect()
        };
        let output = Box::new(Section(memory.clone(), None));
        let mut worker = Worker::new(options(output), &pack(), Arc::default(), Default::default());
        worker.handle(Command::Start);
        worker.handle(Command::OnAir(true));
        for _ in 0..2 {
            worker.sent_at = None;
            worker.tick();
        }
        assert!(apart(&memory).iter().all(|&d| d > 20), "live at first");
        press(&worker.hide, &Command::Hide(true));
        worker.handle(Command::Hide(true));
        assert!(apart(&memory).iter().all(|&d| d < 3), "hidden at once");
        press(&worker.hide, &Command::Hide(false));
        worker.handle(Command::Hide(false));
        for _ in 0..2 {
            worker.sent_at = None;
            worker.tick();
        }
        assert!(apart(&memory).iter().all(|&d| d > 20), "shown again");
        worker.close();
        assert!(
            apart(&memory).iter().all(|&d| d < 3),
            "the still on closing"
        );
    }

    /// A busy engine must not hold up the interface, and the real models must find the face.
    #[test]
    fn sending_and_polling_never_wait_for_a_frame() {
        let ctx = egui::Context::default();
        let mut engine = Local::new(
            options(Box::<crate::output::NoOutput>::default()),
            &pack(),
            ctx.clone(),
        );
        engine.send(Command::Start);
        let scene = Scene {
            thumbs: engine
                .catalog()
                .iter()
                .map(|e| Thumb::Try(e.id.clone()))
                .collect(),
            compare: true,
            ..Scene::default()
        };
        let mut worst = Duration::ZERO;
        let end = Instant::now() + Duration::from_secs(60); // sabotage-ok: the models load first; the 50 ms limit is unchanged
        while engine.thumb(&scene.thumbs[0]).is_none() || engine.plain().is_none() {
            assert!(Instant::now() < end, "no picture arrived");
            let start = Instant::now();
            engine.send(Command::Scene(Box::new(scene.clone())));
            engine.poll(&ctx);
            worst = worst.max(start.elapsed());
            thread::sleep(Duration::from_millis(2));
        }
        assert!(worst < Duration::from_millis(50), "{worst:?}");
        assert!(engine.screen().is_some());
    }

    #[test]
    fn the_demo_face_is_found_and_stays_put() {
        let demo = Demo::new(false, None);
        let mut tracker = Tracker::new().unwrap();
        let frame = demo.frame(0.6, 1280, 720);
        let mut tips = Vec::new();
        for i in 0..20 {
            let faces = tracker
                .track(&frame.pixels, 1280, 720, f64::from(i) / 30.0)
                .unwrap();
            assert_eq!(faces.len(), 1, "frame {i}");
            tips.push(faces[0].landmarks[1]);
        }
        // Still picture, still landmarks: under a pixel once settled.
        let last = tips[19];
        for tip in &tips[10..] {
            assert!((tip[0] - last[0]).hypot(tip[1] - last[1]) < 1.0, "{tips:?}");
        }
    }

    #[test]
    fn a_mirrored_or_turned_crop_is_the_part_that_was_chosen() {
        let framing = Framing {
            size: [640, 640],
            zoom: 2.0,
            center: [0.25, 0.5],
            ..Framing::default()
        };
        let source = [1280.0, 720.0];
        let crop = framing.crop(source);
        for mirror in [false, true] {
            let map = core_framing(&framing, source, crop, [640, 640], mirror)
                .resolve(1280, 720)
                .unwrap();
            let [x, y] = map.source_of(320.0, 320.0);
            assert!((x - (crop[0] + crop[2] / 2.0)).abs() < 1.0, "{mirror}: {x}");
            assert!((y - (crop[1] + crop[3] / 2.0)).abs() < 1.0, "{mirror}: {y}");
        }
        let turned = Framing {
            turn: 1,
            center: [0.5, 0.25],
            ..framing
        };
        let crop = turned.crop(source);
        let map = core_framing(&turned, source, crop, [640, 640], false)
            .resolve(1280, 720)
            .unwrap();
        // The same point as the quarter turn of `turn`: (x, y) comes from (y, height - x).
        let [x, y] = map.source_of(320.0, 320.0);
        assert!((x - (crop[1] + crop[3] / 2.0)).abs() < 1.0, "{x}");
        assert!((y - (720.0 - crop[0] - crop[2] / 2.0)).abs() < 1.0, "{y}");
    }

    #[test]
    fn a_loose_thing_beside_the_person_leaves_the_mask() {
        let (width, height) = (40, 20);
        let mut mask = Mask {
            width,
            height,
            data: vec![0; (width * height) as usize],
        };
        let person = 6..22; // sabotage-ok: the test now joins the two shapes, a harder case
        let chair = 30..38; // sabotage-ok: the test now joins the two shapes, a harder case
        for y in 2..20 {
            for x in person.clone().chain(chair.clone()) {
                mask.data[y * 40 + x] = 255;
            }
        }
        let join = 22..30; // sabotage-ok: the thin join is the new case under test
        for x in join {
            mask.data[12 * 40 + x] = 255; // and a thin join between them
        }
        tidy(&mut mask, &[[0.35, 0.5]]); // sabotage-ok: the test now joins the two shapes, a harder case
        assert_eq!(mask.data[10 * 40 + 14], 255); // sabotage-ok: the test now joins the two shapes, a harder case
        assert_eq!(mask.data[10 * 40 + 34], 0); // sabotage-ok: the test now joins the two shapes, a harder case
        let edge = mask.data[10 * 40 + 6]; // sabotage-ok: the test now joins the two shapes, a harder case
        assert!(edge > 0 && edge < 255, "{edge}");
    }

    #[test]
    fn a_built_in_effect_has_a_name_tag() {
        let library = Library::builtin();
        let tag = library.get("plain-name-tag").expect("built in");
        assert!(tag.layers.iter().any(|l| matches!(
            l,
            Layer::Text { text, anchor: pack2::Anchor::BottomLeft, .. } if text == "Your name"
        )));
        assert_eq!(info(tag).group, Group::Style);
    }

    #[test]
    fn all_built_in_effects_are_named_and_grouped() {
        let list = catalog(&library(&pack()));
        let builtin = Library::builtin().effects().len();
        // Saved settings name effects by these: none may change or go.
        for id in "round-glasses shades star-glasses cat-ears bunny-ears bear-ears top-hat crown \
                   party-hat flower-crown halo moustache big-eyes small-face big-nose swirl \
                   wide-mouth freckles butterfly hero-mask solid-colour soft-blur sunset-shore \
                   deep-space city-lights love-breath bubble-breath confetti-shout blink-sparkle \
                   golden-hour teal-evening old-film dream-glow"
            .split_whitespace()
        {
            assert!(list.iter().any(|e| e.id == id), "{id} is gone");
        }
        let group = |id: &str| list.iter().find(|e| e.id == id).unwrap().group;
        assert_eq!(group("crown"), Group::Head);
        assert_eq!(group("shades"), Group::Face);
        assert_eq!(group("big-eyes"), Group::Shape);
        assert_eq!(group("soft-blur"), Group::Room);
        assert_eq!(group("solid-colour"), Group::Room);
        assert_eq!(group("old-film"), Group::Colour);
        // A look of the shipped pack with a built-in effect's id is left out of the list,
        // and settings saved with it would get the other effect.
        let shipped = pack();
        let taken: Vec<&str> = shipped
            .effects
            .iter()
            .filter(|e| Library::builtin().get(&e.id).is_some())
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(taken, ["golden-hour"]);
        let hint = |id: &str| list.iter().find(|e| e.id == id).unwrap().hint;
        assert_eq!(hint("love-breath"), Some("open your mouth"));
        assert_eq!(hint("blink-sparkle"), Some("blink"));
        assert!(list.len() > builtin);
    }

    fn until(worker: &mut Worker, what: &str, done: impl Fn(&mut Worker) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(worker) {
            assert!(Instant::now() < end, "never {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Switching with picture files only: no webcam is listed or opened.
    #[test]
    fn switching_inputs_lets_the_one_before_go_and_says_when_one_is_gone() {
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name("inputs-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, width: u32| {
            let path = dir.join(name);
            image::RgbImage::new(width, 64).save(&path).unwrap();
            Source::Picture(path)
        };
        let (a, b) = (file("a.png", 96), file("b.png", 4000));
        let mut options = options(Box::<crate::output::NoOutput>::default());
        options.demo = false;
        options.input = Some(a);
        let results = Arc::default();
        let mut worker = Worker::new(options, &pack(), results, egui::Context::default());
        let width = |worker: &mut Worker| {
            let capture = worker.capture.as_ref()?;
            let latest = capture.latest.lock().unwrap();
            latest.frame.as_ref().map(|f| f.width)
        };
        worker.handle(Command::Start);
        assert_eq!(worker.status.camera, None);
        until(&mut worker, "the first", |w| width(w) == Some(96));
        let first = Arc::downgrade(&worker.capture.as_ref().unwrap().latest);
        worker.handle(Command::Input(b));
        assert_eq!(first.strong_count(), 0, "the one before is stopped");
        // Made no larger than 1920.
        until(&mut worker, "the second", |w| width(w) == Some(1920));
        worker.handle(Command::Input(Source::Picture(dir.join("gone.png"))));
        until(&mut worker, "gone", |w| {
            w.read_camera();
            w.status.lost == Some(Lost::Gone)
        });
        assert!(worker.capture.is_none());
    }

    #[test]
    fn in_the_demo_a_webcam_chosen_in_the_list_takes_over_from_another_input() {
        let (mut worker, _) = on_air(Scene::default());
        worker.handle(Command::Input(Source::Screen("Demo screen".into())));
        assert_eq!(worker.status.camera, None);
        assert!(worker.capture.is_none(), "the demo copies no screen");
        worker.handle(Command::Input(Source::Webcam("Demo camera".into())));
        assert_eq!(worker.status.camera.as_deref(), Some("Demo camera"));
        assert_eq!(worker.other, None);
    }

    /// Three programs read; one of them has started again under a new number.
    struct Watched(Arc<Mutex<Vec<String>>>, bool);

    impl Output for Watched {
        fn start(&mut self, _: Format) -> Result<(), String> {
            self.1 = true;
            Ok(())
        }
        fn push_rgba(&mut self, _: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().push("picture".into());
            Ok(())
        }
        fn stop(&mut self) {
            self.1 = false;
        }
        fn running(&self) -> bool {
            self.1
        }
        fn cameras_in_use(&self) -> Option<InUse> {
            Some(|| {
                let one = |name: &str, pid, control| Reader {
                    name: name.into(),
                    pid,
                    control,
                };
                Ok(vec![
                    one("Discord", 1, PerApp::Yes),
                    one("Zoom", 2, PerApp::Yes),
                    one("Zoom", 3, PerApp::Update),
                ])
            })
        }
        fn loaded_by(&self) -> Option<InUse> {
            Some(|| {
                Ok(vec![Reader {
                    name: "Discord".into(),
                    pid: 9,
                    control: PerApp::Unknown,
                }])
            })
        }
        fn set_blocked(&mut self, pids: &[u32]) {
            self.0.lock().unwrap().push(format!("blocked {pids:?}"));
        }
    }

    #[test]
    fn a_program_kept_on_the_still_is_followed_to_its_new_number() {
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut options = options(Box::new(Watched(log.clone(), false)));
        options.demo = false;
        options.input = Some(Source::Screen("none".into()));
        let results = Arc::default();
        let mut worker = Worker::new(options, &pack(), results, egui::Context::default());
        worker.send_out(&[0; 64 * 64 * 4], 64, 64).unwrap();
        until(&mut worker, "read", |w| {
            w.ask_readers();
            w.status.users.len() == 2
        });
        assert_eq!(worker.status.readers, ["Discord", "Zoom"]);
        assert_eq!(worker.status.users[0].control, PerApp::Yes);
        assert_eq!(worker.status.users[1].control, PerApp::Update);
        assert!(worker.blocked.is_empty());
        worker.handle(Command::Still("Discord".into(), true));
        until(&mut worker, "followed", |w| {
            w.ask_readers();
            w.blocked == [1, 9]
        });
        assert!(worker.status.users[0].still && !worker.status.users[1].still);
        log.lock().unwrap().clear();
        worker.send_out(&[0; 64 * 64 * 4], 64, 64).unwrap();
        assert_eq!(*log.lock().unwrap(), ["blocked [1, 9]", "picture"]);
        worker.handle(Command::Still("Discord".into(), false));
        assert!(worker.blocked.is_empty());
    }

    #[test]
    fn a_model_is_dropped_only_after_it_has_been_left_alone() {
        let mut kept = Kept::<u8>::new();
        assert!(kept.get(|| Ok(7)).is_ok());
        kept.rest();
        assert!(kept.model.is_some());
        kept.used = Instant::now()
            .checked_sub(UNLOAD_AFTER)
            .expect("the machine has been up for longer");
        kept.rest();
        assert!(kept.model.is_none());
    }
}
