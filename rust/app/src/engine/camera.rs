//! The physical camera, on its own thread. Never used with `--demo`.

use super::Mode;
use nj_camera_effect_core::RgbFrame;
use nokhwa::{
    Camera, FormatDecoder,
    pixel_format::RgbFormat,
    query,
    utils::{ApiBackend, CameraFormat, CameraIndex, RequestedFormat, RequestedFormatType},
};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

/// Name, index and symbolic link of each camera.
pub fn list() -> Result<Vec<(String, CameraIndex, String)>, String> {
    // Tests never look at this PC's webcams, let alone open one.
    if cfg!(test) {
        return Ok(Vec::new());
    }
    query(ApiBackend::MediaFoundation)
        .map(|all| {
            all.iter()
                .filter(|c| !is_our_own(&c.human_name()))
                .map(|c| (c.human_name(), c.index().clone(), c.misc()))
                .collect()
        })
        .map_err(|e| format!("Could not list webcams ({e}). Press F5 to try again."))
}

/// Our own output cameras are never offered as an input: the app would film itself.
fn is_our_own(name: &str) -> bool {
    name.starts_with(vcam_host::NAME) || name.starts_with(vcam_host::OLD_NAME)
}

#[derive(Default)]
pub struct Latest {
    pub frame: Option<RgbFrame>,
    pub modes: Vec<Mode>,
    pub mode: Option<Mode>,
    pub error: Option<String>,
    /// Pictures that arrived, and those replaced before they were taken.
    pub arrived: u64,
    pub dropped: u64,
}

impl Latest {
    pub fn put(&mut self, frame: RgbFrame) {
        self.arrived += 1;
        self.dropped += u64::from(self.frame.replace(frame).is_some());
    }
}

pub struct Capture {
    pub latest: Arc<Mutex<Latest>>,
    running: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

pub fn mode_of(f: &CameraFormat) -> Mode {
    Mode {
        width: f.resolution().x(),
        height: f.resolution().y(),
        fps: f.frame_rate(),
    }
}

/// The wanted mode if the camera has it, else the same size at its best speed,
/// else the largest mode that is fast enough to look alive.
pub fn choose(formats: &[CameraFormat], wanted: Option<Mode>) -> Option<CameraFormat> {
    let usable = |f: &&CameraFormat| RgbFormat::FORMATS.contains(&f.format());
    if let Some(wanted) = wanted {
        let same_size = formats.iter().filter(usable).filter(|f| {
            let m = mode_of(f);
            (m.width, m.height) == (wanted.width, wanted.height)
        });
        if let Some(found) =
            same_size.max_by_key(|f| (f.frame_rate() == wanted.fps, f.frame_rate()))
        {
            return Some(*found);
        }
    }
    let fast = formats.iter().filter(usable).any(|f| f.frame_rate() >= 24);
    formats
        .iter()
        .filter(usable)
        .filter(|f| !fast || f.frame_rate() >= 24)
        .max_by_key(|f| {
            let m = mode_of(f);
            (u64::from(m.width) * u64::from(m.height), m.fps)
        })
        .copied()
}

impl Capture {
    pub fn start(
        name: String,
        index: CameraIndex,
        wanted: Option<Mode>,
        wake: Box<dyn Fn() + Send>,
    ) -> Self {
        let latest = Arc::new(Mutex::new(Latest::default()));
        let running = Arc::new(AtomicBool::new(true));
        let (shared, keep) = (latest.clone(), running.clone());
        let thread = thread::Builder::new().name("camera".into()).spawn(move || {
            if let Err(error) = stream(index, wanted, &shared, &keep, &wake) {
                shared.lock().unwrap().error = Some(format!("{name} stopped: {error}."));
                wake();
            }
        });
        Self {
            latest,
            running,
            thread: thread.ok(),
        }
    }
    /// Pictures made by `next` at this pace: a picture file or a screen, delivered the way
    /// a webcam delivers. `name` is what an error is about.
    pub fn every(
        period: Duration,
        name: String,
        mut next: impl FnMut() -> Result<RgbFrame, String> + Send + 'static,
        wake: Box<dyn Fn() + Send>,
    ) -> Self {
        let latest = Arc::new(Mutex::new(Latest::default()));
        let running = Arc::new(AtomicBool::new(true));
        let (shared, keep) = (latest.clone(), running.clone());
        let thread = thread::Builder::new().name("input".into()).spawn(move || {
            while keep.load(Ordering::Relaxed) {
                let began = Instant::now();
                match next() {
                    Ok(frame) => shared.lock().unwrap().put(frame),
                    Err(error) => {
                        shared.lock().unwrap().error = Some(format!("{name}: {error}."));
                        wake();
                        return;
                    }
                }
                wake();
                // Woken early to end.
                thread::park_timeout(period.saturating_sub(began.elapsed()));
            }
        });
        Self {
            latest,
            running,
            thread: thread.ok(),
        }
    }

    /// A picture file, read once and sent over and over at a modest rate.
    pub fn picture(path: PathBuf, wake: Box<dyn Fn() + Send>) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut read: Option<RgbFrame> = None;
        let next = move || match &read {
            Some(frame) => Ok(frame.clone()),
            None => {
                let frame = decode(&path)?;
                read = Some(frame.clone());
                Ok(frame)
            }
        };
        Self::every(PICTURE_EVERY, name, next, wake)
    }

    pub fn screen(device: String, wake: Box<dyn Fn() + Send>) -> Self {
        let name = "The screen".to_string();
        let next = move || super::screen::grab(&device);
        Self::every(SCREEN_EVERY, name, next, wake)
    }
}

/// Well inside the second after which readers take the app for gone.
const PICTURE_EVERY: Duration = Duration::from_millis(100);
const SCREEN_EVERY: Duration = Duration::from_millis(66);

/// The picture in the file, no larger than 1920 on a side.
fn decode(path: &Path) -> Result<RgbFrame, String> {
    let picture = image::open(path).map_err(|e| format!("it could not be read ({e})"))?;
    let picture = if picture.width().max(picture.height()) > 1920 {
        picture.resize(1920, 1920, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let picture = picture.into_rgb8();
    RgbFrame::new(picture.width(), picture.height(), picture.into_raw())
        .map_err(|e| format!("{e:?}"))
}

fn stream(
    index: CameraIndex,
    wanted: Option<Mode>,
    latest: &Mutex<Latest>,
    running: &AtomicBool,
    wake: &dyn Fn(),
) -> Result<(), String> {
    let text = |e: nokhwa::NokhwaError| e.to_string();
    let first = RequestedFormat::new::<RgbFormat>(RequestedFormatType::None);
    let mut camera =
        Camera::with_backend(index, first, ApiBackend::MediaFoundation).map_err(text)?;
    let formats = camera.compatible_camera_formats().map_err(text)?;
    let format = choose(&formats, wanted).ok_or("it offers no picture format this app can read")?;
    {
        let mut shared = latest.lock().unwrap();
        for f in formats
            .iter()
            .filter(|f| RgbFormat::FORMATS.contains(&f.format()))
        {
            if !shared.modes.contains(&mode_of(f)) {
                shared.modes.push(mode_of(f));
            }
        }
        shared.mode = Some(mode_of(&format));
    }
    let exact = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Exact(format));
    camera.set_camera_requset(exact).map_err(text)?;
    camera.open_stream().map_err(text)?;
    while running.load(Ordering::Relaxed) {
        let image = camera
            .frame()
            .and_then(|f| f.decode_image::<RgbFormat>())
            .map_err(text)?;
        let frame = RgbFrame::new(image.width(), image.height(), image.into_raw())
            .map_err(|e| format!("{e:?}"))?;
        latest.lock().unwrap().put(frame);
        wake();
    }
    let _ = camera.stop_stream();
    Ok(())
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_our_own;

    #[test]
    fn our_own_cameras_are_not_inputs_but_others_are() {
        assert!(is_our_own("NJ-Camera (Windows Virtual Camera)"));
        assert!(is_our_own("NJ-Camera 3 (Windows Virtual Camera)"));
        assert!(is_our_own("Open Camera"));
        assert!(!is_our_own("Snap Camera"));
        assert!(!is_our_own("Fantech Luminous C30"));
    }
}
