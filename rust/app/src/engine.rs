//! The seam between the interface and the pixels. The interface only ever talks to [`Engine`];
//! `local` runs the face, render and camera crates on its own threads.

pub mod camera;
pub mod controls;
mod demo;
/// The processor stand-in of the first build, kept for the interface tests.
#[cfg(test)]
pub mod draw;
pub mod local;
pub mod record;
pub mod screen;
mod slow;
mod surprise;

use crate::model::{Piece, Scene, Source, Stack, Thumb};
use crate::own::{Own, Wear};
use eframe::egui;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Face,
    Head,
    Room,
    Colour,
    Style,
    Shape,
}

impl Group {
    pub const ALL: [Self; 6] = [
        Self::Face,
        Self::Head,
        Self::Room,
        Self::Colour,
        Self::Style,
        Self::Shape,
    ];
    pub fn name(self) -> &'static str {
        ["Face", "Head", "Room", "Colour", "Style", "Shape"][self as usize]
    }
}

/// One setting of an effect. Its panel is built from these.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    pub key: String,
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

#[derive(Clone, Debug)]
pub struct EffectInfo {
    pub id: String,
    pub name: String,
    pub group: Group,
    /// Words people type to find it.
    pub tags: Vec<String>,
    pub description: String,
    pub params: Vec<ParamSpec>,
    /// What the person does to set it off.
    pub hint: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// A control the camera's driver offers.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceControl {
    pub id: u32,
    pub name: &'static str,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub value: i32,
    pub auto: bool,
    pub can_auto: bool,
    /// The driver's usual value, to go back to; `None` when it gives none.
    pub default: Option<i32>,
}

/// Why the webcam that was running stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    Unplugged,
    Busy,
    /// A picture file or a screen that is no longer there.
    Gone,
}

/// A program taking pictures from our camera.
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    pub name: String,
    /// When it was first seen reading.
    pub since: std::time::Instant,
    pub control: PerApp,
    /// The person chose the still picture for it.
    pub still: bool,
}

/// Whether one program alone can be given the still picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerApp {
    Yes,
    /// The installed camera is from before this could be done.
    Update,
    /// It reads Windows' own kind of camera, which every program shares.
    Windows,
    /// It runs as administrator, so what it loaded cannot be looked at.
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    /// The webcam stopped; it is tried again by itself.
    pub lost: Option<Lost>,
    pub cameras: Vec<String>,
    pub camera: Option<String>,
    pub modes: Vec<Mode>,
    pub mode: Option<Mode>,
    pub controls: Vec<DeviceControl>,
    /// What each Auto picture control chose, in the order of `Control::ALL`.
    pub auto: [f32; 9],
    /// Something went wrong, in words that say what to do.
    pub problem: Option<String>,
    /// Something worth saying that is not a problem.
    pub note: Option<String>,
    /// Camera picture size before turning.
    pub source: [f32; 2],
    pub on_air: bool,
    /// Whether "Open Camera" is installed, and whether this Windows can run it.
    pub installed: bool,
    /// The camera every program shares is still to be installed, over an earlier one or not.
    pub needs_filter: bool,
    pub old_camera: bool,
    /// What goes out goes into OBS's camera.
    pub obs: bool,
    pub available: bool,
    /// Names of the apps reading the camera, when the output can tell.
    pub readers: Vec<String>,
    /// The same programs for the Sources panel, also while the camera is off and it is open.
    pub users: Vec<User>,
    /// The screens that can be an input, as last listed.
    pub screens: Vec<String>,
    /// The take being made, and whether it is paused.
    pub take: Option<(record::Status, bool)>,
    /// The take finished last.
    pub saved: Option<PathBuf>,
    /// The photo saved last.
    pub photo: Option<PathBuf>,
    pub microphone: record::MicState,
    /// Heard by the microphone now, while the record bar shows it.
    pub level: f32,
    /// The recorder is opening, or waiting for the countdown to end.
    pub starting: bool,
    /// The video encoder of the last take, and whether it is the graphics card's.
    pub encoder: Option<(String, bool)>,
    /// Others see the calm still.
    pub hidden: bool,
    /// Counts the pictures delivered.
    pub frame: u64,
    /// Pictures a second the webcam really delivers; 0 until it is measured.
    pub webcam_fps: f32,
    /// The size and rate others get, while something is sent.
    pub sent: Option<Mode>,
    /// Webcam pictures that arrived and were never drawn, since this webcam was opened.
    pub dropped: u64,
    /// Time one picture takes, from the webcam's to a finished one, in milliseconds.
    pub picture_ms: f32,
    /// Pictures take too long: what to say. Stays until [`Command::SlowSeen`], or until the
    /// effect named is taken off.
    pub slow: Option<Slow>,
}

/// The slow effect notice.
#[derive(Clone, Debug, PartialEq)]
pub struct Slow {
    /// The id of the worn effect whose removal saves most; `None`: "Your PC is busy".
    pub effect: Option<String>,
    /// The part of the time per picture that removing it saves, 0 to 1.
    pub saves: f32,
}

impl Status {
    /// What the Status view copies for a bug report: no names of files or people. The
    /// webcam's own name is left out, since a phone's is often its owner's.
    pub fn report(&self) -> String {
        let webcam = self.mode.map_or_else(
            || "none".into(),
            |m| {
                let [w, h] = self.source;
                format!(
                    "{w}x{h}, {} a second asked, {:.1} arriving",
                    m.fps, self.webcam_fps
                )
            },
        );
        let sent = self.sent.map_or_else(
            || "nothing".into(),
            |m| format!("{}x{} at {}", m.width, m.height, m.fps),
        );
        let programs = if self.readers.is_empty() {
            "none".into()
        } else {
            self.readers.join(", ")
        };
        format!(
            "Open Camera {}\nWebcam: {webcam}\nSent: {sent}\nPrograms: {programs}\n\
             Dropped pictures: {}\nTime per picture: {:.1} ms\n",
            env!("CARGO_PKG_VERSION"),
            self.dropped,
            self.picture_ms
        )
    }
}

/// What a recording is made of.
#[derive(Clone, Debug)]
pub struct Take {
    pub folder: PathBuf,
    pub sound: bool,
    /// The picture as framed and adjusted, with no pieces on.
    pub plain: bool,
    /// When the countdown ends and the take begins.
    pub at: std::time::Instant,
}

#[derive(Debug)]
pub enum Command {
    Scene(Box<Scene>),
    /// Look for cameras again.
    Refresh,
    /// Makes this the live input; the one before is let go.
    Input(Source),
    /// Lists the webcams and screens there are now.
    ListSources,
    /// Gives the program of this name the still picture, or the person again.
    Still(String, bool),
    /// Try the lost webcam again now.
    Retry,
    /// For the demo and tests: pretend the webcam stopped, or came back.
    DemoLost(Option<Lost>),
    Camera(String),
    Mode(Mode),
    Control {
        id: u32,
        value: i32,
        auto: bool,
    },
    OnAir(bool),
    /// Others get the calm still instead of the picture.
    Hide(bool),
    ToggleHide,
    /// The program is closing.
    Quit,
    /// Install the camera; Windows asks for permission.
    Install,
    Record(Option<Take>),
    Pause(bool),
    /// The camera has a new picture.
    Frame,
    /// The window is out of sight.
    Minimised(bool),
    /// The last take was deleted, or set aside.
    Forget,
    Photo(PathBuf),
    /// One of the person's own files was added or removed.
    Reload,
    Start,
    /// The slow effect notice was read; it goes.
    SlowSeen,
}

#[derive(Clone, Copy)]
pub struct Shown {
    pub id: egui::TextureId,
    /// The part of the texture that is this picture.
    pub uv: egui::Rect,
}

pub trait Engine {
    fn catalog(&self) -> &[EffectInfo];
    /// What the person added themselves.
    fn own(&self) -> &[Own] {
        &[]
    }
    /// Copies a file into the person's data folder. Its effects are in the catalog at once.
    fn add_own(&mut self, _file: &Path, _wear: Option<Wear>) -> Result<Own, String> {
        Err("this run keeps no files".into())
    }
    /// Takes one away, to the Recycle Bin.
    fn remove_own(&mut self, _folder: &str) -> Result<(), String> {
        Err("this run keeps no files".into())
    }
    /// Never waits for a frame.
    fn send(&mut self, command: Command);
    /// The same as `send`, for another thread: the hotkeys act without the window.
    fn remote(&self) -> Option<Box<dyn Fn(Command) + Send>> {
        None
    }
    /// Takes the newest pictures and state. Never waits.
    fn poll(&mut self, ctx: &egui::Context);
    fn status(&self) -> &Status;
    /// The words an effect shows when the person has typed none; `Some` only for effects
    /// with a name tag, which get a text field.
    fn default_text(&self, _id: &str) -> Option<String> {
        None
    }
    /// Two or three effects that go with what is worn, for Surprise me. Put them in
    /// [`Scene::surprise`] to try them, or on the stack to keep them.
    fn surprise(&self, _worn: &Stack, _seed: u64) -> Vec<Piece> {
        Vec::new()
    }
    /// What the person sees: framed, with the stack (and anything being tried).
    fn screen(&self) -> Option<Shown>;
    /// The same framing with nothing added.
    fn plain(&self) -> Option<Shown>;
    /// The whole camera picture, for choosing the crop.
    fn source(&self) -> Option<Shown>;
    fn thumb(&self, which: &Thumb) -> Option<Shown>;

    fn info(&self, id: &str) -> Option<&EffectInfo> {
        self.catalog().iter().find(|e| e.id == id)
    }
}
