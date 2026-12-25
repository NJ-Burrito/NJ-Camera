//! Developer flags, all for the demo camera: open a given view, take its picture, time frames.
//!
//! `--demo [--show main|compare|picker|frame|picture|effect|sources|sources-empty] [--size 1280x800] [--scale 1.5]
//!  [--away] [--shot file.png] [--bench 600 file.txt]
//!  [--feed folder-of-pictures]`

use crate::engine::record::StandIn;
use crate::engine::{Command, Lost};
use crate::hotkeys::{Action, combo};
use crate::model::{Control, Input, Look, Piece, Source};
use crate::settings::{Settings, Uses};
use crate::ui::{App, Panel, Picker, Tab};
use eframe::egui::{self, ViewportCommand};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

#[derive(Default)]
pub struct Dev {
    pub demo: bool,
    pub size: Option<[f32; 2]>,
    scale: Option<f32>,
    /// A folder of its own for the demo's settings, photos and videos.
    pub settings: Option<PathBuf>,
    /// Register the global hotkeys, which a developer run otherwise leaves alone.
    pub hotkeys: bool,
    /// Put the icon beside the clock, which the demo otherwise does without.
    pub corner: bool,
    /// Off every screen, never in front and not on the taskbar: the person at the PC sees
    /// nothing of the run.
    pub away: bool,
    /// Make real video files in the demo, without sound.
    pub real_recorder: bool,
    pub dark: bool,
    /// Pictures of a head for the demo to play instead of its portrait.
    pub feed: Option<PathBuf>,
    /// Where to write how many new pictures a second the engine made, without forcing any
    /// repaint as `--bench` does.
    stats: Option<PathBuf>,
    stats_from: Option<(Instant, u64)>,
    /// Where the take of `--show take` is in its script.
    take: (u8, Option<Instant>),
    /// What the demo's stand-in recorder pretends.
    pub recorder: StandIn,
    /// Seconds after the start to press Hide me, or to close; and where the times are written.
    hide_after: Option<f32>,
    close_after: Option<f32>,
    /// Seconds after the start to choose Quit.
    quit_after: Option<f32>,
    log: Option<PathBuf>,
    launched: Option<Instant>,
    /// Press Record once the engine has a camera; then pause, stop or delete as shown.
    record_after_start: bool,
    then: u8,
    /// Press Enhance shortly before the picture is taken, to catch before and after showing it.
    enhance_after_start: bool,
    /// Press Photo late enough for its words to be in the picture.
    photo_late: bool,
    /// Send the demo to the real "Open Camera", to prove the whole chain.
    pub camera_output: bool,
    /// Width, height and speed of the demo camera.
    pub mode: Option<[u32; 3]>,
    show: Option<String>,
    pub shot: Option<PathBuf>,
    /// Seconds to time for, and where to write the result.
    bench: Option<(f32, PathBuf)>,
    frames: usize,
    started: Option<Instant>,
    times: Vec<f32>,
    /// When timing began, and the engine's picture count then.
    from: Option<(Instant, u64)>,
    asked: bool,
    taken: Arc<AtomicBool>,
}

/// Made-up inputs for the Sources pictures: live, not there, ready.
fn sample_inputs() -> Vec<Input> {
    [
        ("Demo camera", Source::Webcam("Demo camera".into())),
        ("Holiday poster", Source::Picture("poster.png".into())),
        ("Screen 1", Source::Screen("Demo screen".into())),
    ]
    .map(|(name, source)| Input {
        name: name.into(),
        source,
    })
    .into()
}

/// The stack of the design pictures.
pub fn sample() -> Settings {
    let mut s = Settings {
        inputs: sample_inputs(),
        ..Settings::default()
    };
    for (id, strength) in [
        ("sunset-shore", 1.0),
        ("top-hat", 1.0),
        ("round-glasses", 1.0),
        ("golden-hour", 0.2),
    ] {
        s.stack.add(Piece {
            strength,
            ..Piece::new(id)
        });
    }
    s.framing.size = [1920, 1080];
    s.picture.set_manual(Control::Contrast, 0.15);
    s.picture.set_manual(Control::Saturation, 0.1);
    s.picture.set_manual(Control::Sharpness, 0.18);
    s
}

fn sample_looks(s: &mut Settings) {
    for (name, keep) in [("Evening", 4), ("Calls", 2), ("Hat on", 3)] {
        let mut pieces = s.stack.clone();
        pieces.0.truncate(keep);
        s.looks.push(Look {
            name: name.into(),
            pieces,
            ..Default::default()
        });
    }
}

impl Dev {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut dev = Self::default();
        let mut args = args.into_iter();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--demo" => dev.demo = true,
                "--show" => dev.show = args.next(),
                "--scale" => dev.scale = args.next().and_then(|v| v.parse().ok()),
                "--size" => {
                    dev.size = args.next().and_then(|v| {
                        let (w, h) = v.split_once('x')?;
                        Some([w.parse().ok()?, h.parse().ok()?])
                    });
                }
                "--camera-output" => dev.camera_output = true,
                "--settings" => dev.settings = args.next().map(PathBuf::from),
                "--hotkeys" => dev.hotkeys = true,
                "--corner" => dev.corner = true,
                "--away" => dev.away = true,
                "--dark" => dev.dark = true,
                "--feed" => dev.feed = args.next().map(PathBuf::from),
                "--recorder" => {
                    let which = args.next();
                    dev.real_recorder = which.as_deref() == Some("real");
                    dev.recorder = match which.as_deref() {
                        Some("no-microphone") => StandIn::NoMicrophone,
                        Some("blocked") => StandIn::Blocked,
                        Some("lost") => StandIn::Lost,
                        Some("disk-full") => StandIn::DiskFull,
                        _ => StandIn::Usual,
                    };
                }
                "--hide-after" => dev.hide_after = args.next().and_then(|v| v.parse().ok()),
                "--close-after" => dev.close_after = args.next().and_then(|v| v.parse().ok()),
                "--quit-after" => dev.quit_after = args.next().and_then(|v| v.parse().ok()),
                "--log" => dev.log = args.next().map(PathBuf::from),
                "--stats" => dev.stats = args.next().map(PathBuf::from),
                "--mode" => {
                    dev.mode = args.next().and_then(|v| {
                        let (size, fps) = v.split_once('@')?;
                        let (w, h) = size.split_once('x')?;
                        Some([w.parse().ok()?, h.parse().ok()?, fps.parse().ok()?])
                    });
                }
                "--shot" => dev.shot = args.next().map(PathBuf::from),
                "--bench" => {
                    let n = args.next().and_then(|v| v.parse().ok());
                    dev.bench = n.zip(args.next().map(PathBuf::from));
                }
                _ => {}
            }
        }
        if !dev.demo {
            // The flags that drive the window by themselves never touch a real camera.
            (dev.show, dev.shot, dev.bench) = (None, None, None);
            dev.away = false;
            (dev.camera_output, dev.mode, dev.feed) = (false, None, None);
        }
        dev
    }

    pub fn shows(&self, view: &str) -> bool {
        self.show.as_deref() == Some(view)
    }

    /// Run to be measured from outside.
    pub fn measured(&self) -> bool {
        self.stats.is_some()
    }

    pub fn unattended(&self) -> bool {
        self.shot.is_some() || self.bench.is_some()
    }

    pub fn arrange(&mut self, app: &mut App, ctx: &egui::Context) {
        if let Some(scale) = self.scale {
            let native = ctx.native_pixels_per_point().unwrap_or(1.0);
            ctx.set_zoom_factor(scale / native);
        }
        if let Some([w, h, fps]) = self.mode {
            app.settings.framing.set_size(w, h);
            app.settings.framing.fps = fps;
        }
        let Some(show) = self.show.as_deref() else {
            return;
        };
        if !matches!(show, "install" | "update" | "off-strip" | "off") {
            app.engine.send(Command::OnAir(true));
        }
        if show == "simple" {
            app.settings.stack.0.clear();
        }
        if show == "dark" || show == "dark-auto" {
            app.settings.stack.0.clear();
            app.settings.picture = Default::default();
        }
        match show {
            "dark" => app.split = Some(0.5),
            "dark-auto" => app.open(Some(Panel::Picture)),
            "compare" => app.split = Some(0.4),
            "picker" => {
                app.toggle_picker(ctx);
                let mut picker = Picker::default();
                picker.cursor = Some(1);
                app.picker = Some(picker);
            }
            // The list with nothing pointed at.
            "list" => app.toggle_picker(ctx),
            "frame" => app.open(Some(Panel::Frame)),
            "video-custom" => {
                app.open(Some(Panel::Frame));
                (app.presets, app.to_fields) = (true, true);
            }
            "video-advanced" => {
                (app.advanced, app.to_fields) = (true, true);
                app.open(Some(Panel::Frame));
            }
            "zoomed" => app.settings.framing.zoom = 1.4,
            "recent" => {
                app.settings.history = ["crown", "warm", "top-hat", "golden-hour"]
                    .map(String::from)
                    .into();
                app.toggle_picker(ctx);
            }
            "nothing" | "mine" => {
                app.toggle_picker(ctx);
                let mut picker = Picker::default();
                if show == "nothing" {
                    picker.search = "glases".into();
                } else {
                    app.settings.favorites = vec!["top-hat".into(), "golden-hour".into()];
                    picker.tab = Tab::Mine;
                }
                app.picker = Some(picker);
            }
            "look-menu" => {
                sample_looks(&mut app.settings);
                let held = &mut app.settings.looks[0];
                held.framing = Some(crate::model::Framing {
                    zoom: 1.4,
                    ..Default::default()
                });
                held.picture = Some(app.settings.picture);
                let height = self.size.map_or(800.0, |s| s[1]);
                app.look_menu = Some((0, egui::pos2(70.0, height - 112.0 - 44.0)));
            }
            "undo" => app.remove_effect(1),
            "cameras" => {
                app.advanced = true;
                app.open(Some(Panel::Frame));
            }
            "install" | "update" => app.install_sheet = true,
            "off-strip" => app.strip = true,
            "lost-unplugged" => app.engine.send(Command::DemoLost(Some(Lost::Unplugged))),
            "lost-busy" => app.engine.send(Command::DemoLost(Some(Lost::Busy))),
            "looks" | "keys" | "keys-taken" => {
                sample_looks(&mut app.settings);
                if show != "looks" {
                    app.open(Some(Panel::Keys));
                }
                if show == "keys-taken" {
                    app.shown_taken =
                        vec![(Action::Look(0), combo(&app.settings.keys, Action::Look(0)))];
                }
            }
            "solid" => {
                app.settings.stack.0[0] = Piece::new("solid-colour");
                app.open(Some(Panel::Effect("solid-colour".into())));
            }
            "look-rename" => {
                sample_looks(&mut app.settings);
                app.renaming = Some((0, "Evening".into()));
            }
            "takes" => app.record_open = true,
            "photo" => self.photo_late = true,
            "trouble" => (app.help, app.trouble) = (true, true),
            "app-steps" => app.answer(Some(Uses {
                calls: true,
                stream: true,
                ..Uses::default()
            })),
            "small-hidden" | "small-recording" => {
                sample_looks(&mut app.settings);
                app.small = true;
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(egui::vec2(440.0, 280.0)));
                if show == "small-hidden" {
                    app.engine.send(Command::Hide(true));
                } else {
                    app.settings.countdown = 0;
                    self.record_after_start = true;
                }
            }
            "record" | "countdown" => {
                app.record_open = true;
                if show == "countdown" {
                    app.settings.countdown = 5;
                    self.record_after_start = true;
                }
            }
            "recording" | "paused" | "saved" | "delete" => {
                app.record_open = true;
                app.settings.countdown = 0;
                self.record_after_start = true;
            }
            // A whole take: countdown, 8 s, a 4 s pause, 12 s more, stop and close.
            "take" => {
                app.record_open = true;
                app.settings.countdown = 3;
                self.record_after_start = true;
            }
            "hidden" => app.engine.send(Command::Hide(true)),
            "enhance" => {
                app.open(Some(Panel::Picture));
                app.settings.enhance_shown = true;
                app.toggle_enhance();
            }
            "enhance-first" => {
                app.open(Some(Panel::Picture));
                self.enhance_after_start = true;
            }
            "start" => {
                app.ask = true;
                app.picked = [false, false, true, true];
            }
            "sources" => {
                // One of the made-up programs reads it.
                app.settings.windows_camera = true;
                app.open(Some(Panel::Sources));
            }
            "sources-hidden" => {
                app.engine.send(Command::Hide(true));
                app.open(Some(Panel::Sources));
            }
            "sources-empty" => {
                app.settings.inputs.clear();
                app.open(Some(Panel::Sources));
            }
            // The foot of the panel, and the sheet its "Update camera" opens.
            "sources-users" => {
                app.settings.windows_camera = true;
                app.open(Some(Panel::Sources));
                app.to_users = true;
            }
            "sources-update" => app.install_sheet = true,
            "help" => app.help = true,
            "about" => app.about = Some(-60.0),
            "many" => {
                for id in [
                    "crown",
                    "party-hat",
                    "halo",
                    "moustache",
                    "golden-hour",
                    "shades",
                    "cat-ears",
                ] {
                    app.settings.stack.add(Piece::new(id));
                }
            }
            "menu" => app.menu = true,
            "simple" => app.settings.apply(Uses {
                look: true,
                ..Uses::default()
            }),
            "small" => {
                sample_looks(&mut app.settings);
                app.small = true;
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(egui::vec2(440.0, 280.0)));
            }
            "all" => {
                app.settings.app_steps_shown = true;
                app.answer(Some(Uses::everything()));
            }
            "picture" => app.open(Some(Panel::Picture)),
            "status" => app.status_open = true,
            "slow" | "busy" => {
                app.shown_slow = Some(crate::engine::Slow {
                    effect: self.shows("slow").then(|| "round-glasses".into()),
                    saves: 0.35,
                });
            }
            "compare-held" => app.shown_held = true,
            "surprise" => {
                app.settings.stack.0.retain(|p| p.effect == "top-hat");
                app.toggle_picker(ctx);
                app.surprise_me();
            }
            "nametag" | "nametag-arabic" => {
                let mut tag = crate::model::Piece::new("plain-name-tag");
                if self.shows("nametag-arabic") {
                    tag.text = Some(crate::model::Words("الاسم هنا\nضمان الجودة".into()));
                }
                app.settings.stack.add(tag);
                app.open(Some(Panel::Effect("plain-name-tag".into())));
            }
            "effect" => app.open(Some(Panel::Effect("round-glasses".into()))),
            _ => {}
        }
    }

    /// Timed presses, for measuring the camera from another program. Each is written down
    /// with the time of day in milliseconds.
    pub fn act(&mut self, app: &mut App, ctx: &egui::Context) {
        if self.demo {
            self.count(app.engine.status().frame);
            self.drive_recorder(app);
            if self.shows("take") {
                self.drive_take(app, ctx);
            }
        }
        if !self.demo
            || (self.hide_after.is_none()
                && self.close_after.is_none()
                && self.quit_after.is_none())
        {
            return;
        }
        ctx.request_repaint();
        let age = self
            .launched
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let press = |after: &mut Option<f32>| after.take_if(|a| age >= *a).is_some();
        let mut done = None;
        if press(&mut self.hide_after) {
            app.engine.send(Command::ToggleHide);
            done = Some("hide");
        }
        if press(&mut self.close_after) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            done = Some("close");
        }
        if press(&mut self.quit_after) {
            app.quit(ctx);
            done = Some("quit");
        }
        if let (Some(what), Some(path)) = (done, &self.log) {
            use std::io::Write;
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "{what} {at}");
            }
        }
    }

    /// Brings the record bar to the state to be photographed.
    fn drive_recorder(&mut self, app: &mut App) {
        let age = self
            .launched
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        if self.enhance_after_start && age > 5.0 {
            self.enhance_after_start = false;
            app.toggle_enhance();
        }
        if self.photo_late && age > 4.0 {
            self.photo_late = false;
            app.take_photo();
        }
        if self.record_after_start && app.engine.status().camera.is_some() && age > 1.0 {
            self.record_after_start = false;
            app.press(Action::Record);
            self.then = 1;
        }
        if self.then == 1 && age > 4.0 && app.engine.status().take.is_some() {
            match self.show.as_deref() {
                Some("paused") => app.engine.send(Command::Pause(true)),
                Some("saved" | "delete") => app.press(Action::Record),
                _ => {}
            }
            self.then = 2;
        }
        if self.then == 2
            && self.shows("delete")
            && let Some(path) = app.engine.status().saved.clone()
        {
            app.delete_take(&path);
            self.then = 3;
        }
    }

    /// Counts from the 10th second to the 20th.
    fn count(&mut self, frame: u64) {
        if self.stats.is_none() {
            return;
        }
        let age = self
            .launched
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        if age >= 10.0 && self.stats_from.is_none() {
            self.stats_from = Some((Instant::now(), frame));
        }
        if let Some((since, first)) = self.stats_from
            && since.elapsed().as_secs_f32() >= 10.0
            && let Some(path) = self.stats.take()
        {
            let rate = (frame - first) as f32 / since.elapsed().as_secs_f32();
            let _ = std::fs::write(path, format!("  new pictures a second {rate:.1}\n"));
        }
    }

    fn drive_take(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint();
        let status = app.engine.status();
        let take = status
            .take
            .as_ref()
            .map(|t| (t.0.recorded.as_secs_f32(), t.0.dropped));
        match (self.take.0, take) {
            (0, Some((time, _))) if time >= 8.0 => {
                app.engine.send(Command::Pause(true));
                self.take = (1, Some(Instant::now()));
            }
            (1, _)
                if self
                    .take
                    .1
                    .is_some_and(|t| t.elapsed().as_secs_f32() >= 4.0) =>
            {
                app.engine.send(Command::Pause(false));
                self.take.0 = 2;
            }
            (2, Some((time, dropped))) if time >= 20.0 => {
                app.engine.send(Command::Record(None));
                self.note(&format!("stop at {time:.2} s, dropped {dropped}"));
                self.take.0 = 3;
            }
            (3, _) => {
                if let Some(path) = status.saved.clone() {
                    self.note(&format!(
                        "runs on {}; encoder: {:?}",
                        app.runs_on.0, status.encoder
                    ));
                    self.note(&format!("saved {}", path.display()));
                    self.take.0 = 4;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    fn note(&self, what: &str) {
        use std::io::Write;
        let Some(path) = &self.log else { return };
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{what}");
        }
    }

    pub fn after_frame(&mut self, ctx: &egui::Context, cpu: Option<f32>, picture: u64) {
        if !self.unattended() {
            return;
        }
        ctx.request_repaint();
        // The size asked for is in points, so it holds at any scale.
        if self.frames == 1
            && let Some([w, h]) = self.size.or(self.scale.map(|_| [1280.0, 800.0]))
        {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(w, h)));
        }
        self.frames += 1;
        let started = *self.started.get_or_insert_with(Instant::now);
        // The first draw of a whole page of stills takes a debug build several seconds.
        let wait = if ["picker", "list", "surprise"].iter().any(|v| self.shows(v)) {
            16.0
        } else {
            10.0
        };
        let settled = self.frames > 120 && started.elapsed().as_secs_f32() > wait;
        if !settled {
            return;
        }
        let about = format!(
            "window {:?} points, {} pixels a point\n",
            ctx.content_rect().size(),
            ctx.pixels_per_point(),
        );
        if let Some((seconds, path)) = &self.bench {
            let (since, first) = *self.from.get_or_insert((Instant::now(), picture));
            if let Some(cpu) = cpu {
                self.times.push(cpu * 1000.0);
            }
            if since.elapsed().as_secs_f32() >= *seconds {
                let mut t = self.times.clone();
                t.sort_by(f32::total_cmp);
                let at = |p: f32| t[((t.len() - 1) as f32 * p) as usize];
                let rate = (picture - first) as f32 / since.elapsed().as_secs_f32();
                let report = format!(
                    "{about}engine pictures a second {rate:.1}\nUI thread per frame over {} frames, ms: mean {:.2}, median {:.2}, 95% {:.2}, 99% {:.2}, worst {:.2}\n",
                    t.len(),
                    t.iter().sum::<f32>() / t.len() as f32,
                    at(0.5),
                    at(0.95),
                    at(0.99),
                    at(1.0),
                );
                let _ = std::fs::write(path, report);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        } else if let Some(path) = self.shot.clone() {
            if !self.asked {
                self.asked = true;
                let taken = self.taken.clone();
                let note = path.with_extension("txt");
                let _ = std::fs::write(note, about);
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                    move |image| {
                        let [w, h] = image.resolution().map(|v| v as u32);
                        if let Err(e) =
                            image::save_buffer(&path, image.as_raw(), w, h, image::ColorType::Rgba8)
                        {
                            let _ = std::fs::write(path.with_extension("error"), e.to_string());
                        }
                        taken.store(true, Ordering::Release);
                    },
                )));
            }
            if self.taken.load(Ordering::Acquire) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}
