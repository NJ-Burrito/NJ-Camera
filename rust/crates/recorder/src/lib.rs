//! Records the processed picture and the webcam's own microphone to a crash-safe MP4.
//! Windows only: H.264 and AAC come from Media Foundation.
#![cfg(windows)]

mod audio;
mod devices;
mod mux;
mod pixels;
mod timeline;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::HSTRING;

use mux::{AUDIO_CHANNELS, AUDIO_RATE, Mux, Platform};
use timeline::{Clock, frames_at, place};

const DISK_FLOOR: u64 = 500 * 1024 * 1024;
/// Frames that may wait for the encoder before new ones are dropped.
const QUEUE: usize = 6;
/// How far picture and sound may lag the clock before the gap is filled. Sound waits longer: packets
/// of a busy computer arrive late but are not lost.
const PATIENCE: Duration = Duration::from_millis(300);
const SOUND_PATIENCE: Duration = Duration::from_secs(1);

pub struct Settings {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub microphone: Option<Microphone>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

#[derive(Debug)]
pub enum MicState {
    Available(Microphone),
    None,
    Blocked,
}

/// The microphone that is part of the same physical device as the camera, never the default one.
/// Takes the camera's symbolic link or device instance id.
pub fn webcam_microphone(camera_symbolic_link_or_id: &str) -> MicState {
    devices::webcam_microphone(camera_symbolic_link_or_id)
}

pub struct LevelMeter {
    level: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

impl LevelMeter {
    pub fn open(microphone: &Microphone) -> Result<Self, String> {
        let level = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = level.clone();
        let tone = audio::Tone {
            epoch: Instant::now(),
            drift_ppm: 0.0,
            vanish_after: None,
        };
        let thread = audio::start(&microphone.id, tone, stop.clone(), move |_, samples| {
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            // rises at once, falls over about a quarter of a second
            let held = f32::from_bits(shared.load(Ordering::Relaxed)) * 0.85;
            let value = (f32::from(peak) / 32_767.0).min(1.0).max(held);
            shared.store(value.to_bits(), Ordering::Relaxed);
        })?;
        Ok(Self {
            level,
            stop,
            thread: Some(thread),
        })
    }

    /// 0..1; 0 once the microphone is gone.
    pub fn level(&self) -> f32 {
        if self.thread.as_ref().is_none_or(JoinHandle::is_finished) {
            return 0.0;
        }
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

impl Drop for LevelMeter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    On,
    Off,
    Lost,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub recorded: Duration,
    pub bytes: u64,
    pub dropped: u64,
    pub sound: Sound,
    pub stopped: Option<String>,
}

/// Hooks for the proofs: a generated sound source and a pretend disk. Not part of the API.
#[doc(hidden)]
#[derive(Default)]
pub struct Test {
    pub epoch: Option<Instant>,
    pub drift_ppm: f64,
    pub vanish_after: Option<Duration>,
    pub disk_free: Option<u64>,
    pub software_encoder: bool,
}

#[doc(hidden)]
pub const TEST_TONE: &str = audio::TEST_TONE;

struct Shared {
    clock: Mutex<Clock>,
    dropped: AtomicU64,
    stop_at: Mutex<Option<Instant>>,
    /// Frame buffers back from the encoder: fresh 8 MB ones cost a page fault per 4 KB.
    spare: Mutex<Vec<Vec<u8>>>,
    state: Mutex<State>,
}

struct State {
    sound: Sound,
    stopped: Option<String>,
    encoder: (String, bool),
    end: Option<Duration>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Frame {
    rgba: Vec<u8>,
    at: Instant,
}

pub struct Recorder {
    shared: Arc<Shared>,
    frames: SyncSender<Frame>,
    worker: Option<JoinHandle<Result<(), String>>>,
    path: PathBuf,
    size: usize,
}

impl Recorder {
    pub fn start(settings: Settings) -> Result<Self, String> {
        Self::start_test(settings, Test::default())
    }

    #[doc(hidden)]
    pub fn start_test(settings: Settings, test: Test) -> Result<Self, String> {
        let Settings {
            width, height, fps, ..
        } = settings;
        let path = unused(&settings.path);
        if width % 2 == 1 || height % 2 == 1 {
            return Err(format!(
                "{width}x{height}: video needs an even width and height."
            ));
        }
        if !(64..=4096).contains(&width)
            || !(64..=4096).contains(&height)
            || !(1..=120).contains(&fps)
        {
            return Err(format!("{width}x{height} at {fps} fps cannot be recorded."));
        }
        if free_space(&path, &test).is_some_and(|free| free <= DISK_FLOOR) {
            return Err("The disk is nearly full: recording needs more than 500 MB free.".into());
        }
        let shared = Arc::new(Shared {
            clock: Mutex::new(Clock::new(Instant::now())),
            dropped: AtomicU64::new(0),
            stop_at: Mutex::new(None),
            spare: Mutex::new(Vec::new()),
            state: Mutex::new(State {
                sound: if settings.microphone.is_some() {
                    Sound::On
                } else {
                    Sound::Off
                },
                stopped: None,
                encoder: Default::default(),
                end: None,
            }),
        });
        let (frames, receiver) = mpsc::sync_channel(QUEUE);
        let (ready, started) = mpsc::channel();
        let worker = {
            let settings = Settings {
                path: path.clone(),
                ..settings
            };
            let shared = shared.clone();
            thread::spawn(move || match Worker::new(settings, test, shared) {
                Ok(worker) => {
                    let _ = ready.send(Ok(()));
                    worker.run(receiver)
                }
                Err(e) => {
                    let _ = ready.send(Err(e));
                    Ok(())
                }
            })
        };
        started
            .recv()
            .map_err(|_| "The recorder did not start.".to_owned())??;
        Ok(Self {
            shared,
            frames,
            worker: Some(worker),
            path,
            size: width as usize * height as usize * 4,
        })
    }

    /// Copies the frame and returns; a frame the encoder has no room for is counted as dropped.
    pub fn push_rgba(&self, frame: &[u8], at: Instant) {
        // one lock at a time: `status` takes them in the other order
        let recording = lock(&self.shared.clock).media(at).is_some();
        if !recording || lock(&self.shared.state).stopped.is_some() {
            return;
        }
        let mut rgba = lock(&self.shared.spare).pop().unwrap_or_default();
        rgba.clear();
        rgba.extend_from_slice(frame);
        if frame.len() != self.size || self.frames.try_send(Frame { rgba, at }).is_err() {
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn pause(&self) {
        lock(&self.shared.clock).pause(Instant::now());
    }

    pub fn resume(&self) {
        lock(&self.shared.clock).resume(Instant::now());
    }

    pub fn status(&self) -> Status {
        let state = lock(&self.shared.state);
        Status {
            recorded: state
                .end
                .unwrap_or_else(|| lock(&self.shared.clock).upto(Instant::now())),
            bytes: std::fs::metadata(&self.path).map_or(0, |m| m.len()),
            dropped: self.shared.dropped.load(Ordering::Relaxed),
            sound: state.sound,
            stopped: state.stopped.clone(),
        }
    }

    /// The H.264 encoder in use and whether it is hardware.
    #[doc(hidden)]
    pub fn encoder(&self) -> (String, bool) {
        lock(&self.shared.state).encoder.clone()
    }

    /// Finishes the file. A take that stopped by itself (disk full) is returned as well.
    pub fn stop(mut self) -> Result<PathBuf, String> {
        self.end()?;
        Ok(self.path.clone())
    }

    fn end(&mut self) -> Result<(), String> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        *lock(&self.shared.stop_at) = Some(Instant::now());
        worker
            .join()
            .map_err(|_| "The video encoder stopped unexpectedly.".to_owned())?
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

/// An earlier take is never written over: "name.mp4" becomes "name (2).mp4".
fn unused(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    std::iter::once(path.to_owned())
        .chain((2..).map(|n| path.with_file_name(format!("{stem} ({n}){ext}"))))
        .find(|p| !p.exists())
        .expect("some number is free")
}

fn black(width: usize, height: usize) -> Vec<u8> {
    let mut nv12 = vec![128; width * height * 3 / 2];
    nv12[..width * height].fill(16);
    nv12
}

fn free_space(path: &Path, test: &Test) -> Option<u64> {
    if let Some(free) = test.disk_free {
        let used = std::fs::metadata(path).map_or(0, |m| m.len());
        return Some(free.saturating_sub(used));
    }
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(".".as_ref());
    let mut free = 0;
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(folder.as_os_str()),
            Some(&mut free),
            None,
            None,
        )
    }
    .ok()
    .map(|()| free)
}

struct Capture {
    packets: Receiver<(Instant, Vec<i16>)>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    // Field order is drop order: the writer goes before the platform.
    mux: Mux,
    capture: Option<Capture>,
    _platform: Platform,
    shared: Arc<Shared>,
    test: Test,
    path: PathBuf,
    width: usize,
    height: usize,
    fps: u64,
    nv12: Vec<u8>,
    /// Video frames and sound sample frames written.
    pictures: u64,
    sound: u64,
}

impl Worker {
    fn new(settings: Settings, test: Test, shared: Arc<Shared>) -> Result<Self, String> {
        let platform = Platform::new()
            .map_err(|e| format!("Windows media could not start: {}", e.message()))?;
        let capture = match &settings.microphone {
            None => None,
            Some(mic) => {
                let (send, packets) = mpsc::channel();
                let stop = Arc::new(AtomicBool::new(false));
                let tone = audio::Tone {
                    epoch: test.epoch.unwrap_or_else(Instant::now),
                    drift_ppm: test.drift_ppm,
                    vanish_after: test.vanish_after,
                };
                let thread = audio::start(&mic.id, tone, stop.clone(), move |at, samples| {
                    let _ = send.send((at, samples.to_vec()));
                })
                .map_err(|e| format!("The microphone could not be opened: {e}"))?;
                Some(Capture {
                    packets,
                    stop,
                    thread: Some(thread),
                })
            }
        };
        let mux = Mux::new(
            &settings.path,
            settings.width,
            settings.height,
            settings.fps,
            capture.is_some(),
            !test.software_encoder,
        )
        .map_err(|e| format!("The video file could not be created: {}", e.message()))?;
        lock(&shared.state).encoder = mux.encoder();
        // Time starts now that everything is open.
        *lock(&shared.clock) = Clock::new(Instant::now());
        Ok(Self {
            mux,
            capture,
            _platform: platform,
            shared,
            test,
            path: settings.path,
            width: settings.width as usize,
            height: settings.height as usize,
            fps: u64::from(settings.fps),
            nv12: black(settings.width as usize, settings.height as usize),
            pictures: 0,
            sound: 0,
        })
    }

    fn run(mut self, frames: Receiver<Frame>) -> Result<(), String> {
        let mut checked = Instant::now();
        let mut reason = None;
        let result = loop {
            let stop_at = *lock(&self.shared.stop_at);
            let step = match frames.recv_timeout(Duration::from_millis(10)) {
                Ok(frame) => self.picture(frame),
                Err(RecvTimeoutError::Timeout) if stop_at.is_none() => self.catch_up(),
                Err(_) => Ok(()),
            };
            if let Err(e) = step.and_then(|()| self.hear()) {
                reason = Some(format!("Recording stopped: {}", e.message()));
                break Err(e);
            }
            if checked.elapsed() >= Duration::from_millis(200) {
                checked = Instant::now();
                if free_space(&self.path, &self.test).is_some_and(|free| free <= DISK_FLOOR) {
                    reason = Some(
                        "Recording stopped: the disk is nearly full (500 MB left).".to_owned(),
                    );
                    break Ok(());
                }
            }
            if let Some(at) = stop_at {
                break frames
                    .try_iter()
                    .try_for_each(|f| self.picture(f))
                    .and_then(|()| self.close_at(at));
            }
        };
        let now = Instant::now();
        let end = lock(&self.shared.clock).upto((*lock(&self.shared.stop_at)).unwrap_or(now));
        {
            let mut state = lock(&self.shared.state);
            state.end = Some(end);
            state.stopped = reason;
        }
        let Self {
            mux,
            capture,
            _platform,
            ..
        } = self;
        drop(capture);
        // Even after a failed write, try to close what is there.
        let finished = mux.finish();
        result
            .and(finished)
            .map_err(|e| format!("The recording is incomplete: {}", e.message()))
    }

    fn write_picture(&mut self) -> windows::core::Result<()> {
        let at = |n: u64| (n * 10_000_000 / self.fps) as i64;
        let time = at(self.pictures);
        self.mux.wait_for_encoder(self.fps * 2);
        self.mux
            .video(&self.nv12, time, at(self.pictures + 1) - time)?;
        self.pictures += 1;
        Ok(())
    }

    /// Repeats the last picture until `count` are written: the file keeps a constant rate.
    fn repeat_until(&mut self, count: u64) -> windows::core::Result<()> {
        while self.pictures < count {
            self.write_picture()?;
        }
        Ok(())
    }

    fn slot(&self, time: Duration) -> u64 {
        ((time.as_nanos() * u128::from(self.fps) + 500_000_000) / 1_000_000_000) as u64
    }

    fn picture(&mut self, frame: Frame) -> windows::core::Result<()> {
        let Some(time) = lock(&self.shared.clock).media(frame.at) else {
            return Ok(());
        };
        let slot = self.slot(time);
        if slot < self.pictures {
            return Ok(()); // faster than the file's rate
        }
        // The first frame also covers the start of the file; later gaps repeat the one before.
        if self.pictures > 0 {
            self.repeat_until(slot)?;
        }
        pixels::rgba_to_nv12(&frame.rgba, self.width, self.height, &mut self.nv12);
        lock(&self.shared.spare).push(frame.rgba);
        while self.pictures <= slot {
            self.write_picture()?;
        }
        Ok(())
    }

    fn catch_up(&mut self) -> windows::core::Result<()> {
        let now = lock(&self.shared.clock).upto(Instant::now());
        self.repeat_until(self.slot(now.saturating_sub(PATIENCE)))
    }

    fn silence_until(&mut self, position: u64) -> windows::core::Result<()> {
        let quiet = [0i16; 480 * AUDIO_CHANNELS as usize];
        while self.sound < position {
            let n = (position - self.sound).min(480);
            self.mux.audio(
                &quiet[..(n * u64::from(AUDIO_CHANNELS)) as usize],
                self.sound,
            )?;
            self.sound += n;
        }
        Ok(())
    }

    fn hear(&mut self) -> windows::core::Result<()> {
        let Some(capture) = &mut self.capture else {
            return Ok(());
        };
        if capture.thread.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(Ok(Err(_))) = capture.thread.take().map(JoinHandle::join)
        {
            lock(&self.shared.state).sound = Sound::Lost;
        }
        // Nothing heard after Stop belongs to the take, however long the encoder needs to finish.
        let until = lock(&self.shared.stop_at).unwrap_or_else(Instant::now);
        let packets: Vec<_> = capture
            .packets
            .try_iter()
            .filter(|(at, _)| *at < until)
            .collect();
        for (at, samples) in packets {
            let Some(time) = lock(&self.shared.clock).media(at) else {
                continue;
            };
            self.sample(frames_at(time), &samples)?;
        }
        // A silent or vanished microphone must not hold the picture back.
        let now = lock(&self.shared.clock).upto(until);
        self.silence_until(frames_at(now.saturating_sub(SOUND_PATIENCE)) as u64)
    }

    fn sample(&mut self, position: i64, samples: &[i16]) -> windows::core::Result<()> {
        let channels = AUDIO_CHANNELS as usize;
        let p = place(self.sound, position, samples.len() / channels);
        self.silence_until(self.sound + p.silence)?;
        let kept = &samples[p.skip * channels..];
        if kept.is_empty() {
            return Ok(());
        }
        if p.stretch {
            self.mux.audio(&kept[..channels], self.sound)?;
            self.sound += 1;
        }
        self.mux.audio(kept, self.sound)?;
        self.sound += (kept.len() / channels) as u64;
        Ok(())
    }

    /// Brings picture and sound up to the moment Stop was pressed.
    fn close_at(&mut self, at: Instant) -> windows::core::Result<()> {
        self.hear()?;
        let end = lock(&self.shared.clock).upto(at);
        self.repeat_until(self.slot(end))?;
        if self.capture.is_some() {
            self.silence_until(frames_at(end) as u64)?;
        }
        Ok(())
    }
}

const _: () = assert!(AUDIO_RATE == 48_000);
