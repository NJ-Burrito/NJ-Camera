//! The window: what is open, the keyboard, and what is sent to the engine.

mod about;
mod air;
mod compare;
mod layout;
mod looks;
pub mod mark;
mod menu;
mod own;
mod panels;
mod picker;
mod record;
mod sources;
mod stage;
mod start;
mod status;
mod surprise;
#[cfg(test)]
mod tests;
pub mod theme;
mod tray;
mod undo;

use crate::corner::{Ask, Corner};
use crate::engine::{Command, Engine, Group};
use crate::hotkeys::{self, Action, Hotkeys};
use crate::model::{Piece, Scene, Thumb};
use crate::settings::{self, Settings};
use eframe::egui::{
    self, Align2, CursorIcon, Id, Key, Modifiers, Rect, ResizeDirection, Sense, Stroke, Ui,
    ViewportCommand, pos2, vec2,
};
pub use picker::{Picker, Tab};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use undo::{Offer, Undo};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Panel {
    Frame,
    Picture,
    Effect(String),
    Keys,
    Sources,
}

type PastRead = (
    std::time::Instant,
    PathBuf,
    Option<PathBuf>,
    Vec<record::Past>,
);

pub struct App {
    pub engine: Box<dyn Engine>,
    pub settings: Settings,
    saved: Settings,
    /// `None` for developer pictures: nothing is written.
    path: Option<PathBuf>,
    photos: PathBuf,
    pub panel: Option<Panel>,
    pub picker: Option<Picker>,
    /// Where the line between before and after is, as a share of the picture's width.
    pub split: Option<f32>,
    split_grab: bool,
    /// Since when the card about the program is open.
    pub about: Option<f64>,
    preview: Option<Piece>,
    thumbs: Vec<Thumb>,
    sent: Option<Scene>,
    scroll: f32,
    /// How many effects were worn in the last frame.
    worn_before: usize,
    drag: Option<String>,
    camera_list: bool,
    /// The administrator question is being explained before it is asked.
    pub install_sheet: bool,
    /// "Start camera when NJ-Camera opens" has yet to act.
    launch: bool,
    /// "Camera off. Nobody sees you." is over the picture.
    pub strip: bool,
    /// The "..." menu is open.
    pub menu: bool,
    /// The effect panel is as tall as what is in it.
    effect_height: f32,
    pub(crate) presets: bool,
    /// The custom size fields are to be brought into sight.
    pub(crate) to_fields: bool,
    /// Room for one panel only.
    narrow: bool,
    custom_shape: [u32; 2],
    signature: mark::Signature,
    /// Seconds animations take: none when Windows asks for reduced motion.
    motion: f32,
    /// What is said, until when, and the photo it offers to show.
    note: Option<(String, f64, Option<PathBuf>)>,
    said: String,
    pending_note: Option<String>,
    /// Keys that work behind other programs; `None` in developer runs.
    pub hotkeys: Option<Hotkeys>,
    /// The icon beside the clock; `None` where there is none, and closing then quits.
    corner: Option<Corner>,
    asked: Arc<Mutex<Vec<Ask>>>,
    /// The window is hidden and only the icon is left.
    away: bool,
    pub quitting: bool,
    /// A developer run off the screen: it never asks for the keyboard.
    pub quiet: bool,
    /// Pressed there and not yet acted on. Hide me does not wait here.
    pub pressed: Arc<Mutex<Vec<Action>>>,
    /// The words about keys Windows refused, as last said.
    pub keys_refused: Option<String>,
    /// The action whose keys are being chosen.
    pub capturing: Option<Action>,
    /// What a developer picture shows as refused, having no hotkeys of its own.
    pub shown_taken: Vec<(Action, hotkeys::Combo)>,
    /// Counts the changes of look, for the cross-fade.
    fade: u32,
    looks_scroll: f32,
    /// The list of what can be added to the inputs is open.
    adding: bool,
    /// The Sources panel was opened to see who is using the camera.
    pub(crate) to_users: bool,
    /// The input being renamed, and the name typed.
    renaming_input: Option<(usize, String)>,
    /// The small window: the picture with Looks, Hide me and Record only.
    pub small: bool,
    /// Where takes go unless the person chose a folder.
    pub videos: PathBuf,
    pub record_open: bool,
    /// The record bar is as tall as what is in it.
    record_height: f32,
    countdown: Option<std::time::Instant>,
    /// The earlier takes as last read: when, from which folder, beside which new one.
    past: Option<PastRead>,
    /// The line goes at this time, after showing what Enhance did.
    split_until: Option<f64>,
    show_enhance: bool,
    /// The first start's question is on screen, with what is ticked in it.
    pub ask: bool,
    pub picked: [bool; 4],
    pub help: bool,
    /// The help shows "Not working?".
    pub trouble: bool,
    /// The sheet after the question: the programs offered, and the one whose steps are shown.
    app_steps: Option<(Vec<usize>, usize)>,
    /// Take the camera's best rate for the output once it is known.
    follow_rate: bool,
    /// What the window was last told.
    on_top: bool,
    full_size: egui::Vec2,
    minimised: bool,
    /// The graphics card's name, and whether it is a processor standing in for one.
    pub runs_on: (String, bool),
    /// The rarely wanted part of Video is open.
    pub advanced: bool,
    offer: Option<Offer>,
    /// The Recycle Bin; tests stand one in.
    bin: fn(&std::path::Path) -> Result<(), String>,
    /// The look whose list is open, and where it hangs from.
    pub(crate) look_menu: Option<(usize, egui::Pos2)>,
    /// The look being renamed, and the name typed.
    pub(crate) renaming: Option<(usize, String)>,
    /// Where the picture rests, for the tests; and where it is drawn now.
    picture_at: Rect,
    picture_now: Rect,
    /// How wide the looks' line would like to be, and what Compare and Zoom take of it.
    looks_need: f32,
    foot_taken: f32,
    /// The "..." button of this frame, for its list.
    more: Option<egui::Response>,
    /// What holds Compare down now; and a developer picture's stand-in for a held key.
    holding: Option<compare::Held>,
    pub shown_held: bool,
    /// The effects Surprise me put on to be tried; empty when none are.
    pub(crate) surprise: Vec<Piece>,
    seed: u64,
    /// The Status sheet is open, and its Copy was pressed.
    pub status_open: bool,
    status_copied: bool,
    /// The slow effect notice already answered, and one a developer picture shows.
    slow_seen: Option<crate::engine::Slow>,
    pub shown_slow: Option<crate::engine::Slow>,
    pub updater: crate::update::Updater,
}

#[cfg(windows)]
fn motion() -> f32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut on: i32 = 1;
    // SAFETY: the call writes one BOOL into `on`.
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0);
    }
    if on == 0 { 0.0 } else { 0.16 }
}
#[cfg(not(windows))]
fn motion() -> f32 {
    0.16
}

impl App {
    pub fn new(
        engine: Box<dyn Engine>,
        settings: Settings,
        path: Option<PathBuf>,
        photos: PathBuf,
        warning: Option<String>,
    ) -> Self {
        Self {
            engine,
            launch: settings.start_on_launch,
            strip: settings.was_on,
            menu: false,
            saved: settings.clone(),
            settings,
            path,
            photos,
            panel: None,
            picker: None,
            split: None,
            split_grab: false,
            about: None,
            preview: None,
            thumbs: Vec::new(),
            sent: None,
            scroll: 0.0,
            worn_before: usize::MAX,
            drag: None,
            camera_list: false,
            install_sheet: false,
            effect_height: f32::INFINITY,
            presets: false,
            to_fields: false,
            narrow: false,
            custom_shape: [2, 1],
            signature: mark::Signature::default(),
            motion: motion(),
            note: None,
            said: String::new(),
            pending_note: warning,
            hotkeys: None,
            corner: None,
            asked: Arc::default(),
            away: false,
            quitting: false,
            quiet: false,
            pressed: Arc::default(),
            keys_refused: None,
            capturing: None,
            shown_taken: Vec::new(),
            fade: 0,
            looks_scroll: 0.0,
            adding: false,
            to_users: false,
            renaming_input: None,
            small: false,
            videos: PathBuf::new(),
            record_open: false,
            record_height: 300.0,
            countdown: None,
            past: None,
            split_until: None,
            show_enhance: false,
            ask: false,
            picked: [false; 4],
            help: false,
            trouble: false,
            app_steps: None,
            follow_rate: false,
            on_top: false,
            full_size: vec2(1280.0, 800.0),
            minimised: false,
            runs_on: (String::new(), false),
            advanced: false,
            more: None,
            holding: None,
            shown_held: false,
            surprise: Vec::new(),
            seed: 0,
            status_open: false,
            status_copied: false,
            slow_seen: None,
            shown_slow: None,
            updater: Default::default(),
            offer: None,
            bin: crate::shell::recycle,
            look_menu: None,
            renaming: None,
            picture_at: Rect::NOTHING,
            picture_now: Rect::NOTHING,
            looks_need: 0.0,
            foot_taken: 0.0,
        }
    }

    /// Registers the hotkeys. Hide me acts straight from their thread, so that a window that
    /// is minimised or busy with a dialog cannot hold it up.
    pub fn listen_to_hotkeys(&mut self, ctx: &egui::Context) {
        let Some(remote) = self.engine.remote() else {
            return;
        };
        let (pressed, wake, changed) = (self.pressed.clone(), ctx.clone(), ctx.clone());
        self.hotkeys = Hotkeys::start(
            move |action| {
                if action == Action::Hide {
                    remote(Command::ToggleHide);
                } else {
                    pressed.lock().unwrap().push(action);
                }
                wake.request_repaint();
            },
            move || changed.request_repaint(),
        );
    }

    pub fn start_corner(&mut self, ctx: &egui::Context, demo: bool) {
        let (asked, wake) = (self.asked.clone(), ctx.clone());
        let remote = self.engine.remote();
        self.corner = Corner::start(demo, move |what| {
            // As the hotkey: a window that is busy or hidden cannot hold Hide me up.
            match &remote {
                Some(remote) if what == Ask::Hide => remote(Command::ToggleHide),
                _ => asked.lock().unwrap().push(what),
            }
            wake.request_repaint();
        });
    }

    /// Hides the window; the icon beside the clock brings it back.
    fn go_away(&mut self, ctx: &egui::Context) {
        self.away = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        if !std::mem::replace(&mut self.settings.corner_told, true)
            && let Some(corner) = &self.corner
        {
            corner.tell();
        }
        self.save();
    }

    fn come_back(&mut self, ctx: &egui::Context) {
        self.away = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        if !self.quiet {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Ends the whole program: the take is finished, readers get the still, the camera goes.
    pub fn quit(&mut self, ctx: &egui::Context) {
        if std::mem::replace(&mut self.quitting, true) {
            return;
        }
        self.settle();
        self.save();
        // The icon goes at once, and a new start no longer takes this window for a running one.
        self.corner = None;
        ctx.send_viewport_cmd(ViewportCommand::Title("NJ-Camera closing".into()));
        // Nothing may stay behind, even when a camera's driver never answers. A take being
        // written gets long enough to be finished.
        let taking = self.engine.status().take.is_some();
        let most = std::time::Duration::from_secs(if taking { 120 } else { 15 });
        // Not in tests: it would end the whole test run, with success, before it finished.
        if !cfg!(test) {
            std::thread::spawn(move || {
                std::thread::sleep(most);
                crate::update::restart();
                std::process::exit(0);
            });
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Closing the window, and what was chosen on the icon.
    fn come_and_go(&mut self, ctx: &egui::Context) {
        if self.corner.is_some() && !self.quitting && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.go_away(ctx);
        }
        let asked = std::mem::take(&mut *self.asked.lock().unwrap());
        for what in asked {
            match what {
                Ask::Show => self.come_back(ctx),
                Ask::Air => {
                    self.toggle_air();
                    if self.install_sheet {
                        self.come_back(ctx);
                    }
                }
                Ask::Hide => self.engine.send(Command::ToggleHide),
                Ask::Quit => self.quit(ctx),
            }
        }
        if self.away {
            // Nothing is drawn now, so the engine's state is asked for here.
            self.engine.poll(ctx);
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        if let Some(corner) = &self.corner {
            let status = self.engine.status();
            corner.set(air::mark(status));
            // The icon tells the take's time also while the window is minimised.
            if status.take.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
    }

    /// What has to happen also while the window is minimised or hidden.
    pub fn logic(&mut self, ctx: &egui::Context) {
        self.come_and_go(ctx);
        self.updater.poll();
        self.after_launch();
        self.expire(ctx.input(|i| i.time));
        let minimised = self.away || ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if minimised != self.minimised {
            self.minimised = minimised;
            self.engine.send(Command::Minimised(minimised));
        }
        if let Some(keys) = &mut self.hotkeys {
            // While keys are being chosen Windows must not take them first.
            let wanted = if self.settings.hotkeys && self.capturing.is_none() {
                hotkeys::wanted(&self.settings.keys, self.settings.looks.len())
            } else {
                Vec::new()
            };
            keys.set(wanted);
            let words = hotkeys::refused(&keys.taken());
            if words != self.keys_refused {
                self.keys_refused.clone_from(&words);
                if let Some(words) = words {
                    self.say(words);
                }
            }
        }
        self.count_down();
        let pressed = std::mem::take(&mut *self.pressed.lock().unwrap());
        for action in pressed {
            self.act(action);
        }
        // A question cannot be answered in a window that is away.
        if self.install_sheet && self.away {
            self.come_back(ctx);
        }
    }

    /// A key press from the developer flags.
    pub fn press(&mut self, action: Action) {
        self.act(action);
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Hide => self.engine.send(Command::ToggleHide),
            Action::Look(i) => self.wear_look(usize::from(i)),
            Action::Record => {
                self.record_open = true;
                self.record_or_stop();
            }
            Action::Air => self.toggle_air(),
        }
    }

    pub fn say(&mut self, words: String) {
        self.pending_note = Some(words);
    }

    pub fn open(&mut self, panel: Option<Panel>) {
        // Pressing the card again closes it; one panel at a time.
        self.panel = if self.panel == panel { None } else { panel };
        self.picker = None;
        self.camera_list = false;
    }

    pub fn toggle_picker(&mut self, ctx: &egui::Context) {
        self.picker = match self.picker {
            Some(_) => None,
            None => {
                self.panel = None;
                Some(Picker::default())
            }
        };
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    pub fn take_off(&mut self, at: usize) {
        let Some(piece) = self.settings.stack.0.get(at) else {
            return;
        };
        if self.panel == Some(Panel::Effect(piece.effect.clone())) {
            self.panel = None;
        }
        self.settings.stack.remove(at);
    }

    fn toggle_maximised(&self, ctx: &egui::Context) {
        let maximised = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximised));
    }

    fn keys(&mut self, ui: &mut Ui) {
        let pressed = |ui: &mut Ui, m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
        self.capture_key(ui);
        // In the window itself too, so they work when the global ones are off. These come
        // first: Ctrl+R and Ctrl+Shift+R would otherwise take them.
        let global = Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT;
        if pressed(ui, global, Key::Num0) {
            self.act(Action::Hide);
        }
        if pressed(ui, global, Key::R) {
            self.act(Action::Record);
        }
        if pressed(ui, global, Key::A) {
            self.act(Action::Air);
        }
        let numbers = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (n, key) in numbers.into_iter().enumerate() {
            if pressed(ui, global, key) {
                self.wear_look(n);
            }
            if pressed(ui, Modifiers::ALT, key) {
                let id = self
                    .engine
                    .catalog()
                    .iter()
                    .filter(|e| e.group == Group::Colour)
                    .nth(n)
                    .map(|e| e.id.clone());
                if let Some(id) = id {
                    match self.settings.stack.position(&id) {
                        Some(at) => self.remove_effect(at),
                        None => self.add_effect(&id),
                    }
                }
            }
        }
        if pressed(ui, Modifiers::COMMAND, Key::F) && !self.small {
            match &mut self.picker {
                Some(p) => p.fresh = true,
                None => self.toggle_picker(ui.ctx()),
            }
        }
        if pressed(ui, Modifiers::NONE, Key::Escape) {
            if self.holding == Some(compare::Held::Reader) {
                self.holding = None;
            } else if self.menu || self.look_menu.is_some() {
                (self.menu, self.look_menu) = (false, None);
            } else if self.install_sheet {
                self.install_sheet = false;
            } else if self.ask {
                self.answer(None);
            } else if self.app_steps.is_some() {
                self.app_steps = None;
            } else if self.about.is_some() {
                self.about = None;
            } else if self.help {
                self.help = false;
            } else if self.status_open {
                self.status_open = false;
            } else if self.picker.is_some() && !self.surprise.is_empty() {
                self.surprise.clear();
            } else if self.picker.is_some() {
                self.picker = None;
            } else if self.panel.is_some() {
                self.panel = None;
            } else {
                self.split = None;
            }
        }
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if pressed(ui, ctrl_shift, Key::R) {
            self.reset_adjust();
        }
        if pressed(ui, ctrl_shift, Key::M) {
            self.settings.framing.mirror ^= true;
        }
        if pressed(ui, Modifiers::NONE, Key::F5) || pressed(ui, Modifiers::COMMAND, Key::R) {
            self.engine.send(Command::Refresh);
        }
        if self.picker.is_some() {
            self.picker_keys(ui);
        } else if !ui.ctx().text_edit_focused() && pressed(ui, Modifiers::NONE, Key::L) {
            self.settings.looks_open ^= true;
        }
    }

    /// From the right: the window buttons, "...", Quit; then the camera, Hide me, Record and
    /// Photo.
    fn chrome(&mut self, ui: &mut Ui, area: Rect) {
        self.title(ui, area);
        let top = area.top() + 4.0;
        // The camera's control is 44 high; the rest of the row is centred on it.
        let middle = top + 22.0;
        for (i, name) in ["Close", "Maximise", "Minimise"].into_iter().enumerate() {
            let center = pos2(area.right() - 26.0 - 34.0 * i as f32, middle);
            let rect = Rect::from_center_size(center, vec2(32.0, 30.0));
            let r = ui.interact(rect, Id::unique(("window", name)), Sense::click());
            theme::named(&r, name);
            let p = ui.painter();
            match (name, theme::state(&r)) {
                // A disc keeps the thin signs readable on a bright picture.
                (_, theme::State::Rest | theme::State::Disabled) => {
                    p.circle_filled(center, 13.0, theme::BACKING);
                }
                ("Close", _) => theme::fill(p, rect, theme::R, theme::DANGER),
                (_, state) => {
                    theme::surface(p, rect, theme::R, theme::face(state, false, theme::BACKING));
                }
            }
            let s = Stroke::new(1.4, theme::INK);
            match name {
                "Close" => {
                    p.line_segment([center + vec2(-5.0, -5.0), center + vec2(5.0, 5.0)], s);
                    p.line_segment([center + vec2(-5.0, 5.0), center + vec2(5.0, -5.0)], s);
                }
                "Maximise" => theme::outline(
                    p,
                    Rect::from_center_size(center, vec2(11.0, 11.0)),
                    2,
                    1.4,
                    theme::INK,
                ),
                _ => {
                    p.line_segment([center + vec2(-5.0, 0.0), center + vec2(5.0, 0.0)], s);
                }
            }
            theme::focus_ring(p, &r, theme::R);
            if r.clicked() {
                match name {
                    "Close" => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                    "Maximise" => self.toggle_maximised(ui.ctx()),
                    _ => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                }
            }
        }

        let flat =
            |right: f32, w: f32| Rect::from_min_size(pos2(right - w, middle - 18.0), vec2(w, 36.0));
        // Sixteen clear points after the window buttons, which end 110 from the edge.
        let dots = flat(area.right() - 126.0, 36.0);
        let more = ui.interact(dots, Id::unique("more"), Sense::click());
        theme::named(&more, "Menu");
        self.quiet(ui, &more, |p| {
            for dx in [-7.0, 0.0, 7.0] {
                p.circle_filled(dots.center() + vec2(dx, 0.0), 2.0, theme::INK);
            }
        });
        let quit = flat(dots.left() - 4.0, 46.0);
        let leave = ui.interact(quit, Id::unique("quit"), Sense::click());
        theme::named(&leave, "Quit");
        self.quiet(ui, &leave, |p| {
            let font = theme::sans(theme::NOTE);
            theme::text(
                p,
                quit.center(),
                Align2::CENTER_CENTER,
                "Quit",
                font,
                theme::INK,
            );
        });
        if leave.clicked() {
            self.quit(ui.ctx());
        }
        let mini = flat(quit.left() - 4.0, 46.0);
        let r = ui.interact(mini, Id::unique("mini"), Sense::click());
        theme::named(&r, "Mini window");
        self.quiet(ui, &r, |p| {
            let font = theme::sans(theme::NOTE);
            theme::text(
                p,
                mini.center(),
                Align2::CENTER_CENTER,
                "Mini",
                font,
                theme::INK,
            );
        });
        if r.on_hover_text("A small window beside your game or call")
            .clicked()
        {
            self.set_small(ui.ctx(), true);
        }
        // Apart from what is about the picture, with a line.
        ui.painter().vline(
            mini.left() - 12.0,
            middle - 14.0..=middle + 14.0,
            Stroke::new(1.0, theme::CONTROL),
        );
        let status = self.engine.status();
        let take = status.take.as_ref().map(|t| (t.0.recorded, t.1));
        let pill = self.air_control(ui, mini.left() - 24.0, top);
        let hidden = self.engine.status().hidden;
        let (words, look) = if hidden {
            ("Show me", theme::Look::Amber)
        } else {
            ("Hide me", theme::Look::Plain)
        };
        let hide = flat(pill.left() - 8.0, 96.0);
        let r = theme::button_at(
            ui,
            hide,
            Id::unique("hide"),
            words,
            theme::bold(theme::NOTE),
            look,
        );
        if r.clicked() {
            self.engine.send(Command::ToggleHide);
        }

        // Shows the take while the bar is closed.
        let record = match (take, self.counting()) {
            (Some((time, false)), _) => format!("● {}", record::clock(time)),
            (Some((time, true)), _) => format!("Paused {}", record::clock(time)),
            (None, Some(n)) => format!("in {n}"),
            (None, None) => "Record".into(),
        };
        let font = theme::sans(theme::NOTE);
        let width = theme::text_width(ui, &record, font.clone()).max(46.0) + 22.0;
        let record_rect = flat(hide.left() - 6.0, width);
        // Filled amber says a take is running; an edge that its bar is open.
        let look = if take.is_some() {
            theme::Look::Amber
        } else if self.record_open {
            theme::Look::Chosen
        } else {
            theme::Look::Plain
        };
        let r = theme::button_at(
            ui,
            record_rect,
            Id::unique("record"),
            &record,
            font.clone(),
            look,
        );
        theme::switched(&r, self.record_open, &record);
        if r.clicked() {
            self.record_open ^= true;
            if self.record_open && (self.narrow || self.panel == Some(Panel::Picture)) {
                self.panel = None;
            }
        }
        let photo = flat(record_rect.left() - 6.0, 62.0);
        if theme::button_at(
            ui,
            photo,
            Id::unique("photo"),
            "Photo",
            font,
            theme::Look::Plain,
        )
        .clicked()
        {
            self.take_photo();
        }
        // Over the panels, so it is drawn when they are.
        self.more = Some(more);
        // The name where the buttons leave room for it.
        let name = "NJ-Camera";
        let font = theme::bold(theme::BODY);
        if area.left() + 16.0 + theme::text_width(ui, name, font.clone()) < photo.left() - 12.0 {
            let at = pos2(area.left() + 16.0, middle);
            theme::text(
                ui.painter(),
                at,
                Align2::LEFT_CENTER,
                name,
                font,
                theme::INK,
            );
        }
    }

    /// The bar itself: the window is moved by it, and a double click fills the screen.
    fn title(&mut self, ui: &mut Ui, bar: Rect) {
        theme::fill(ui.painter(), bar, 0, theme::NIGHT);
        ui.painter().hline(
            bar.x_range(),
            bar.bottom() - 0.5,
            Stroke::new(1.0, theme::LINE),
        );
        let r = ui.interact(bar, Id::unique("title-strip"), Sense::CLICK | Sense::DRAG);
        if r.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if r.double_clicked() {
            self.toggle_maximised(ui.ctx());
        }
    }

    /// The line round the window, so that it stands apart from what is behind it.
    fn border(ui: &Ui) {
        let full = ui.input(|i| {
            let v = i.viewport();
            v.maximized.unwrap_or(false) || v.fullscreen.unwrap_or(false)
        });
        if !full {
            theme::outline(ui.painter(), ui.max_rect(), 0, 1.0, theme::CONTROL);
        }
    }

    pub fn take_photo(&mut self) {
        let path = crate::engine::record::photo_name(&self.photos, crate::shell::now());
        self.engine.send(Command::Photo(path));
    }

    /// A button with no box until the mouse or the keys are on it, readable on any picture.
    fn quiet(&self, ui: &Ui, r: &egui::Response, sign: impl FnOnce(&egui::Painter)) {
        let p = ui.painter();
        let mut state = theme::state(r);
        if state == theme::State::Rest && self.menu && r.id == Id::unique("more") {
            state = theme::State::Hover;
        }
        theme::surface(
            p,
            r.rect,
            theme::R,
            theme::face(state, false, theme::BACKING),
        );
        sign(p);
        theme::focus_ring(p, r, theme::R);
    }

    /// Amber round the picture and in words, so it cannot be mistaken for being seen.
    fn hidden_banner(&self, ui: &mut Ui, area: Rect, top: f32) -> f32 {
        if !self.engine.status().hidden {
            return top;
        }
        let mut words = "Hidden. Others see this paused card, not you.".to_string();
        if self.settings.hotkeys {
            let c = hotkeys::combo(&self.settings.keys, Action::Hide);
            let longer = format!("{words} {} shows you again.", c.text());
            // Beside a panel in a small window there is no room for the keys.
            if theme::text_width(ui, &longer, theme::bold(theme::BODY)) + 56.0 < area.width() {
                words = longer;
            }
        }
        let p = ui.painter();
        let galley = p.layout_no_wrap(words.clone(), theme::bold(theme::BODY), theme::NIGHT);
        let size = galley.size() + vec2(28.0, 14.0);
        let rect = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, top), size);
        theme::says(ui, rect, Id::unique("hidden-words"), &words);
        let p = ui.painter();
        theme::fill(p, rect, theme::R, theme::AMBER);
        p.galley(rect.min + vec2(14.0, 7.0), galley, theme::NIGHT);
        // The still itself, where there is room for it.
        if area.height() < 380.0 {
            return rect.bottom() + 8.0;
        }
        let id = Id::unique("others-see");
        let still = ui.data(|d| d.get_temp::<egui::TextureHandle>(id));
        let still = still.unwrap_or_else(|| {
            let image = crate::still::image(320, 180);
            let made = ui
                .ctx()
                .load_texture("others-see", image, egui::TextureOptions::LINEAR);
            ui.data_mut(|d| d.insert_temp(id, made.clone()));
            made
        });
        // In the corner: under the words it would cover the face.
        let mut place = Rect::from_min_size(pos2(area.left() + 14.0, top), vec2(160.0, 90.0));
        if place.right() + 8.0 > rect.left() {
            place = place.translate(vec2(0.0, rect.height() + 8.0));
        }
        theme::says(
            ui,
            place,
            id,
            "What others see: a card saying NJ-Camera is paused",
        );
        let p = ui.painter();
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(still.id(), place, all, theme::TINT_ON);
        theme::outline(p, place, 0, 2.0, theme::AMBER);
        rect.bottom() + 8.0
    }

    /// One button: every control to Auto, with gentle noise reduction and sharpening.
    pub fn toggle_enhance(&mut self) {
        let s = &mut self.settings;
        s.enhance ^= true;
        if s.enhance {
            s.before_enhance = Some(s.picture);
            s.picture.all_auto();
            if !s.enhance_shown {
                s.enhance_shown = true;
                self.show_enhance = true;
            }
        } else if let Some(before) = s.before_enhance.take() {
            s.picture = before;
        }
    }

    /// The first Enhance: before and after are shown for two seconds.
    fn split_show(&mut self, ui: &Ui) {
        let now = ui.input(|i| i.time);
        if std::mem::take(&mut self.show_enhance) {
            self.split = Some(0.5);
            self.split_until = Some(now + 2.0);
        }
        if let Some(until) = self.split_until {
            if now >= until {
                self.split_until = None;
                self.split = None;
            }
            ui.ctx().request_repaint();
        }
    }

    /// Problems stay until the next action; good news fades.
    fn messages(&mut self, ui: &mut Ui, area: Rect, top: f32) {
        let now = ui.input(|i| i.time);
        if let Some(words) = self.pending_note.take() {
            self.note = Some((words, now + 6.0, None));
        }
        let status = self.engine.status();
        if let Some(note) = &status.note
            && *note != self.said
        {
            self.said = note.clone();
            let photo = status.photo.clone();
            let photo = photo.filter(|_| note.starts_with("Photo saved"));
            self.note = Some((note.clone(), now + 6.0, photo));
        }
        self.note.take_if(|n| now > n.1);
        let problem = status.problem.clone();
        let mut y = top;
        // Beside the record bar rather than over it.
        let area = if self.record_bar_shown() {
            Rect::from_min_max(
                area.min,
                pos2(area.right() - record::WIDTH - 22.0, area.bottom()),
            )
        } else {
            area
        };
        let note = self.note.as_ref();
        let photo = note.and_then(|n| n.2.clone());
        for (words, color, photo) in [
            (problem, theme::AMBER, None),
            (note.map(|n| n.0.clone()), theme::CONTROL, photo),
        ] {
            let Some(words) = words else { continue };
            let words_said = words.clone();
            let galley = ui.painter().layout(
                words,
                theme::sans(theme::BODY),
                theme::INK,
                (area.width() - 60.0).min(560.0), // sabotage-ok: a margin in the interface, not test data
            );
            let mut size = galley.size() + vec2(32.0, 20.0);
            if let Some(path) = &photo {
                size = vec2(size.x + 76.0, size.y.max(48.0));
                let rect = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, y), size);
                if Self::photo_toast(ui, rect, galley)
                    && let Err(e) = crate::shell::show(path)
                {
                    self.say(format!("The folder did not open: {e}."));
                }
                y = rect.bottom() + 8.0;
                continue;
            }
            let rect = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, y), size);
            let top = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("messages"),
            ));
            theme::says(
                ui,
                rect,
                Id::unique(("message", words_said.as_str())),
                &words_said,
            );
            theme::fill(&top, rect, theme::R, theme::panel_fill());
            theme::outline(&top, rect, theme::R, 1.5, color);
            top.galley(rect.min + vec2(16.0, 10.0), galley, theme::INK);
            y = rect.bottom() + 8.0;
        }
    }

    /// The words about a saved photo, with "Show". True when it was pressed.
    fn photo_toast(ui: &Ui, rect: Rect, words: std::sync::Arc<egui::Galley>) -> bool {
        let mut pressed = false;
        egui::Area::new(Id::unique("photo-toast"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ui.ctx(), |ui| {
                ui.allocate_exact_size(rect.size(), Sense::CLICK);
                theme::fill(ui.painter(), rect, theme::R, theme::panel_fill());
                theme::outline(ui.painter(), rect, theme::R, 1.5, theme::CONTROL);
                let at = pos2(rect.left() + 16.0, rect.center().y - words.size().y / 2.0);
                ui.painter().galley(at, words, theme::INK);
                let button = Rect::from_min_size(
                    pos2(rect.right() - 72.0, rect.center().y - 18.0),
                    vec2(64.0, 36.0),
                );
                let id = Id::unique("photo-show");
                let font = theme::bold(theme::BODY);
                pressed =
                    theme::button_at(ui, button, id, "Show", font, theme::Look::Chosen).clicked();
            });
        pressed
    }

    /// The window has no frame of its own, so its edges are handled here.
    fn edges(ui: &Ui) {
        let screen = ui.max_rect();
        let ctx = ui.ctx();
        let (pos, down, maximised) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.primary_pressed(),
                i.viewport().maximized.unwrap_or(false),
            )
        });
        let Some(p) = pos.filter(|_| !maximised) else {
            return;
        };
        let (west, east) = (p.x < screen.left() + 5.0, p.x > screen.right() - 5.0);
        let (north, south) = (p.y < screen.top() + 5.0, p.y > screen.bottom() - 5.0);
        use ResizeDirection as R;
        let (direction, cursor) = match (north, south, west, east) {
            (true, _, true, _) => (R::NorthWest, CursorIcon::ResizeNorthWest),
            (true, _, _, true) => (R::NorthEast, CursorIcon::ResizeNorthEast),
            (_, true, true, _) => (R::SouthWest, CursorIcon::ResizeSouthWest),
            (_, true, _, true) => (R::SouthEast, CursorIcon::ResizeSouthEast),
            (true, ..) => (R::North, CursorIcon::ResizeNorth),
            (_, true, ..) => (R::South, CursorIcon::ResizeSouth),
            (_, _, true, _) => (R::West, CursorIcon::ResizeWest),
            (_, _, _, true) => (R::East, CursorIcon::ResizeEast),
            _ => return,
        };
        ctx.set_cursor_icon(cursor);
        if down {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }

    pub fn scene(&self) -> Scene {
        Scene {
            stack: self.settings.stack.clone(),
            picture: self.settings.picture,
            framing: self.settings.framing,
            preview: self.preview.clone(),
            preview_replaces: self
                .preview
                .as_ref()
                .filter(|p| {
                    self.engine
                        .info(&p.effect)
                        .is_some_and(|e| e.group == Group::Room)
                })
                .map(|p| self.backgrounds_worn(&p.effect))
                .unwrap_or_default(),
            share_preview: self.settings.share_preview,
            compare: self.split.is_some(),
            hold_plain: self.held(),
            surprise: if self.picker.is_some() {
                self.surprise.clone()
            } else {
                Vec::new()
            },
            source: self.panel == Some(Panel::Frame),
            sources: self.panel == Some(Panel::Sources),
            thumbs: self.thumbs.clone(),
            windows_camera: self.settings.windows_camera,
            fit: self.settings.fit,
            fade: self.fade,
            meter: self.record_bar_shown() && self.settings.record_sound,
            enhance: self
                .settings
                .enhance
                .then_some(self.settings.enhance_strength),
        }
    }

    fn save(&mut self) {
        if let Some(path) = &self.path
            && self.settings != self.saved
        {
            self.saved = self.settings.clone();
            if let Err(e) = settings::save(path, &self.settings) {
                self.pending_note = Some(format!(
                    "Your settings were not saved: {e}. Check the disk has room."
                ));
            }
        }
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        self.engine.poll(ui.ctx());
        self.take_drops(ui.ctx());
        let screen = ui.max_rect();
        let l = layout::layout(screen);
        self.narrow = l.compact;
        // Lists and sheets fade in as fast as the rest moves; not at all when Windows asks.
        let motion = self.motion;
        if ui.style().animation_time != motion {
            ui.ctx().all_styles_mut(|s| s.animation_time = motion);
        }
        self.thumbs.clear();
        self.keys(ui);
        self.compare_keys(ui);
        self.keep_on_top(ui.ctx());
        self.follow_camera_rate();
        ui.painter().rect_filled(screen, 0, theme::NIGHT);
        if self.small {
            self.small_window(ui);
            self.messages(ui, screen, screen.top() + 80.0);
            self.undo_bar(
                ui,
                pos2(screen.center().x, screen.bottom() - looks::ROW - 4.0),
            );
            Self::border(ui);
            Self::edges(ui);
            self.sync(ui);
            return;
        }
        self.split_show(ui);
        self.stage(ui, l.area);
        self.chrome(ui, l.bar);
        // The foot of the picture, on one line: the looks from the left; Compare and Zoom at
        // the right.
        // When the looks need the whole line, Compare and Zoom go up one.
        let left = match self.panel {
            Some(Panel::Frame | Panel::Effect(_) | Panel::Keys | Panel::Sources) => {
                layout::FRAME_PANEL + 34.0
            }
            _ => 70.0,
        };
        let edge = l.area.right() - 16.0 - self.right_side();
        let lifted =
            self.looks_shown() && self.looks_need + self.foot_taken > edge - l.area.left() - left;
        let up = if lifted { looks::ROW } else { 0.0 };
        let line = Rect::from_min_max(l.area.min, l.area.max - vec2(0.0, up));
        let compare = self.compare_button(ui, line);
        let zoom = self.zoom_words(ui, line.with_max_x(line.right() - compare));
        self.foot_taken = compare + zoom;
        if self.looks_shown() {
            let right = if lifted { edge } else { edge - compare - zoom };
            let row = Rect::from_min_max(
                pos2(l.area.left() + left, l.area.bottom() - looks::ROW),
                pos2(right, l.area.bottom()),
            );
            self.looks_row(ui, row);
        }
        self.panels(ui, l.area);
        self.record_bar(ui, l.area);
        self.picker(ui, l.area);
        self.tray(ui, &l);
        let looks = if self.looks_shown() { looks::ROW } else { 0.0 };
        // Under the bar, one below the other, beside a panel rather than over it.
        let mut free = l.area;
        match self.panel {
            Some(Panel::Picture) => free.max.x = layout::right_panel(l.area).left(),
            Some(_) => free.min.x = layout::left_panel(l.area).right(),
            None => {}
        }
        if self.engine.status().hidden {
            theme::outline(ui.painter(), l.area, 0, 4.0, theme::AMBER);
        }
        let top = l.area.top() + 14.0;
        let top = self.hidden_banner(ui, free, top);
        let top = self.off_strip(ui, free, top);
        let top = self.compare_words(ui, free, top);
        let top = self.slow_notice(ui, free, top);
        if self.install_sheet {
            self.install_question(ui);
        } else if self.ask {
            self.question(ui);
        } else if self.app_steps.is_some() {
            self.steps_sheet(ui);
        } else if self.about.is_some() {
            self.about_sheet(ui);
        } else if self.help {
            self.help_sheet(ui);
        } else if self.status_open {
            self.status_sheet(ui);
        }
        self.messages(ui, free, top);
        // Above the picker when it is open, so that a removal there can be taken back.
        let lift = if self.picker.is_some() {
            layout::picker(l.area).height()
        } else {
            looks
        };
        self.surprise_card(ui, l.area);
        self.undo_bar(ui, pos2(l.area.center().x, l.area.bottom() - lift - 10.0));
        self.look_list(ui);
        if let Some(more) = self.more.take() {
            self.top_menu(ui, &more);
        }
        Self::border(ui);
        Self::edges(ui);
        self.sync(ui);
    }

    /// Gives the engine what changed, and the disk once the hand lets go.
    fn sync(&mut self, ui: &Ui) {
        let scene = self.scene();
        if self.sent.as_ref() != Some(&scene) {
            self.engine.send(Command::Scene(Box::new(scene.clone())));
            self.sent = Some(scene);
        }
        // Written once the hand lets go, not for every step of a drag.
        if !ui.input(|i| i.pointer.any_down()) {
            self.save();
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.settle();
        self.save();
    }
}
