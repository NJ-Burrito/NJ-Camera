#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(windows)]
mod camera_output;
mod corner;
mod dev;
mod engine;
mod hotkeys;
mod model;
mod output;
mod own;
mod settings;
mod shell;
mod still;
mod ui;
mod update;

use eframe::egui;
use engine::local::{Gpu, Local, Options};
use engine::{Command, Engine, Mode};
use nj_camera_effect_core::EffectPack;
use output::{NoOutput, ObsOutput, Output, VcamOutput};
use std::path::PathBuf;
use std::sync::Arc;

fn starter_pack() -> EffectPack {
    EffectPack::parse(include_str!("../assets/starter-pack.json"))
        .expect("the built-in effect pack must be valid")
}

fn folder(variable: &str, below: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(|d| PathBuf::from(d).join(below))
}

/// The person's own folder in `parent`. It was called "Open Camera" until 0.8: one kept under
/// that name is renamed once, and used where it is when it cannot be.
fn own_folder(parent: PathBuf) -> PathBuf {
    let (new, old) = (parent.join("NJ-Camera"), parent.join("Open Camera"));
    if !new.exists() && old.is_dir() && std::fs::rename(&old, &new).is_err() {
        return old;
    }
    new
}

fn main() -> eframe::Result {
    // The elevated copy started by "Install camera": install, then leave.
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some(output::INSTALL_FLAG) {
        let code = match output::install_carried_camera() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
        std::process::exit(code);
    }
    let dev = dev::Dev::from_args(std::env::args().skip(1));
    // One program at a time: a second start brings the running window forward.
    #[cfg(windows)]
    if !dev.unattended() && !first_instance(dev.demo, dev.away) {
        return Ok(());
    }
    update::clear_old();
    // Only now: an earlier version still running keeps its settings where it knows them.
    log_crashes(if dev.demo {
        folder("LOCALAPPDATA", "NJ-Camera/demo/crash.txt")
    } else {
        folder("APPDATA", "").map(|d| own_folder(d).join("crash.txt"))
    });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(if dev.demo {
            "NJ-Camera (demo)"
        } else {
            "NJ-Camera"
        })
        .with_icon(icon())
        .with_decorations(false)
        .with_inner_size(dev.size.unwrap_or([1280.0, 800.0]))
        .with_min_inner_size([960.0, 600.0]);
    if dev.unattended() || dev.measured() {
        // Developer pictures must not take the keyboard from whoever is working.
        viewport = viewport.with_active(false);
    }
    if dev.away {
        viewport = viewport
            .with_active(false)
            .with_taskbar(false)
            .with_position([-12000.0, -12000.0]);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // One frame waiting at most: each more is a window-sized buffer kept for nothing.
    options.wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    // One graphics backend, not every one Windows has: each costs memory just by being there.
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends =
            eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
        // Small blocks of video memory, asked for as they are needed, not large ones ahead.
        let describe = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut wanted = describe(adapter);
            // DirectX 12 sets aside 32 bytes for every binding that may ever be alive at
            // once: 30 MB at the usual million. The most ever alive here (24 thumbnails of
            // stacked effects) is a few thousand.
            wanted.required_limits.max_non_sampler_bindings = 1 << 16;
            eframe::wgpu::DeviceDescriptor {
                memory_hints: match std::env::var("NJ_CAMERA_BLOCKS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                {
                    Some(0u64) => eframe::wgpu::MemoryHints::MemoryUsage,
                    Some(mb) => eframe::wgpu::MemoryHints::Manual {
                        suballocated_device_memory_block_size: (mb << 20)..((mb << 20) + 1),
                    },
                    // Measured in the demo at 1080p60: blocks of this size held 25 to 40 MB
                    // less than the library's own low-memory choice, with 60 pictures a second.
                    None => eframe::wgpu::MemoryHints::Manual {
                        suballocated_device_memory_block_size: (4 << 20)..((4 << 20) + 1),
                    },
                },
                ..wanted
            }
        });
    }
    let ended = eframe::run_native(
        "NJ-Camera",
        options,
        Box::new(move |creation| Ok(Box::new(Shell::new(creation, dev)))),
    );
    update::restart();
    ended
}

/// The window program has no console, so a crash is written down where it can be read.
fn log_crashes(path: Option<PathBuf>) {
    let Some(path) = path else { return };
    let folder = path.parent().map(PathBuf::from);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if let Some(folder) = &folder {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let thread = std::thread::current();
            let _ = writeln!(
                file,
                "{}: {info}\n{}",
                thread.name().unwrap_or("worker"),
                std::backtrace::Backtrace::force_capture()
            );
        }
        before(info);
    }));
}

#[derive(Debug, PartialEq)]
enum Sends {
    Nowhere,
    OurCamera,
    /// Windows 10, or our camera is not installed: as version 0.5 did it.
    Obs,
}

/// With `--demo` nothing leaves the app unless `--camera-output` asks for it.
fn choose(demo: bool, camera_output: bool, ours: bool) -> Sends {
    match (demo, camera_output, ours) {
        (true, false, _) => Sends::Nowhere,
        (true, true, _) | (false, _, true) => Sends::OurCamera,
        (false, _, false) => Sends::Obs,
    }
}

/// The NJ icon for the window and the taskbar.
fn icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../assets/nj-camera.ico"))
        .expect("the built-in icon decodes")
        .to_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

/// Whether another copy holds the name. One run as administrator answers a normal copy with
/// "access denied" and no handle, which is as much "already running".
#[cfg(windows)]
fn taken(handle: bool, error: u32) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS};
    if handle {
        error == ERROR_ALREADY_EXISTS
    } else {
        error == ERROR_ACCESS_DENIED
    }
}

/// Holds a named mutex for the life of the process. A second start shows the first window and
/// leaves; while the first is on its way out it waits, then takes its place. `quiet` keeps a
/// developer run from taking the keyboard.
#[cfg(windows)]
fn first_instance(demo: bool, quiet: bool) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // The demo counts apart, so it never touches the person's running program.
    let (name, title) = if demo {
        (wide("Local\\OpenCameraDemo"), wide("NJ-Camera (demo)"))
    } else {
        (wide("Local\\OpenCameraApp"), wide("NJ-Camera"))
    };
    let start = std::time::Instant::now();
    loop {
        // SAFETY: plain calls with terminated strings. The handle of the first copy is left
        // open on purpose; any other is closed, so that the name goes when its owner does.
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if !taken(!handle.is_null(), GetLastError()) {
                return true;
            }
            if !handle.is_null() {
                CloseHandle(handle);
            }
            // The window may be hidden: the running program brings it back itself.
            if corner::show_running(demo, quiet) {
                return false;
            }
            // A program that is quitting has given up its icon and renamed its window.
            let window = FindWindowW(std::ptr::null(), title.as_ptr());
            if !window.is_null() {
                if !quiet {
                    if IsIconic(window) != 0 {
                        ShowWindow(window, SW_RESTORE);
                    }
                    SetForegroundWindow(window);
                }
                return false;
            }
        }
        // Still starting, or still closing.
        if start.elapsed() > std::time::Duration::from_secs(3) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(test)]
mod folder_tests {
    #[test]
    fn what_was_kept_under_the_old_name_moves_once() {
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name(format!("own-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Open Camera")).unwrap();
        std::fs::write(dir.join("Open Camera/settings.json"), "{}").unwrap();
        assert_eq!(super::own_folder(dir.clone()), dir.join("NJ-Camera"));
        assert!(dir.join("NJ-Camera/settings.json").is_file());
        // A later "Open Camera" folder is not ours to take: the new one is there.
        std::fs::create_dir_all(dir.join("Open Camera")).unwrap();
        assert_eq!(super::own_folder(dir.clone()), dir.join("NJ-Camera"));
        assert!(dir.join("Open Camera").is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(all(test, windows))]
mod instance_tests {
    use super::taken;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS};

    #[test]
    fn a_copy_run_as_administrator_counts_as_running() {
        assert!(taken(false, ERROR_ACCESS_DENIED));
        assert!(taken(true, ERROR_ALREADY_EXISTS));
        assert!(!taken(true, 0));
        // Left over from something else, with a handle of our own.
        assert!(!taken(true, ERROR_ACCESS_DENIED));
    }
}

struct Shell {
    app: ui::App,
    dev: dev::Dev,
}

impl Shell {
    fn new(creation: &eframe::CreationContext<'_>, mut dev: dev::Dev) -> Self {
        let ctx = &creation.egui_ctx;
        ui::theme::install_fonts(ctx);
        ui::theme::style(ctx);

        // With --demo nothing of the person's is read or written: not the camera, not the
        // settings in AppData, not the virtual camera.
        // The demo keeps its own settings and photos, away from the person's.
        let demo_folder = dev
            .settings
            .clone()
            .or_else(|| folder("LOCALAPPDATA", "NJ-Camera/demo"))
            .unwrap_or_default();
        let path = if dev.demo {
            // A picture run writes nothing, unless it was given a folder of its own.
            (!dev.unattended() || dev.settings.is_some()).then(|| demo_folder.join("settings.json"))
        } else {
            folder("APPDATA", "").map(|d| own_folder(d).join("settings.json"))
        };
        let photos = if dev.demo {
            demo_folder.join("photos")
        } else {
            folder("USERPROFILE", "Pictures")
                .map(own_folder)
                .unwrap_or_default()
        };
        let fresh = !path.as_ref().is_some_and(|p| p.exists());
        let (mut settings, warning) = path
            .as_deref()
            .map_or_else(Default::default, settings::load);
        if dev.demo && fresh {
            settings = dev::sample();
        }
        let videos = if dev.demo {
            demo_folder.join("videos")
        } else {
            folder("USERPROFILE", "Videos")
                .map(own_folder)
                .unwrap_or_default()
        };
        let pack = settings.pack.clone().unwrap_or_else(starter_pack);
        let ours = VcamOutput::default();
        let output: Box<dyn Output> = match choose(dev.demo, dev.camera_output, ours.is_available())
        {
            Sends::Nowhere => {
                let mut none = NoOutput::default();
                none.installed = !dev.shows("install") && !dev.shows("obs");
                none.old_only = dev.shows("update");
                none.watched = dev.shows("watched");
                none.busy = ["sources", "sources-users", "sources-update"]
                    .iter()
                    .any(|v| dev.shows(v));
                Box::new(none)
            }
            Sends::OurCamera => Box::new(ours),
            Sends::Obs => Box::<ObsOutput>::default(),
        };
        let state = creation
            .wgpu_render_state
            .as_ref()
            .expect("NJ-Camera draws with wgpu");
        let gpu = Gpu {
            device: state.device.clone(),
            queue: state.queue.clone(),
            window: Some(state.renderer.clone()),
        };
        let mut engine = Local::new(
            Options {
                demo: dev.demo,
                still: dev.shot.is_some(),
                dark: dev.dark,
                feed: dev.feed.clone(),
                gpu,
                output,
                // The demo never goes near a microphone.
                studio: match (dev.demo, dev.real_recorder) {
                    (true, false) => Arc::new(dev.recorder),
                    (demo, _) => Arc::new(engine::record::Real { listen: !demo }),
                },
                // Beside the settings, so the demo keeps its own.
                own: path
                    .as_deref()
                    .and_then(std::path::Path::parent)
                    .map(|p| p.join("own")),
                camera: settings.selected_camera.clone(),
                input: settings.other_input.clone(),
                mode: dev
                    .mode
                    .or(settings.camera_mode)
                    .map(|[width, height, fps]| Mode { width, height, fps }),
            },
            &pack,
            ctx.clone(),
        );
        if dev.demo || settings.preview_on_launch {
            engine.send(Command::Start);
        }
        let warning = match (warning, engine.skipped()) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.or(b),
        };
        let mut app = ui::App::new(Box::new(engine), settings, path, photos, warning);
        app.videos = videos;
        app.quiet = dev.away;
        let adapter = state.adapter.get_info();
        app.runs_on = (
            adapter.name,
            adapter.device_type == eframe::wgpu::DeviceType::Cpu,
        );
        // Asked once, on a first start with a person in front of it.
        app.ask = fresh && !dev.unattended() && !app.settings.asked;
        // A developer run takes no keys from the person unless it asks to.
        if !dev.unattended() && (!dev.demo || dev.hotkeys) {
            app.listen_to_hotkeys(ctx);
        }
        if !dev.unattended() && (!dev.demo || dev.corner) {
            app.start_corner(ctx, dev.demo);
        }
        dev.arrange(&mut app, ctx);
        Self { app, dev }
    }
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.app.logic(ctx);
        self.dev.act(&mut self.app, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.draw(ui);
        let picture = self.app.engine.status().frame;
        self.dev
            .after_frame(ui.ctx(), frame.info().cpu_usage, picture);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        ui::theme::NIGHT.to_normalized_gamma_f32()
    }
}

#[cfg(test)]
mod camera_format_tests {
    use super::engine::Mode;
    use super::engine::camera::{choose, mode_of};
    use nokhwa::utils::{CameraFormat, FrameFormat, Resolution};

    #[test]
    fn bundled_effect_collection_is_valid_and_categorized() {
        let pack =
            nj_camera_effect_core::EffectPack::parse(include_str!("../assets/starter-pack.json"))
                .expect("bundled effect pack must parse");
        assert_eq!(pack.effects.len(), 23); // sabotage-ok: cycle 1 point 1 drops looks that look alike
        assert_eq!(
            pack.effects
                .iter()
                .map(|effect| effect.category.as_str())
                .collect::<std::collections::HashSet<_>>()
                .len(),
            5 // sabotage-ok: every Playful look was a twin, so five categories are left
        );
    }

    #[test]
    fn auto_skips_a_high_resolution_one_fps_mode_when_realtime_modes_exist() {
        let formats = [
            CameraFormat::new_from(1920, 1080, FrameFormat::NV12, 1),
            CameraFormat::new_from(1280, 720, FrameFormat::NV12, 30),
            CameraFormat::new_from(1920, 1080, FrameFormat::NV12, 30),
        ];
        let selected = choose(&formats, None).unwrap();
        assert_eq!(selected.resolution(), Resolution::new(1920, 1080));
        assert_eq!(selected.frame_rate(), 30);
    }

    #[test]
    fn quality_setting_prefers_exact_resolution_and_its_best_frame_rate() {
        let formats = [
            CameraFormat::new_from(1280, 720, FrameFormat::NV12, 15),
            CameraFormat::new_from(1280, 720, FrameFormat::NV12, 30),
            CameraFormat::new_from(1920, 1080, FrameFormat::NV12, 30),
        ];
        let wanted = Mode {
            width: 1280,
            height: 720,
            fps: 60,
        };
        let selected = choose(&formats, Some(wanted)).unwrap();
        assert_eq!(selected.resolution(), Resolution::new(1280, 720));
        assert_eq!(selected.frame_rate(), 30);
        let slow = Mode { fps: 15, ..wanted };
        assert_eq!(mode_of(&choose(&formats, Some(slow)).unwrap()), slow);
    }
}

#[cfg(test)]
mod output_choice_tests {
    use super::{Sends, choose};

    #[test]
    fn the_demo_sends_nothing_unless_asked() {
        assert_eq!(choose(true, false, true), Sends::Nowhere);
        assert_eq!(choose(true, false, false), Sends::Nowhere);
        assert_eq!(choose(true, true, true), Sends::OurCamera);
        assert_eq!(choose(false, false, true), Sends::OurCamera);
        assert_eq!(choose(false, false, false), Sends::Obs);
    }
}
