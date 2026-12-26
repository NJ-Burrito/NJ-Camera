//! Where the finished picture goes: "NJ-Camera" (`vcam-host`), one camera that every program
//! reads at once, and OBS's camera for a PC that has not installed it.

use crate::engine::PerApp;
use nj_camera_effect_core::RgbFrame;
use serde::{Deserialize, Serialize};

/// One camera's size and speed (`vcam_host::Format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// The most pixels `vcam-host` accepts.
const MAX_PIXELS: u32 = 1920 * 1920;

impl Format {
    /// The nearest format the camera accepts: even sides of 64 to 4096, the shape kept.
    pub fn fitted(width: u32, height: u32, fps: u32) -> Self {
        let (w, h) = (width.max(1) as f32, height.max(1) as f32);
        let k = (4096.0 / w)
            .min(4096.0 / h)
            .min((MAX_PIXELS as f32 / (w * h)).sqrt())
            .min(1.0);
        let side = |v: f32| (((v * k) as u32) & !1).clamp(64, 4096);
        Self {
            width: side(w),
            height: side(h),
            fps: fps.clamp(1, 120),
        }
    }
}

/// What happens to a picture whose shape differs from a camera's (`vcam_host::Fit`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum Fit {
    #[default]
    Fill,
    Letterbox,
}

/// A program taking pictures from our camera, or holding it ready to.
#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    pub name: String,
    pub pid: u32,
    pub control: PerApp,
}

pub type InUse = fn() -> Result<Vec<Reader>, String>;

/// Each program's name once, in order.
pub fn names(readers: &[Reader]) -> Vec<String> {
    let mut names: Vec<String> = readers.iter().map(|r| r.name.clone()).collect();
    names.sort();
    names.dedup();
    names
}

pub trait Output: Send {
    fn is_installed(&self) -> bool {
        true
    }
    /// Installed, on a Windows that can run it.
    fn is_available(&self) -> bool {
        self.is_installed()
    }
    /// The camera every program shares is not installed yet.
    fn needs_filter(&self) -> bool {
        false
    }
    /// Sends into OBS's camera, not one called "NJ-Camera".
    fn is_obs(&self) -> bool {
        false
    }
    /// The camera of an earlier version is installed, so this is an update.
    fn old_camera(&self) -> bool {
        false
    }
    /// The second entry for programs that read Windows' own kind of camera.
    fn set_windows_camera(&mut self, _on: bool) -> Result<(), String> {
        Ok(())
    }
    /// Asks Windows for administrator permission and installs the camera.
    fn install(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// `Camera::start`: `format` is the size of every frame given to `push_rgba`.
    fn start(&mut self, format: Format) -> Result<(), String>;
    fn set_fit(&mut self, _fit: Fit) {}
    fn push_rgba(&mut self, rgba: &[u8]) -> Result<(), String>;
    /// Removes every camera this run started.
    fn stop(&mut self);
    fn running(&self) -> bool;
    /// Who is reading. The real call takes two seconds, so it is handed over to be run on
    /// a thread of its own.
    fn cameras_in_use(&self) -> Option<InUse> {
        None
    }
    /// Who has the camera loaded, reading or not. Quick: asked often while a program is
    /// being kept on the still, to catch it when it starts again.
    fn loaded_by(&self) -> Option<InUse> {
        None
    }
    /// These processes get the still picture; everybody else what `push_rgba` gives.
    fn set_blocked(&mut self, _pids: &[u32]) {}
}

/// OBS Virtual Camera, as version 0.5 did it. One camera only.
#[derive(Default)]
pub struct ObsOutput(Option<(crate::camera_output::CameraOutput, Format)>);

impl Output for ObsOutput {
    fn is_obs(&self) -> bool {
        true
    }
    fn start(&mut self, format: Format) -> Result<(), String> {
        self.0 = None;
        let camera =
            crate::camera_output::CameraOutput::start(format.width, format.height, format.fps)?;
        self.0 = Some((camera, format));
        Ok(())
    }
    fn needs_filter(&self) -> bool {
        !vcam_host::is_filter_installed()
    }
    fn old_camera(&self) -> bool {
        vcam_host::is_installed()
    }
    fn install(&mut self) -> Result<(), String> {
        install_after_asking()
    }
    fn push_rgba(&mut self, rgba: &[u8]) -> Result<(), String> {
        let Some((camera, format)) = &mut self.0 else {
            return Ok(());
        };
        let pixels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        camera.send(&RgbFrame {
            width: format.width,
            height: format.height,
            pixels,
        })
    }
    fn stop(&mut self) {
        self.0 = None;
    }
    fn running(&self) -> bool {
        self.0.is_some()
    }
}

/// The camera files carried inside the program (empty in a build made without them).
#[cfg(windows)]
const SOURCE_DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vcam_source.dll"));
#[cfg(windows)]
const FILTER_64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vcam_dshow64.dll"));
#[cfg(windows)]
const FILTER_32: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vcam_dshow32.dll"));

/// What the elevated copy of the program is started with.
pub const INSTALL_FLAG: &str = "--install-camera";

/// Runs as administrator. The files are written straight into Program Files, which only
/// administrators can change, so nothing can swap one between writing and installing.
#[cfg(windows)]
pub fn install_carried_camera() -> Result<(), String> {
    if [SOURCE_DLL, FILTER_64, FILTER_32]
        .iter()
        .any(|d| d.is_empty())
    {
        return Err("this build does not carry the camera".into());
    }
    let files = std::env::var_os("ProgramW6432").ok_or("ProgramW6432 is not set")?;
    let folder = std::path::PathBuf::from(files).join(vcam_host::NAME);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let staged =
        ["vcam_dshow64.new", "vcam_dshow32.new", "vcam_source.new"].map(|n| folder.join(n));
    for (path, bytes) in staged.iter().zip([FILTER_64, FILTER_32, SOURCE_DLL]) {
        std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    }
    let result = vcam_host::install_filter(&staged[0], &staged[1]);
    // Windows' own kind of camera is an extra, off until asked for: not being able to put it
    // in (a camera is in use) does not undo the camera every program shares.
    if result.is_ok() {
        match vcam_host::install(&staged[2]) {
            Ok(()) => vcam_host::remove_old_folder(),
            Err(e) => eprintln!("The Windows camera was not installed: {e}"),
        }
    }
    for path in &staged {
        let _ = std::fs::remove_file(path);
    }
    result
}

#[cfg(windows)]
fn install_after_asking() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    if FILTER_64.is_empty() {
        return Err("this build does not carry the camera; build vcam-dshow first".into());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let me = me.display().to_string().replace('\'', "''");
    // Windows asks the person; the elevated copy of this program does the work.
    // Its own result too: an update refused because a program holds the camera leaves the
    // earlier one in place, which "installed" alone would not show.
    let command = format!(
        "exit (Start-Process -FilePath '{me}' -ArgumentList {INSTALL_FLAG} -Verb RunAs -Wait -PassThru).ExitCode"
    );
    let done = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &command])
        .creation_flags(NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if !done.success() || !vcam_host::is_filter_installed() {
        return Err("Windows did not finish. Close every app that uses the camera".into());
    }
    // The earlier camera must not stay beside the new one in program lists.
    vcam_host::stop()
}

/// Our own "NJ-Camera" (`vcam-host`).
#[cfg(windows)]
#[derive(Default)]
pub struct VcamOutput(Option<vcam_host::Camera>);

// SAFETY: the camera's handles and view are used only through `&mut self`, on one thread at a
// time.
#[cfg(windows)]
unsafe impl Send for VcamOutput {}

#[cfg(windows)]
fn vcam_format(f: Format) -> vcam_host::Format {
    vcam_host::Format::new(f.width, f.height, f.fps)
}

/// The programs reading one of our cameras; the monitor also reports other cameras.
#[cfg(windows)]
fn ours_in_use() -> Result<Vec<Reader>, String> {
    Ok(readers_in(
        &vcam_host::cameras_in_use()?,
        std::process::id(),
        vcam_host::filter_takes_stills,
    ))
}

#[cfg(windows)]
fn ours_loaded() -> Result<Vec<Reader>, String> {
    // Only the number and the name are used.
    Ok(readers_in(
        &vcam_host::filter_loaded_by()?,
        std::process::id(),
        |_| None,
    ))
}

/// The entries are "name.exe (pid N) on camera" from Media Foundation (Windows' own kind of
/// camera) and "name.exe (pid N) reading NJ-Camera" for programs taking pictures from the
/// DirectShow filter. Other cameras and this program are left out.
fn readers_in(entries: &[String], own: u32, takes: fn(u32) -> Option<bool>) -> Vec<Reader> {
    entries
        .iter()
        .filter(|entry| entry.contains(vcam_host::NAME) || entry.contains(vcam_host::OLD_NAME))
        .filter_map(|entry| {
            let (name, rest) = entry.split_once(" (pid ")?;
            let (pid, how) = rest.split_once(')')?;
            let pid: u32 = pid.parse().ok()?;
            let name = name
                .strip_suffix(".exe")
                .or_else(|| name.strip_suffix(".EXE"))
                .unwrap_or(name);
            let control = if how.starts_with(" on ") {
                PerApp::Windows
            } else {
                match takes(pid) {
                    Some(true) => PerApp::Yes,
                    Some(false) => PerApp::Update,
                    None => PerApp::Unknown,
                }
            };
            (pid != own).then(|| Reader {
                name: name.to_owned(),
                pid,
                control,
            })
        })
        .collect()
}

#[cfg(windows)]
impl Output for VcamOutput {
    fn is_installed(&self) -> bool {
        vcam_host::is_installed()
    }
    fn is_available(&self) -> bool {
        vcam_host::is_available()
    }
    fn needs_filter(&self) -> bool {
        !vcam_host::is_filter_installed()
    }
    fn old_camera(&self) -> bool {
        vcam_host::is_installed()
    }
    fn set_windows_camera(&mut self, on: bool) -> Result<(), String> {
        self.0.as_mut().map_or(Ok(()), |c| c.set_windows_camera(on))
    }
    fn install(&mut self) -> Result<(), String> {
        install_after_asking()
    }
    fn start(&mut self, format: Format) -> Result<(), String> {
        self.stop();
        self.0 = Some(vcam_host::Camera::start(vcam_format(format))?);
        Ok(())
    }
    fn set_fit(&mut self, fit: Fit) {
        if let Some(camera) = &mut self.0 {
            camera.set_fit(match fit {
                Fit::Fill => vcam_host::Fit::Fill,
                Fit::Letterbox => vcam_host::Fit::Letterbox,
            });
        }
    }
    fn push_rgba(&mut self, rgba: &[u8]) -> Result<(), String> {
        self.0.as_mut().map_or(Ok(()), |c| c.push_rgba(rgba))
    }
    /// Removes the cameras this run turned on, and only when it turned one on.
    fn stop(&mut self) {
        if self.0.take().is_some()
            && let Err(e) = vcam_host::stop()
        {
            eprintln!("Could not remove the camera: {e}");
        }
    }
    fn running(&self) -> bool {
        self.0.is_some()
    }
    fn cameras_in_use(&self) -> Option<InUse> {
        Some(ours_in_use)
    }
    fn loaded_by(&self) -> Option<InUse> {
        Some(ours_loaded)
    }
    fn set_blocked(&mut self, pids: &[u32]) {
        if let Some(camera) = &mut self.0 {
            camera.set_blocked(pids);
        }
    }
}

/// For `--demo`: takes frames and sends them nowhere.
pub struct NoOutput {
    pub installed: bool,
    /// As a PC with only the earlier camera.
    pub old_only: bool,
    /// As if Discord were reading.
    pub watched: bool,
    /// As if three programs were, one of each kind the Sources panel tells apart.
    pub busy: bool,
    running: bool,
}

impl Default for NoOutput {
    fn default() -> Self {
        Self {
            installed: true,
            old_only: false,
            watched: false,
            busy: false,
            running: false,
        }
    }
}

impl Output for NoOutput {
    fn is_installed(&self) -> bool {
        self.installed
    }
    fn needs_filter(&self) -> bool {
        !self.installed || self.old_only
    }
    fn old_camera(&self) -> bool {
        // As the real one: true of any installed camera that is our own.
        self.old_only || self.busy
    }
    fn is_obs(&self) -> bool {
        !self.installed
    }
    fn install(&mut self) -> Result<(), String> {
        self.old_only = false;
        self.installed = true;
        Ok(())
    }
    fn start(&mut self, _: Format) -> Result<(), String> {
        self.running = true;
        Ok(())
    }
    fn push_rgba(&mut self, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn stop(&mut self) {
        self.running = false;
    }
    fn running(&self) -> bool {
        self.running
    }
    fn cameras_in_use(&self) -> Option<InUse> {
        fn made_up(name: &str, pid: u32, control: PerApp) -> Reader {
            Reader {
                name: name.into(),
                pid,
                control,
            }
        }
        if self.busy {
            return Some(|| {
                Ok(vec![
                    made_up("Discord", 1, PerApp::Yes),
                    made_up("Zoom", 2, PerApp::Update),
                    made_up("WindowsCamera", 3, PerApp::Windows),
                ])
            });
        }
        self.watched
            .then_some((|| Ok(vec![made_up("Discord", 1, PerApp::Yes)])) as InUse)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_by_gives_each_program_once_and_only_ours() {
        let entries = [
            "Discord.exe (pid 7) with NJ-Camera loaded",
            "chrome.exe (pid 8) on NJ-Camera",
            "chrome.exe (pid 9) with NJ-Camera loaded",
            "zoom.exe (pid 10) on Some Other Camera",
            "NJ-Camera.exe (pid 1) with NJ-Camera loaded",
        ]
        .map(String::from);
        let readers = readers_in(&entries, 1, |pid| (pid == 7).then_some(true));
        assert_eq!(names(&readers), ["Discord", "chrome"]);
    }

    #[test]
    fn what_can_be_done_with_a_reader_follows_how_it_reads() {
        let entries = [
            "new.exe (pid 2) reading NJ-Camera",
            "old.exe (pid 3) reading NJ-Camera",
            "admin.exe (pid 4) reading NJ-Camera",
            "shared.exe (pid 5) on NJ-Camera (Windows Virtual Camera)",
            "bad.exe (pid x) reading NJ-Camera",
        ]
        .map(String::from);
        let takes = |pid| match pid {
            2 => Some(true),
            3 => Some(false),
            _ => None,
        };
        let got: Vec<_> = readers_in(&entries, 1, takes)
            .into_iter()
            .map(|r| (r.pid, r.control))
            .collect();
        assert_eq!(
            got,
            [
                (2, PerApp::Yes),
                (3, PerApp::Update),
                (4, PerApp::Unknown),
                (5, PerApp::Windows)
            ]
        );
    }

    #[test]
    fn any_size_becomes_one_the_camera_accepts() {
        let f = |w, h| {
            let f = Format::fitted(w, h, 30);
            (f.width, f.height)
        };
        assert_eq!(f(1920, 1080), (1920, 1080));
        assert_eq!(f(16, 16), (64, 64));
        let (w, h) = f(3840, 2160);
        assert!(w * h <= MAX_PIXELS && w % 2 == 0 && h % 2 == 0);
        assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.01);
        assert!(f(7680, 100).0 <= 4096);
        assert_eq!(Format::fitted(640, 480, 240).fps, 120);
    }
}
