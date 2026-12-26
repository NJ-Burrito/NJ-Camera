//! Installs and feeds "NJ-Camera".
//!
//! By default it is a DirectShow filter (`vcam-dshow`): one entry that any number
//! of programs read at once, on Windows 10 and 11. The Windows 11 (Media
//! Foundation) camera is an opt-in for programs that do not read DirectShow.
//!
//! ```ignore
//! let mut camera = vcam_host::Camera::start(Format::new(1280, 720, 30))?;
//! camera.set_fit(Fit::Letterbox);
//! camera.push_rgba(&frame)?; // width * height * 4 bytes, once per frame
//! // Only for programs that read Media Foundation alone:
//! camera.set_windows_camera(true)?;
//! ```
#![cfg(windows)]

mod filter;

pub use filter::{install_filter, install_filter_trial, uninstall_filter_trial};

/// Whether the DirectShow filter, the default camera, is registered.
pub fn is_filter_installed() -> bool {
    filter::is_installed()
}

pub use vcam_source::{Fit, Format};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use vcam_source::{CLSID_STRING, FORMAT_ATTRIBUTES, convert, shared};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Memory::*;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_core::{GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, Ref, implement, s, w};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

pub const NAME: &str = "NJ-Camera";
/// The name until 0.8: an earlier camera may still be on the PC under it.
pub const OLD_NAME: &str = "Open Camera";
/// Windows gives each camera to one ordinary app at a time, so several apps need
/// several cameras. All of them show the same frames.
pub const MAX_CAMERAS: usize = 3;
const DLL: &str = "vcam_source.dll";
/// Where each camera's last applied format is remembered.
const SETTINGS: &str = r"Software\NJ-Camera";
const OLD_SETTINGS: &str = r"Software\Open Camera";

/// "NJ-Camera", "NJ-Camera 2", ... for `index` 0, 1, ...
pub fn camera_name(index: usize) -> String {
    match index {
        0 => NAME.to_string(),
        n => format!("{NAME} {}", n + 1),
    }
}

/// Windows itself appends the suffix to the name of every virtual camera.
pub fn listed_name(index: usize) -> String {
    format!("{} (Windows Virtual Camera)", camera_name(index))
}

fn class_key() -> String {
    format!(r"SOFTWARE\Classes\CLSID\{CLSID_STRING}")
}

fn folder() -> Result<PathBuf, String> {
    let files = std::env::var_os("ProgramW6432").ok_or("ProgramW6432 is not set")?;
    Ok(PathBuf::from(files).join(NAME))
}

/// Clears the folder an earlier version was installed in, once nothing is registered there.
/// A file some program still has loaded stays; it does no harm.
pub fn remove_old_folder() {
    let _ = CURRENT_USER.remove_tree(OLD_SETTINGS);
    let Some(files) = std::env::var_os("ProgramW6432") else {
        return;
    };
    let old = PathBuf::from(files).join(OLD_NAME);
    for file in filter::FILES.iter().chain([&DLL]) {
        let _ = std::fs::remove_file(old.join(file));
    }
    let _ = std::fs::remove_dir(old);
}

fn context(what: &str) -> impl FnOnce(windows_core::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// Runs `f` on its own MTA thread with Media Foundation up, so that the caller's
/// apartment (a UI thread is STA) does not matter.
fn media<T: Send>(f: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                // SAFETY: paired initialisation on a thread we own.
                unsafe {
                    CoInitializeEx(None, COINIT_MULTITHREADED)
                        .ok()
                        .map_err(context("COM"))?;
                    let result = MFStartup(MF_VERSION, MFSTARTUP_FULL)
                        .map_err(context("Media Foundation"))
                        .and_then(|()| {
                            let result = f();
                            let _ = MFShutdown();
                            result
                        });
                    CoUninitialize();
                    result
                }
            })
            .join()
            .map_err(|_| "the Media Foundation thread panicked".to_string())?
    })
}

/// `MFCreateVirtualCamera` is looked up at run time: it does not exist on
/// Windows 10, where a static import would stop the app from starting.
type Create = unsafe extern "system" fn(
    i32,
    i32,
    i32,
    PCWSTR,
    PCWSTR,
    *const GUID,
    u32,
    *mut *mut core::ffi::c_void,
) -> HRESULT;

fn create_function() -> Option<Create> {
    // SAFETY: a system DLL from System32; the signature is the documented one.
    unsafe {
        let library =
            LoadLibraryExW(w!("mfsensorgroup.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let address = GetProcAddress(library, s!("MFCreateVirtualCamera"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Create,
        >(address))
    }
}

/// A handle to one of our cameras (software source, system lifetime, this user).
/// Call inside `media`.
fn virtual_camera(index: usize) -> Result<IMFVirtualCamera, String> {
    let create = create_function().ok_or("this needs Windows 11")?;
    let name = HSTRING::from(camera_name(index));
    let source = HSTRING::from(CLSID_STRING);
    let mut raw = std::ptr::null_mut();
    // SAFETY: documented arguments; a successful call returns an owned interface.
    unsafe {
        create(
            0,
            1,
            0,
            PCWSTR(name.as_ptr()),
            PCWSTR(source.as_ptr()),
            std::ptr::null(),
            0,
            &mut raw,
        )
        .ok()
        .map_err(context("MFCreateVirtualCamera"))?;
        Ok(IMFVirtualCamera::from_raw(raw))
    }
}

/// Names of the video capture devices Windows lists.
fn devices() -> Result<Vec<String>, String> {
    // SAFETY: the returned array and strings are owned by us and freed once.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1).map_err(context("attributes"))?;
        let attributes = attributes.ok_or("no attributes")?;
        attributes
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .map_err(context("attributes"))?;
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&attributes, &mut list, &mut count).map_err(context("enumeration"))?;
        let mut names = Vec::new();
        for i in 0..count as usize {
            if let Some(device) = std::ptr::read(list.add(i)) {
                let (mut text, mut length) = (PWSTR::null(), 0);
                if device
                    .GetAllocatedString(
                        &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                        &mut text,
                        &mut length,
                    )
                    .is_ok()
                {
                    names.push(text.to_string().unwrap_or_default());
                    CoTaskMemFree(Some(text.0.cast()));
                }
            }
        }
        CoTaskMemFree(Some(list.cast()));
        Ok(names)
    }
}

fn is_ours(name: &str, index: usize) -> bool {
    name == camera_name(index) || name == listed_name(index)
}

fn is_listed(index: usize) -> Result<bool, String> {
    Ok(devices()?.iter().any(|n| is_ours(n, index)))
}

fn remembered(index: usize) -> Option<String> {
    let key = CURRENT_USER.open(SETTINGS).ok()?;
    key.get_string(format!("Format{index}")).ok()
}

/// Call inside `media`.
fn start_one(index: usize, format: Format) -> Result<(), String> {
    let wanted = format!("{}x{}@{}", format.width, format.height, format.fps);
    // A format change needs the camera to be recreated.
    if is_listed(index)? {
        if remembered(index).as_deref() == Some(&wanted) {
            return Ok(());
        }
        stop_one(index)?;
    }
    let camera = virtual_camera(index)?;
    let values = [format.width, format.height, format.fps];
    // SAFETY: setting attributes and starting our own camera.
    unsafe {
        for (key, value) in FORMAT_ATTRIBUTES.iter().zip(values) {
            camera.SetUINT32(key, value).map_err(context("format"))?;
        }
        camera.Start(None).map_err(context("starting the camera"))?;
        camera.Shutdown().map_err(context("closing the handle"))?;
    }
    CURRENT_USER
        .create(SETTINGS)
        .and_then(|k| k.set_string(format!("Format{index}"), &wanted))
        .map_err(context("remembering the format"))
}

/// Call inside `media`.
fn stop_one(index: usize) -> Result<(), String> {
    let camera = virtual_camera(index)?;
    // Ask for removal whatever the enumeration says: a camera left behind would
    // outlive its registration.
    // SAFETY: our own camera.
    let removed = unsafe { camera.Remove() };
    // SAFETY: as above.
    let _ = unsafe { camera.Shutdown() };
    match removed {
        Err(e) if is_listed(index)? => Err(format!("removing {}: {e}", camera_name(index))),
        _ => Ok(()),
    }
}

/// Call inside `media`: the cameras from `first` on get these formats, the rest go.
fn apply(first: usize, formats: &[Format]) -> Result<(), String> {
    if first + formats.len() > MAX_CAMERAS {
        return Err(format!("at most {MAX_CAMERAS} cameras"));
    }
    if let Some(bad) = formats.iter().find(|f| !f.is_valid()) {
        return Err(format!("unsupported format {bad:?}"));
    }
    // Windows 10 has no such cameras, so there is nothing to remove there.
    if formats.is_empty() && create_function().is_none() {
        return Ok(());
    }
    if !formats.is_empty() && !windows_camera_installed() {
        return Err("NJ-Camera is not installed (run `vcam install` as administrator)".into());
    }
    for index in first..MAX_CAMERAS {
        match formats.get(index - first) {
            Some(&format) => start_one(index, format)?,
            None => stop_one(index)?,
        }
    }
    Ok(())
}

/// Shows exactly one camera per format ("NJ-Camera", "NJ-Camera 2", ...),
/// each offering its format first. They stay until `stop`, also after this
/// process ends.
pub fn start(formats: &[Format]) -> Result<(), String> {
    media(|| apply(0, formats))
}

/// Removes every camera. Does nothing when there is none.
pub fn stop() -> Result<(), String> {
    start(&[])
}

#[implement(IMFSensorActivitiesReportCallback)]
struct Watch(Sender<(String, u32)>);

impl IMFSensorActivitiesReportCallback_Impl for Watch_Impl {
    fn OnActivitiesReport(
        &self,
        reports: Ref<IMFSensorActivitiesReport>,
    ) -> windows_core::Result<()> {
        let reports = reports.ok()?;
        // SAFETY: walking the report within the counts it gives.
        unsafe {
            for i in 0..reports.GetCount()? {
                let device = reports.GetActivityReport(i)?;
                let (mut name, mut length) = ([0u16; 256], 0);
                device.GetFriendlyName(&mut name, &mut length)?;
                let name: Vec<u16> = name.iter().copied().take_while(|&c| c != 0).collect();
                for j in 0..device.GetProcessCount()? {
                    let process = device.GetProcessActivity(j)?;
                    if process.GetStreamingState()?.as_bool() {
                        let camera = String::from_utf16_lossy(&name);
                        // Nobody listens after the window in `cameras_in_use`.
                        let _ = self.0.send((camera, process.GetProcessId()?));
                    }
                }
            }
        }
        Ok(())
    }
}

fn program(pid: u32) -> String {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer and its length belong together; the handle is closed.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let named = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            );
            let _ = CloseHandle(process);
            if named.is_ok() {
                let full = String::from_utf16_lossy(&path[..length as usize]);
                return full.rsplit('\\').next().unwrap_or_default().to_string();
            }
        }
    }
    "unknown program".into()
}

/// "program (pid) on camera" for every app streaming from any camera right now, as
/// reported by Media Foundation's sensor activity monitor, and "program (pid) reading
/// NJ-Camera" for every app taking pictures from the DirectShow filter.
pub fn cameras_in_use() -> Result<Vec<String>, String> {
    used_by(filter::readers)
}

/// Whether the program `pid`, reading the DirectShow filter, can be given the still picture
/// on its own ([`Camera::set_blocked`]): `Some(false)` with an earlier filter, `None` when it
/// cannot be checked.
pub fn filter_takes_stills(pid: u32) -> Option<bool> {
    filter::takes_stills(pid)
}

/// The programs that have the DirectShow filter loaded, reading it or not.
pub fn filter_loaded_by() -> Result<Vec<String>, String> {
    filter::holders()
}

fn used_by(directshow: fn() -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    media(|| {
        let (send, reports) = channel();
        let callback: IMFSensorActivitiesReportCallback = Watch(send).into();
        // SAFETY: the monitor is started and stopped here.
        unsafe {
            let monitor =
                MFCreateSensorActivityMonitor(&callback).map_err(context("camera monitor"))?;
            monitor.Start().map_err(context("camera monitor"))?;
            // The current state arrives shortly after the start.
            std::thread::sleep(Duration::from_secs(2));
            monitor.Stop().map_err(context("camera monitor"))?;
        }
        let mut apps: BTreeSet<String> = reports
            .try_iter()
            .map(|(camera, pid)| format!("{} (pid {pid}) on {camera}", program(pid)))
            .collect();
        // DirectShow readers are not cameras to the monitor.
        apps.extend(directshow()?);
        Ok(apps.into_iter().collect())
    })
}

/// Installing and removing can restart the Frame Server, so neither runs while
/// any app has a camera open.
fn refuse_if_in_use() -> Result<(), String> {
    // A program that merely has the filter loaded stands in the way too.
    let apps = used_by(filter::holders)?;
    if apps.is_empty() {
        return Ok(());
    }
    Err(format!(
        "a camera is in use by {}; close it and run this again",
        apps.join(", ")
    ))
}

pub fn is_installed() -> bool {
    filter::is_installed() || windows_camera_installed()
}

fn windows_camera_installed() -> bool {
    LOCAL_MACHINE.open(class_key()).is_ok() && folder().is_ok_and(|f| f.join(DLL).is_file())
}

/// The filter runs on any Windows; the Media Foundation camera needs Windows 11.
pub fn is_available() -> bool {
    filter::is_installed() || (create_function().is_some() && windows_camera_installed())
}

#[derive(Debug)]
pub struct Status {
    pub installed: bool,
    /// Whether the DirectShow filter is registered.
    pub filter: bool,
    /// Which of our cameras Windows lists, by name.
    pub cameras: Vec<String>,
    pub devices: Vec<String>,
}

pub fn status() -> Result<Status, String> {
    let devices = media(devices)?;
    Ok(Status {
        installed: is_installed(),
        filter: filter::is_installed(),
        cameras: (0..MAX_CAMERAS)
            .filter(|&i| devices.iter().any(|n| is_ours(n, i)))
            .map(camera_name)
            .collect(),
        devices,
    })
}

/// Stops the Frame Server services, which keep our DLL loaded. They start again
/// on the next camera use. Cameras in use by any app are interrupted.
fn unload() {
    for service in ["FrameServerMonitor", "FrameServer"] {
        // Failure shows up in the file operation that follows.
        let _ = std::process::Command::new("net")
            .args(["stop", service, "/y"])
            .output();
    }
}

/// Retries `f` once after unloading the DLL from the Frame Server.
fn unlocked(f: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    f().or_else(|_| {
        unload();
        std::thread::sleep(Duration::from_secs(1));
        f()
    })
}

/// Copies `dll` to %ProgramFiles%\NJ-Camera and registers it. Needs administrator.
pub fn install(dll: &Path) -> Result<(), String> {
    refuse_if_in_use()?;
    let folder = folder()?;
    let target = folder.join(DLL);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    unlocked(|| std::fs::copy(dll, &target).map(drop))
        .map_err(|e| format!("copying {}: {e}", dll.display()))?;
    let registered = LOCAL_MACHINE
        .create(format!(r"{}\InprocServer32", class_key()))
        .and_then(|key| {
            key.set_hstring("", &HSTRING::from(target.as_os_str()))?;
            key.set_string("ThreadingModel", "Both")
        });
    if let Err(e) = registered {
        let _ = uninstall();
        return Err(format!("registering: {e}"));
    }
    Ok(())
}

/// Removes the cameras, the registration, the DLL and the folder if then empty.
pub fn uninstall() -> Result<(), String> {
    refuse_if_in_use()?;
    filter::uninstall()?;
    if LOCAL_MACHINE.open(class_key()).is_ok() {
        // Fail before anything is removed when not run as administrator.
        LOCAL_MACHINE
            .options()
            .read()
            .write()
            .open(class_key())
            .map_err(context("this needs administrator"))?;
        stop()?;
        LOCAL_MACHINE
            .remove_tree(class_key())
            .map_err(context("removing the registration"))?;
    }
    let _ = CURRENT_USER.remove_tree(SETTINGS);
    remove_old_folder();
    let folder = folder()?;
    let target = folder.join(DLL);
    if target.exists() {
        unlocked(|| std::fs::remove_file(&target))
            .map_err(|e| format!("removing {}: {e}", target.display()))?;
    }
    if folder.exists() && std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_none()) {
        std::fs::remove_dir(&folder).map_err(|e| format!("removing {}: {e}", folder.display()))?;
    }
    Ok(())
}

/// A named section and its mapped view.
struct Section {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    region: shared::Region,
}

impl Section {
    /// Maps the whole length, which fails for a smaller section of that name.
    fn map(handle: HANDLE) -> Option<Self> {
        let access = FILE_MAP_READ | FILE_MAP_WRITE;
        // SAFETY: our handle; `Region` gets exactly the mapped length.
        unsafe {
            let view = MapViewOfFile(handle, access, 0, 0, shared::MAPPING_LEN);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return None;
            }
            let region = shared::Region::new(view.Value.cast());
            Some(Self {
                handle,
                view,
                region,
            })
        }
    }

    fn open(name: &str) -> Option<Self> {
        let access = (FILE_MAP_READ | FILE_MAP_WRITE).0;
        // SAFETY: opening by name.
        let handle = unsafe { OpenFileMappingW(access, false, &HSTRING::from(name)) };
        Self::map(handle.ok()?)
    }

    /// The filter's section: opened when readers still hold it, else created.
    fn filter() -> Result<Self, String> {
        if let Some(open) = Self::open(shared::FILTER_MAPPING_NAME) {
            return Ok(open);
        }
        // SAFETY: a fixed security description, freed after use.
        let handle = unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(shared::FILTER_MAPPING_SDDL),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .map_err(context("frame section"))?;
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&security),
                PAGE_READWRITE,
                0,
                shared::MAPPING_LEN as u32,
                &HSTRING::from(shared::FILTER_MAPPING_NAME),
            );
            LocalFree(Some(HLOCAL(descriptor.0)));
            handle.map_err(context("frame section"))?
        };
        Self::map(handle).ok_or_else(|| "could not map the frame section".into())
    }
}

impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: ours, released once.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

/// A named mutex held for the life of a `Camera`: one writer per section.
struct Lock(HANDLE);

impl Lock {
    fn take(name: PCWSTR) -> Result<Self, String> {
        // SAFETY: a mutex in this session.
        let handle = unsafe { CreateMutexW(None, false, name) }.map_err(context("feeder lock"))?;
        let lock = Self(handle);
        // SAFETY: read right after the call above.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Err("another program is already feeding NJ-Camera".into());
        }
        Ok(lock)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: our handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The app's end of the camera: feeds frames of one size to whoever is reading.
pub struct Camera {
    format: Format,
    fit: Fit,
    filter: Section,
    /// Present when the Windows 11 camera may be on.
    windows: Option<Lock>,
    windows_section: Option<Section>,
    next_try: Instant,
    _lock: Lock,
}

impl Camera {
    /// Takes the feeder role. `format` is the size of every frame given to
    /// `push_rgba` and the first one DirectShow readers are offered. Feeds the
    /// Windows 11 camera too when it is already on. It turns that one on only
    /// when the filter is not installed, so that there is always a camera.
    pub fn start(format: Format) -> Result<Self, String> {
        let mut camera = Self::start_filter_only(format)?;
        camera.windows = Some(Lock::take(w!("Local\\OpenCameraFeeder"))?);
        if create_function().is_none() || !media(|| is_listed(0))? {
            camera.windows_section = None;
        }
        if !filter::is_installed() {
            camera.set_windows_camera(true)?;
        }
        Ok(camera)
    }

    /// Like `start`, without ever touching the Windows 11 cameras.
    pub fn start_filter_only(format: Format) -> Result<Self, String> {
        if !format.is_valid() {
            return Err(format!("unsupported format {format:?}"));
        }
        if !is_installed() {
            return Err("NJ-Camera is not installed".into());
        }
        let lock = Lock::take(w!("Local\\OpenCameraFilterFeeder"))?;
        Ok(Self {
            format,
            fit: Fit::default(),
            filter: Section::filter()?,
            windows: None,
            windows_section: None,
            next_try: Instant::now(),
            _lock: lock,
        })
    }

    /// Turns the Windows 11 camera "NJ-Camera" on or off, for programs that read
    /// Media Foundation only. It is a second entry in lists that show both kinds.
    pub fn set_windows_camera(&mut self, on: bool) -> Result<(), String> {
        if on && self.windows.is_none() {
            self.windows = Some(Lock::take(w!("Local\\OpenCameraFeeder"))?);
        }
        let format = self.format;
        media(|| {
            if on {
                if !windows_camera_installed() {
                    return Err("the Windows camera is not installed".into());
                }
                start_one(0, format)
            } else if create_function().is_some() {
                stop_one(0)
            } else {
                Ok(())
            }
        })
    }

    /// Takes effect on the next frame, for every reader.
    pub fn set_fit(&mut self, fit: Fit) {
        self.fit = fit;
    }

    /// These processes get the still picture from the DirectShow filter; everybody else the
    /// frames. Call before each [`Self::push_rgba`]: it is a few stores.
    pub fn set_blocked(&mut self, pids: &[u32]) {
        self.filter.region.set_blocked(pids);
    }

    /// Publishes one RGBA frame of the size given to `start`. Does not allocate.
    pub fn push_rgba(&mut self, rgba: &[u8]) -> Result<(), String> {
        let (w, h) = (self.format.width as usize, self.format.height as usize);
        if rgba.len() != w * h * 4 {
            return Err(format!("expected {} bytes of RGBA", w * h * 4));
        }
        self.open_windows();
        let windows = self.windows_section.as_ref().map(|s| s.region);
        for region in [Some(self.filter.region), windows].into_iter().flatten() {
            region.set_fit(self.fit);
        }
        // SAFETY: no preconditions.
        let now = unsafe { GetTickCount64() };
        let format = self.format;
        self.filter.region.write(format, now, |nv12| {
            convert::rgba_to_nv12(rgba, w, h, nv12);
            if let Some(windows) = windows {
                windows.write(format, now, |copy| copy.copy_from_slice(nv12));
            }
        });
        Ok(())
    }

    /// The Windows camera's section exists once a reader has made the Frame
    /// Server create it.
    fn open_windows(&mut self) {
        if self.windows.is_none()
            || self.windows_section.is_some()
            || Instant::now() < self.next_try
        {
            return;
        }
        self.next_try = Instant::now() + Duration::from_millis(250);
        self.windows_section = Section::open(shared::MAPPING_NAME);
    }

    /// The additional cameras the user turned on: "NJ-Camera 2" and 3, each with
    /// its own format, all fed by `push_rgba`. An empty slice removes them.
    pub fn set_extra(&mut self, formats: &[Format]) -> Result<(), String> {
        if !formats.is_empty() && self.windows.is_none() {
            self.windows = Some(Lock::take(w!("Local\\OpenCameraFeeder"))?);
        }
        if create_function().is_none() && formats.is_empty() {
            return Ok(());
        }
        media(|| apply(1, formats))
    }
}
