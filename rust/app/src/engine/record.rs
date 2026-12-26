//! Recording as the engine sees it: `crates/recorder` behind traits, and a stand-in for the
//! demo and the tests. The names and shapes follow that crate one to one.

use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

/// The webcam's own microphone, never the Windows default one.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MicState {
    Available(Microphone),
    #[default]
    None,
    Blocked,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub microphone: Option<Microphone>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sound {
    On,
    #[default]
    Off,
    /// The microphone went away; the picture goes on.
    Lost,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub recorded: Duration,
    pub bytes: u64,
    pub dropped: u64,
    pub sound: Sound,
    /// Set when the recorder ended the take by itself, in words.
    pub stopped: Option<String>,
}

pub trait Recorder: Send {
    fn push_rgba(&self, rgba: &[u8], at: Instant);
    fn pause(&self);
    fn resume(&self);
    fn status(&self) -> Status;
    /// The video encoder's name and whether it is the graphics card's.
    fn encoder(&self) -> Option<(String, bool)> {
        None
    }
    fn stop(self: Box<Self>) -> Result<PathBuf, String>;
}

pub trait Meter {
    /// 0..=1
    fn level(&self) -> f32;
}

/// What `crates/recorder` offers as free functions and constructors.
pub trait Studio: Send + Sync {
    /// Takes the camera's symbolic link.
    fn microphone(&self, camera_link: &str) -> MicState;
    fn meter(&self, microphone: &Microphone) -> Result<Box<dyn Meter>, String>;
    /// Blocks for a second, sometimes several, so it is called on a thread of its own.
    fn start(&self, settings: Settings) -> Result<Box<dyn Recorder>, String>;
}

/// The real recorder.
#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
pub struct Real {
    /// False in the demo, which never goes near a microphone.
    pub listen: bool,
}

#[cfg(windows)]
mod real {
    use super::*;
    use nj_camera_recorder as crate_;

    fn theirs(m: &Microphone) -> crate_::Microphone {
        crate_::Microphone {
            id: m.id.clone(),
            name: m.name.clone(),
        }
    }

    impl Studio for Real {
        fn microphone(&self, camera_link: &str) -> MicState {
            if !self.listen {
                return MicState::None;
            }
            match crate_::webcam_microphone(camera_link) {
                crate_::MicState::Available(m) => MicState::Available(Microphone {
                    id: m.id,
                    name: m.name,
                }),
                crate_::MicState::None => MicState::None,
                crate_::MicState::Blocked => MicState::Blocked,
            }
        }
        fn meter(&self, microphone: &Microphone) -> Result<Box<dyn Meter>, String> {
            if !self.listen {
                return Err("the demo has no microphone".into());
            }
            Ok(Box::new(crate_::LevelMeter::open(&theirs(microphone))?))
        }
        fn start(&self, s: Settings) -> Result<Box<dyn Recorder>, String> {
            let recorder = crate_::Recorder::start(crate_::Settings {
                path: s.path,
                width: s.width,
                height: s.height,
                fps: s.fps,
                microphone: s.microphone.as_ref().filter(|_| self.listen).map(theirs),
            })?;
            Ok(Box::new(recorder))
        }
    }

    impl Meter for crate_::LevelMeter {
        fn level(&self) -> f32 {
            self.level()
        }
    }

    impl Recorder for crate_::Recorder {
        fn push_rgba(&self, rgba: &[u8], at: Instant) {
            self.push_rgba(rgba, at);
        }
        fn pause(&self) {
            self.pause();
        }
        fn resume(&self) {
            self.resume();
        }
        fn status(&self) -> Status {
            let s = self.status();
            Status {
                recorded: s.recorded,
                bytes: s.bytes,
                dropped: s.dropped,
                sound: match s.sound {
                    crate_::Sound::On => Sound::On,
                    crate_::Sound::Off => Sound::Off,
                    crate_::Sound::Lost => Sound::Lost,
                },
                stopped: s.stopped,
            }
        }
        fn encoder(&self) -> Option<(String, bool)> {
            Some(self.encoder()).filter(|e| !e.0.is_empty())
        }
        fn stop(self: Box<Self>) -> Result<PathBuf, String> {
            (*self).stop()
        }
    }
}

/// The demo's recorder: it keeps the time and writes a small note where the video would be.
/// No microphone and no encoder are ever touched.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum StandIn {
    /// A webcam with a microphone.
    #[default]
    Usual,
    NoMicrophone,
    Blocked,
    /// The microphone goes away during the take.
    Lost,
    /// The take is ended for want of disk room.
    DiskFull,
}

/// How long into a take the stand-in's troubles start.
const TROUBLE: Duration = Duration::from_secs(2);

impl Studio for StandIn {
    fn microphone(&self, _: &str) -> MicState {
        match self {
            Self::NoMicrophone => MicState::None,
            Self::Blocked => MicState::Blocked,
            _ => MicState::Available(Microphone {
                id: "demo".into(),
                name: "Demo microphone".into(),
            }),
        }
    }
    fn meter(&self, _: &Microphone) -> Result<Box<dyn Meter>, String> {
        Ok(Box::new(Wave(Instant::now())))
    }
    fn start(&self, settings: Settings) -> Result<Box<dyn Recorder>, String> {
        let mut file = std::fs::File::create(&settings.path).map_err(|e| e.to_string())?;
        writeln!(
            file,
            "NJ-Camera demo: {}x{} at {} fps. Not a video.",
            settings.width, settings.height, settings.fps
        )
        .map_err(|e| e.to_string())?;
        Ok(Box::new(Take {
            trouble: *self,
            sound: settings.microphone.is_some(),
            path: settings.path,
            pixels: u64::from(settings.width) * u64::from(settings.height),
            frames: Cell::new(0),
            ran: Cell::new(Duration::ZERO),
            since: Cell::new(Some(Instant::now())),
        }))
    }
}

struct Wave(Instant);

impl Meter for Wave {
    fn level(&self) -> f32 {
        let t = self.0.elapsed().as_secs_f32();
        0.45 + 0.3 * (t * 7.0).sin() * (t * 1.3).cos()
    }
}

struct Take {
    trouble: StandIn,
    sound: bool,
    path: PathBuf,
    pixels: u64,
    frames: Cell<u64>,
    ran: Cell<Duration>,
    since: Cell<Option<Instant>>,
}

impl Take {
    fn time(&self) -> Duration {
        self.ran.get() + self.since.get().map_or(Duration::ZERO, |s| s.elapsed())
    }
}

impl Recorder for Take {
    fn push_rgba(&self, _: &[u8], _: Instant) {
        if self.since.get().is_some() {
            self.frames.set(self.frames.get() + 1);
        }
    }
    fn pause(&self) {
        self.ran.set(self.time());
        self.since.set(None);
    }
    fn resume(&self) {
        if self.since.get().is_none() {
            self.since.set(Some(Instant::now()));
        }
    }
    fn status(&self) -> Status {
        let time = self.time();
        let late = time >= TROUBLE;
        Status {
            recorded: time,
            // About what H.264 would take.
            bytes: self.frames.get() * self.pixels / 160,
            dropped: 0,
            sound: match (self.sound, self.trouble) {
                (false, _) => Sound::Off,
                (true, StandIn::Lost) if late => Sound::Lost,
                _ => Sound::On,
            },
            stopped: (late && self.trouble == StandIn::DiskFull)
                .then(|| "Recording stopped: the disk is nearly full (500 MB left).".into()),
        }
    }
    fn stop(self: Box<Self>) -> Result<PathBuf, String> {
        Ok(self.path)
    }
}

/// The name of a take without the program's own, which was "Open Camera" until 0.8.
pub fn short(name: &str) -> Option<&str> {
    name.strip_prefix("NJ-Camera ")
        .or_else(|| name.strip_prefix("Open Camera "))
}

/// "NJ-Camera 2026-12-23 14.05.mp4", with a number when that minute already has one.
pub fn file_name(folder: &std::path::Path, now: [u16; 5]) -> PathBuf {
    named(folder, now, "mp4")
}

/// A photo is named as a video is.
pub fn photo_name(folder: &std::path::Path, now: [u16; 5]) -> PathBuf {
    named(folder, now, "png")
}

fn named(
    folder: &std::path::Path,
    [year, month, day, hour, minute]: [u16; 5],
    kind: &str,
) -> PathBuf {
    let stem = format!("NJ-Camera {year}-{month:02}-{day:02} {hour:02}.{minute:02}");
    let mut path = folder.join(format!("{stem}.{kind}"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}).{kind}"));
        n += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("record-test");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_photo_is_named_like_a_video_and_never_replaces_one() {
        let dir = folder().join(format!("photo-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = photo_name(&dir, [2026, 12, 24, 9, 7]);
        assert!(first.ends_with("NJ-Camera 2026-12-24 09.07.png"));
        std::fs::write(&first, b"x").unwrap();
        let second = photo_name(&dir, [2026, 12, 24, 9, 7]);
        assert!(second.ends_with("NJ-Camera 2026-12-24 09.07 (2).png"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_second_take_in_the_same_minute_does_not_replace_the_first() {
        let dir = folder().join("names");
        std::fs::create_dir_all(&dir).unwrap();
        let first = file_name(&dir, [2026, 12, 23, 14, 5]);
        assert!(first.ends_with("NJ-Camera 2026-12-23 14.05.mp4"));
        std::fs::write(&first, "x").unwrap();
        let second = file_name(&dir, [2026, 12, 23, 14, 5]);
        assert!(second.ends_with("NJ-Camera 2026-12-23 14.05 (2).mp4"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_stand_in_counts_time_and_stops_counting_while_paused() {
        let take = StandIn::Usual
            .start(Settings {
                path: folder().join("take.mp4"),
                width: 640,
                height: 480,
                fps: 30,
                microphone: None,
            })
            .unwrap();
        take.push_rgba(&[], Instant::now());
        take.pause();
        let held = take.status();
        std::thread::sleep(Duration::from_millis(30));
        take.push_rgba(&[], Instant::now());
        assert_eq!(take.status(), held);
        assert_eq!((held.bytes, held.sound), (640 * 480 / 160, Sound::Off));
        take.resume();
        std::thread::sleep(Duration::from_millis(30));
        assert!(take.status().recorded > held.recorded);
        assert!(take.stop().unwrap().exists());
    }
}
