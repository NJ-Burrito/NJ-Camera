//! The interface driven without a window: real layout and input handling, a stand-in engine.

use super::*;
use crate::engine::{DeviceControl, EffectInfo, Lost, PerApp, Shown, Status, User, draw};
use crate::model::{Control, Input, Source};
use crate::settings::Settings;
use eframe::egui::accesskit::{
    Action as Act, ActionData, ActionRequest, Node, NodeId, Role, Toggled, TreeId,
};
use eframe::egui::{Context, Event, PointerButton, Pos2, RawInput, TextureId};
use nj_camera_effect_core::EffectPack;
use std::cell::RefCell;
use std::rc::Rc;

struct Fake {
    catalog: Vec<EffectInfo>,
    status: Status,
    sent: Rc<RefCell<Vec<Command>>>,
    own: Vec<crate::own::Own>,
    removed: Rc<RefCell<Vec<String>>>,
}

impl Engine for Fake {
    fn default_text(&self, id: &str) -> Option<String> {
        (id == "glasses").then(|| "Your name\nWhat you do".into())
    }
    /// Two that are never in the sample stack, another pair for the next seed.
    fn surprise(&self, _: &crate::model::Stack, seed: u64) -> Vec<Piece> {
        let ids = ["crown", "moustache", "sparks", "fox"];
        let at = (seed % 4) as usize;
        vec![Piece::new(ids[at]), Piece::new(ids[(at + 1) % 4])]
    }
    fn own(&self) -> &[crate::own::Own] {
        &self.own
    }
    fn remove_own(&mut self, folder: &str) -> Result<(), String> {
        self.removed.borrow_mut().push(folder.into());
        self.own.retain(|o| o.folder != folder);
        Ok(())
    }
    fn catalog(&self) -> &[EffectInfo] {
        &self.catalog
    }
    fn send(&mut self, command: Command) {
        self.sent.borrow_mut().push(command);
    }
    fn poll(&mut self, _: &Context) {}
    fn status(&self) -> &Status {
        &self.status
    }
    fn screen(&self) -> Option<Shown> {
        // As the real engine: a lost webcam leaves no picture.
        self.status.lost.is_none().then_some(Shown {
            id: TextureId::default(),
            uv: Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        })
    }
    fn plain(&self) -> Option<Shown> {
        self.screen()
    }
    fn source(&self) -> Option<Shown> {
        self.screen()
    }
    fn thumb(&self, _: &Thumb) -> Option<Shown> {
        None
    }
}

struct Window {
    ctx: Context,
    app: App,
    size: egui::Vec2,
    time: f64,
    /// How long each frame takes.
    step: f64,
    sent: Rc<RefCell<Vec<Command>>>,
    removed: Rc<RefCell<Vec<String>>>,
    /// What a screen reader was last told.
    tree: Vec<(NodeId, Node)>,
    /// The window level last asked for; `None` while the window was never told.
    level: Option<egui::WindowLevel>,
    /// The window has the keyboard.
    focused: bool,
    /// What was last put on the clipboard.
    copied: Option<String>,
}

impl Window {
    fn new(width: f32, height: f32) -> Self {
        Self::with(width, height, |_| {})
    }

    fn with(width: f32, height: f32, set: impl FnOnce(&mut Status)) -> Self {
        Self::launched(width, height, set, |_| {})
    }

    fn launched(
        width: f32,
        height: f32,
        set: impl FnOnce(&mut Status),
        keep: impl FnOnce(&mut Settings),
    ) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        theme::install_fonts(&ctx);
        theme::style(&ctx);
        let pack = EffectPack::parse(include_str!("../../assets/starter-pack.json")).unwrap();
        let sent = Rc::new(RefCell::new(Vec::new()));
        let mut engine = Fake {
            catalog: draw::catalog(true, &pack),
            status: Status {
                source: [1280.0, 720.0],
                installed: true,
                available: true,
                controls: vec![DeviceControl {
                    id: 6,
                    name: "Focus",
                    min: 0,
                    max: 100,
                    step: 1,
                    value: 35,
                    auto: true,
                    can_auto: true,
                    default: None,
                }],
                ..Status::default()
            },
            sent: sent.clone(),
            own: vec![crate::own::Own {
                folder: "mine".into(),
                name: "My own".into(),
                effects: vec!["warm".into()],
            }],
            removed: Rc::default(),
        };
        let removed = engine.removed.clone();
        set(&mut engine.status);
        // The stand-in's own effect names.
        let mut settings = crate::dev::sample();
        for (piece, id) in settings
            .stack
            .0
            .iter_mut()
            .zip(["seaside", "hat", "glasses", "warm"])
        {
            piece.effect = id.into();
        }
        keep(&mut settings);
        let app = App::new(Box::new(engine), settings, None, PathBuf::new(), None);
        let mut window = Self {
            ctx,
            app,
            size: vec2(width, height),
            time: 0.0,
            step: 0.5,
            sent,
            removed,
            tree: Vec::new(),
            level: None,
            focused: true,
            copied: None,
        };
        window.frame(Vec::new());
        window.frame(Vec::new());
        window
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += self.step;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            focused: self.focused,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            app.logic(ui.ctx());
            app.draw(ui);
        });
        // No screen here to upload to; egui asserts in debug if textures are dropped unhandled.
        output.textures_delta.clear();
        for window in output.viewport_output.values() {
            for command in &window.commands {
                if let ViewportCommand::WindowLevel(level) = command {
                    self.level = Some(*level);
                }
            }
        }
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(words) = command {
                self.copied = Some(words.clone());
            }
        }
        if let Some(update) = output.platform_output.accesskit_update.take() {
            self.tree = update.nodes;
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.frame(Vec::new());
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for i in 1..=8 {
            let p = from + (to - from) * (i as f32 / 8.0);
            self.frame(vec![Event::PointerMoved(p)]);
        }
        self.button(to, false);
        // Two quiet frames: a change made on release shows in the next one.
        self.frame(Vec::new());
        self.frame(Vec::new());
    }

    fn click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.button(pos, true);
        self.button(pos, false);
        self.frame(Vec::new());
    }

    #[track_caller]
    fn rect_of(&self, id: Id) -> Rect {
        self.ctx.read_response(id).expect("widget on screen").rect
    }

    fn order(&self) -> Vec<String> {
        self.app
            .settings
            .stack
            .0
            .iter()
            .map(|p| p.effect.clone())
            .collect()
    }
}

#[test]
fn dragging_a_piece_reorders_and_dragging_it_out_takes_it_off() {
    let mut w = Window::new(1280.0, 800.0);
    let piece = |w: &Window, id: &str| w.rect_of(Id::unique(("piece", &id.to_string())));
    // Above the eye and the bar.
    let grip = |r: Rect| pos2(r.left() + 30.0, r.top() + 20.0);
    let (first, third) = (piece(&w, "seaside"), piece(&w, "glasses"));
    w.drag(grip(first), grip(third));
    assert_eq!(w.order(), ["hat", "glasses", "seaside", "warm"]);
    let hat = piece(&w, "hat");
    w.drag(grip(hat), grip(hat) - vec2(0.0, 300.0));
    assert_eq!(w.order(), ["glasses", "seaside", "warm"]);
}

#[test]
fn eye_and_strength_bar_work_and_a_click_opens_settings() {
    let mut w = Window::new(1280.0, 800.0);
    let id = Id::unique(("piece", &"hat".to_string()));
    let card = w.rect_of(id);
    w.click(w.rect_of(id.with("eye")).center());
    assert!(!w.app.settings.stack.0[1].on);
    let bar = w.rect_of(id.with("bar"));
    w.click(pos2(bar.center().x, bar.center().y));
    let strength = w.app.settings.stack.0[1].strength;
    assert!((strength - 0.5).abs() < 0.03, "{strength}");
    w.click(card.min + vec2(30.0, 20.0));
    assert_eq!(w.app.panel, Some(Panel::Effect("hat".into())));
    w.key(Key::Escape, Modifiers::NONE);
    assert_eq!(w.app.panel, None);
}

#[test]
fn keyboard_reaches_the_pieces_and_changes_them() {
    let mut w = Window::new(1280.0, 800.0);
    let id = Id::unique(("piece", &"hat".to_string()));
    let mut found = false;
    for _ in 0..60 {
        w.key(Key::Tab, Modifiers::NONE);
        if w.ctx.memory(|m| m.has_focus(id)) {
            found = true;
            break;
        }
    }
    assert!(found, "Tab never reached the second piece");
    w.key(Key::ArrowDown, Modifiers::NONE);
    assert!((w.app.settings.stack.0[1].strength - 0.95).abs() < 1e-3);
    w.key(Key::ArrowRight, Modifiers::COMMAND);
    assert_eq!(w.order()[2], "hat");
    w.ctx.memory_mut(|m| m.request_focus(id));
    w.frame(Vec::new());
    w.key(Key::Delete, Modifiers::NONE);
    assert_eq!(w.order(), ["seaside", "glasses", "warm"]);
}

#[test]
fn before_and_after_are_parted_by_a_line_that_is_dragged_and_closed() {
    let mut w = Window::new(1280.0, 800.0);
    assert!(!w.app.scene().compare);
    assert!(
        !w.has("Before and after"),
        "nothing over the picture at rest"
    );
    w.press("before-after");
    w.quiet();
    assert!(w.app.scene().compare);
    let line = w.rect_of(Id::unique("split")).center();
    // Anywhere on the line, not only on its handle; the picture itself stays where it is.
    let framing = w.app.settings.framing;
    let from = pos2(line.x, line.y - 150.0);
    w.drag(from, from + vec2(200.0, 0.0));
    let now = w.rect_of(Id::unique("split")).center();
    assert!((now.x - line.x - 200.0).abs() < 2.0, "{line:?} {now:?}");
    assert_eq!(w.app.settings.framing, framing);
    w.press("before-after");
    assert_eq!(w.app.split, None);
    w.press("before-after");
    w.key(Key::Escape, Modifiers::NONE);
    assert_eq!(w.app.split, None);
}

#[test]
fn a_dozen_worn_effects_stay_in_their_row_and_each_comes_off_with_one_press() {
    for size in [(960.0, 600.0), (1280.0, 800.0)] {
        let mut w = Window::new(size.0, size.1);
        let ids: Vec<String> = w
            .app
            .engine
            .catalog()
            .iter()
            .map(|e| e.id.clone())
            .collect();
        for id in ids.iter().take(12) {
            w.app.settings.stack.add(Piece::new(id));
        }
        w.quiet();
        let l = layout::layout(Rect::from_min_size(Pos2::ZERO, w.size));
        let worn = w.order();
        assert!(worn.len() >= 12);
        // The one put on last is in sight, and nothing lies over "Add effect".
        let last = Id::unique(("piece", worn.last().unwrap()));
        assert!(w.rect_of(last).width() > 100.0, "{:?}", w.rect_of(last));
        for id in &worn {
            let r = w.rect_of(Id::unique(("piece", id)));
            assert!(
                r.right() <= l.clear.left() || r.width() <= 0.0,
                "{id} {r:?}"
            );
        }
        w.click(w.rect_of(last.with("off")).center());
        assert_eq!(w.order(), worn[..worn.len() - 1]);
        // To the front with the arrow, and with the bar back to the end.
        for _ in 0..8 {
            w.press("Effects before");
        }
        assert_eq!(w.app.scroll, 0.0);
        let bar = w.rect_of(Id::unique("worn-bar"));
        w.drag(bar.left_center() + vec2(4.0, 0.0), bar.right_center());
        assert!(w.app.scroll > 300.0, "{}", w.app.scroll);
        // All off at once, and back with Undo.
        let worn = w.order();
        w.press("clear-all");
        assert!(w.order().is_empty());
        w.quiet();
        w.press("undo");
        assert_eq!(w.order(), worn);
    }
}

#[test]
fn the_mark_and_the_signature_show_who_made_it() {
    for id in ["mark", "signature"] {
        let mut w = Window::new(960.0, 600.0);
        w.press(id);
        w.quiet();
        assert!(w.app.about.is_some(), "{id}");
        w.press("about-close");
        assert!(w.app.about.is_none());
        w.press(id);
        w.key(Key::Escape, Modifiers::NONE);
        assert!(w.app.about.is_none());
    }
}

#[test]
fn a_dragged_picture_slider_takes_over_from_auto() {
    let mut w = Window::new(1280.0, 800.0);
    w.app.open(Some(Panel::Picture));
    w.frame(Vec::new());
    w.frame(Vec::new());
    let c = Control::Exposure;
    assert!(w.app.settings.picture.get(c).auto);
    let track = w.rect_of(Id::unique(("slider", c as usize)));
    w.drag(track.center(), pos2(track.right() - 8.0, track.center().y));
    let s = w.app.settings.picture.get(c);
    assert!(!s.auto && (s.value - 2.0).abs() < 0.05, "{s:?}");
    w.click(w.rect_of(Id::unique(("auto", c as usize))).center());
    assert!(w.app.settings.picture.get(c).auto);
    let sent = w.sent.borrow();
    assert!(
        sent.iter()
            .any(|m| matches!(m, Command::Scene(s) if !s.picture.get(c).auto))
    );
}

#[test]
fn the_picker_adds_with_keys_and_keeps_trying_private() {
    let mut w = Window::new(960.0, 600.0);
    let add = Id::unique("add");
    w.click(w.rect_of(add).center());
    assert!(w.app.picker.is_some());
    // The search box takes the focus in its first frame and holds the arrows from the next.
    w.frame(Vec::new());
    w.frame(Vec::new());
    w.key(Key::ArrowRight, Modifiers::NONE);
    w.key(Key::ArrowRight, Modifiers::NONE);
    let scene = w.app.scene();
    assert_eq!(
        scene.preview.as_ref().map(|p| p.effect.as_str()),
        Some("crown")
    );
    assert_eq!(scene.output_stack(), w.app.settings.stack);
    assert_eq!(scene.screen_stack().0.len(), 5);
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.order().last().map(String::as_str), Some("crown"));
    assert!(w.app.picker.is_some(), "stays open for more");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.picker.is_none());
}

#[test]
fn every_picker_tab_fits_the_smallest_window() {
    let mut w = Window::new(960.0, 600.0);
    let add = Id::unique("add");
    w.click(w.rect_of(add).center());
    w.frame(Vec::new());
    let names = std::iter::once("All")
        .chain(Group::ALL.map(Group::name))
        .chain(["Mine"]);
    let search = w.rect_of(Id::unique("search"));
    let mut left = search.right();
    for name in names {
        let chip = w.rect_of(Id::unique(("tab", name)));
        assert!(chip.left() > left, "{name}: {chip:?} {left}");
        left = chip.right();
    }
    assert!(left <= 960.0 - 22.0, "{left}");
    assert!(search.width() >= 90.0, "{search:?}");
}

#[test]
fn the_top_row_keeps_its_order_in_the_smallest_window() {
    // The longest words the row can carry.
    let mut w = Window::with(960.0, 600.0, |s| {
        s.on_air = true;
        s.needs_filter = true;
        s.obs = true;
        s.take = Some((
            crate::engine::record::Status {
                recorded: std::time::Duration::from_secs(3725),
                ..Default::default()
            },
            true,
        ));
    });
    let r = |w: &Window, id: &str| w.rect_of(Id::unique(id));
    let row = ["photo", "record", "hide", "air", "quit", "more"].map(|n| r(&w, n));
    assert!(row[0].left() >= 0.0);
    for pair in row.windows(2) {
        assert!(pair[0].right() <= pair[1].left(), "{pair:?}");
    }
    assert!(row[4].left() - row[3].right() >= 24.0, "Quit stands apart");
    let minimise = w.rect_of(Id::unique(("window", "Minimise")));
    assert!(minimise.left() - row[5].right() >= 16.0);
    assert_eq!(row[2].width(), 96.0);
    let quit = row[4];
    w.click(quit.center());
    assert!(w.app.quitting);
}

#[test]
fn the_menu_switches_starting_with_the_program() {
    let mut w = Window::new(960.0, 600.0);
    // A list takes two frames to know its size and find its place.
    w.click(w.rect_of(Id::unique("more")).center());
    w.frame(Vec::new());
    w.frame(Vec::new());
    let item = Id::unique(("item", "Start camera when NJ-Camera opens"));
    assert!(!w.app.settings.start_on_launch, "off by default");
    w.click(w.rect_of(item).center());
    assert!(w.app.settings.start_on_launch && !w.app.menu);
    w.click(w.rect_of(Id::unique("more")).center());
    w.frame(Vec::new());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.app.menu);
}

#[test]
fn without_our_camera_start_asks_to_install_and_never_says_on() {
    for size in [(960.0, 600.0), (1280.0, 800.0)] {
        // The fallback output: "installed", yet no program can find "NJ-Camera".
        let mut w = Window::with(size.0, size.1, |s| s.needs_filter = true);
        w.click(w.rect_of(Id::unique("air")).center());
        assert!(
            !w.sent
                .borrow()
                .iter()
                .any(|c| matches!(c, Command::OnAir(true))),
            "nothing is sent before the person chose"
        );
        assert!(
            w.ctx
                .read_response(Id::unique(("sheet", "Install camera")))
                .is_some()
        );
    }
}

#[test]
fn a_lost_webcam_offers_to_try_again_and_the_control_says_so() {
    let mut w = Window::with(960.0, 600.0, |s| {
        s.on_air = true;
        s.lost = Some(Lost::Busy);
    });
    w.click(w.rect_of(Id::unique("try-again")).center());
    assert!(w.sent.borrow().iter().any(|c| matches!(c, Command::Retry)));
    w.rect_of(Id::unique("choose-webcam"));
}

#[test]
fn it_never_starts_by_itself_unless_that_was_chosen() {
    let started = |w: &Window| {
        w.sent
            .borrow()
            .iter()
            .filter(|c| matches!(c, Command::OnAir(true)))
            .count()
    };
    let frame = |s: &mut Status| s.frame = 1;
    let mut w = Window::launched(960.0, 600.0, frame, |s| s.was_on = true);
    assert_eq!(started(&w), 0, "it was on last time: a strip, nothing sent");
    w.click(w.rect_of(Id::unique("strip-start")).center());
    assert_eq!(started(&w), 1);
    let w = Window::launched(960.0, 600.0, frame, |s| s.start_on_launch = true);
    assert_eq!(started(&w), 1, "chosen: once");
    let without = |s: &mut Status| {
        s.frame = 1;
        s.needs_filter = true;
    };
    let w = Window::launched(960.0, 600.0, without, |s| s.start_on_launch = true);
    assert_eq!(started(&w), 0, "nothing to start without the camera");
    assert!(!w.app.install_sheet, "and no question nobody asked for");
}

#[test]
fn the_install_sheet_offers_obs_by_name_and_keeps_the_focus() {
    let mut w = Window::with(960.0, 600.0, |s| (s.needs_filter, s.obs) = (true, true));
    w.click(w.rect_of(Id::unique("air")).center());
    w.frame(Vec::new());
    let inside =
        ["Install camera", "Not now", "Send through OBS instead"].map(|n| Id::unique(("sheet", n)));
    let mut reached = std::collections::HashSet::new();
    for _ in 0..12 {
        w.key(Key::Tab, Modifiers::NONE);
        if let Some(id) = w.ctx.memory(|m| m.focused()) {
            assert!(inside.contains(&id), "Tab left the sheet: {id:?}");
            reached.insert(id);
        }
    }
    assert_eq!(reached.len(), 3, "Tab reaches every button");
    w.click(w.rect_of(inside[2]).center());
    assert!(!w.app.install_sheet);
    assert!(
        w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::OnAir(true)))
    );
}

#[test]
fn tab_never_stops_on_a_backdrop() {
    for panel in [None, Some(Panel::Frame), Some(Panel::Picture)] {
        let mut w = Window::new(1280.0, 800.0);
        w.app.panel = panel.clone();
        w.frame(Vec::new());
        let backdrops = ["tray", "panel", "picker", "picture", "title-strip"].map(Id::unique);
        let mut stops = std::collections::HashSet::new();
        for _ in 0..120 {
            w.key(Key::Tab, Modifiers::NONE);
            if let Some(id) = w.ctx.memory(|m| m.focused()) {
                assert!(!backdrops.contains(&id), "{panel:?}: {id:?}");
                stops.insert(id);
            }
        }
        assert!(stops.len() > 10, "{panel:?}: {}", stops.len());
    }
}

/// A look, saved as the person would have it.
fn look(name: &str, effects: &[&str]) -> crate::model::Look {
    let mut pieces = crate::model::Stack::default();
    for e in effects {
        pieces.add(Piece::new(e));
    }
    crate::model::Look {
        name: name.into(),
        pieces,
        ..Default::default()
    }
}

impl Window {
    #[track_caller]
    fn press(&mut self, id: impl std::hash::Hash + Copy + std::fmt::Debug) {
        let at = self.rect_of(Id::unique(id)).center();
        self.click(at);
    }

    fn quiet(&mut self) {
        self.frame(Vec::new());
        self.frame(Vec::new());
    }

    fn wheel_by(&mut self, at: Pos2, down: f32) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, down),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        }]);
        for _ in 0..4 {
            self.frame(Vec::new());
        }
    }

    fn wheel(&mut self, at: Pos2, modifiers: Modifiers) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        }]);
        for _ in 0..4 {
            self.frame(Vec::new());
        }
    }
}

#[test]
fn custom_size_and_speed_are_two_clicks_away_in_the_smallest_window() {
    let mut w = Window::new(960.0, 600.0);
    w.press(("card", "Video"));
    w.quiet();
    let panel = w.rect_of(Id::unique("panel"));
    let custom = Id::unique(("quality", "Custom"));
    assert!(
        panel.contains_rect(w.rect_of(custom)),
        "in sight without scrolling: {:?} in {panel:?}",
        w.rect_of(custom)
    );
    w.press(("quality", "Custom"));
    w.quiet();
    for field in ["out-w", "out-h", "out-fps"] {
        assert!(panel.contains_rect(w.rect_of(Id::unique(field))), "{field}");
    }
}

#[test]
fn the_picture_never_lies_under_a_side_panel_and_the_wheel_is_careful() {
    for size in [(960.0, 600.0), (1280.0, 800.0)] {
        let mut w = Window::new(size.0, size.1);
        let middle = pos2(size.0 / 2.0, 200.0);
        w.wheel(middle, Modifiers::NONE);
        assert_eq!(w.app.settings.framing.zoom, 1.0, "no accidental zoom");
        w.wheel(middle, Modifiers::COMMAND);
        assert!(w.app.settings.framing.zoom > 1.0, "with Ctrl anywhere");
        w.press("zoom-reset");
        assert_eq!(w.app.settings.framing.zoom, 1.0);
        for panel in [Panel::Picture, Panel::Effect("hat".into()), Panel::Keys] {
            w.app.panel = Some(panel.clone());
            w.quiet();
            w.quiet();
            let covered = w.rect_of(Id::unique("panel"));
            let overlap = w.app.picture_at.intersect(covered);
            assert!(!overlap.is_positive(), "{panel:?} {size:?}: {overlap:?}");
        }
        w.app.panel = Some(Panel::Frame);
        w.quiet();
        w.wheel(pos2(size.0 - 100.0, 200.0), Modifiers::NONE);
        assert!(
            w.app.settings.framing.zoom > 1.0,
            "plain wheel with Video open"
        );
    }
}

/// The window with every built-in effect in its list.
fn full_library(width: f32, height: f32) -> Window {
    let pack = EffectPack::parse(include_str!("../../assets/starter-pack.json")).unwrap();
    let catalog = crate::engine::local::catalog(&crate::engine::local::library(&pack));
    assert!(catalog.len() >= 100, "{}", catalog.len());
    let mut w = Window::new(width, height);
    w.app.engine = Box::new(Fake {
        own: Vec::new(),
        removed: Rc::default(),
        catalog,
        status: w.app.engine.status().clone(),
        sent: w.sent.clone(),
    });
    w
}

#[test]
fn two_rows_of_eight_fit_and_only_the_rows_in_sight_are_drawn() {
    let mut w = full_library(960.0, 600.0);
    w.press("add");
    w.quiet();
    let listed = w.app.listed();
    let cell = |w: &Window, i: usize| w.rect_of(Id::unique(("try", &listed[i])));
    let picker = w.rect_of(Id::unique("picker"));
    // The last cell of All is "Add your own", so the first sixteen are effects.
    for i in 0..16 {
        assert!(picker.contains_rect(cell(&w, i)), "{i}: {:?}", cell(&w, i));
    }
    assert_eq!(cell(&w, 7).top(), cell(&w, 0).top());
    assert_eq!(cell(&w, 8).left(), cell(&w, 0).left());
    assert!(cell(&w, 0).width() >= 96.0);
    assert!(
        w.app.thumbs.len() <= 16 + 8 + w.app.settings.stack.0.len(),
        "stills are asked for only where seen: {}",
        w.app.thumbs.len()
    );
    // The header: search, groups, the switch and Done, in one row without touching.
    let names = std::iter::once("All")
        .chain(Group::ALL.map(Group::name))
        .chain(["Mine"]);
    let mut left = w.rect_of(Id::unique("search")).right();
    assert!(w.rect_of(Id::unique("search")).width() >= 90.0);
    for r in names
        .map(|n| w.rect_of(Id::unique(("tab", n))))
        .chain(["share", "done"].map(|n| w.rect_of(Id::unique(n))))
    {
        assert!(r.left() >= left, "{r:?} {left}");
        left = r.right();
    }
    assert!(left <= picker.right());
    w.press("done");
    assert!(w.app.picker.is_none());
}

#[test]
fn a_worn_effect_is_removed_by_a_click_and_undo_brings_it_back() {
    let mut w = Window::new(1280.0, 800.0);
    let worn = w.order();
    w.app.settings.history.clear();
    w.press("add");
    w.quiet();
    w.press(("try", &"seaside".to_string()));
    assert!(!w.order().contains(&"seaside".to_string()));
    w.quiet();
    w.press("undo");
    assert_eq!(w.order(), worn);
    w.press("done");
    // Dragged out of the tray.
    let hat = w.rect_of(Id::unique(("piece", &"hat".to_string())));
    let grip = hat.min + vec2(30.0, 20.0);
    w.drag(grip, grip - vec2(0.0, 300.0));
    assert_eq!(w.order().len(), 3);
    w.press("undo");
    assert_eq!(w.order(), worn);
    // It is offered for 8 seconds.
    w.drag(grip, grip - vec2(0.0, 300.0));
    for _ in 0..20 {
        w.frame(Vec::new());
    }
    assert!(w.app.offer.is_none());
}

#[test]
fn resets_using_a_look_and_deleting_one_can_be_undone() {
    let mut w = Window::new(1280.0, 800.0);
    // Adjust, by its key.
    let by_hand = w.app.settings.picture;
    w.key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_ne!(w.app.settings.picture, by_hand);
    w.quiet();
    w.press("undo");
    assert_eq!(w.app.settings.picture, by_hand);
    // A look used over effects that are saved nowhere.
    w.app.settings.looks = vec![look("Plain", &["warm"])];
    let worn = w.app.settings.stack.clone();
    w.quiet();
    w.press(("worn-look", 0_usize));
    assert_eq!(w.order(), ["warm"]);
    w.quiet();
    w.press("undo");
    assert_eq!(w.app.settings.stack, worn);
    // Its list: delete.
    w.press(("look-more", 0_usize));
    w.quiet();
    w.press(("item", "Delete"));
    assert!(w.app.settings.looks.is_empty());
    w.quiet();
    w.press("undo");
    assert_eq!(w.app.settings.looks.len(), 1);
    // Rename.
    w.press(("look-more", 0_usize));
    w.quiet();
    w.press(("item", "Rename"));
    w.quiet();
    w.frame(vec![Event::Text(" one".into())]);
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.app.settings.looks[0].name, "Plain one");
}

#[test]
fn the_looks_row_is_there_whenever_something_is_worn() {
    let mut w = Window::new(960.0, 600.0);
    w.app.settings.looks_open = false;
    w.quiet();
    assert!(w.app.looks_shown());
    w.app.settings.stack.0.clear();
    assert!(!w.app.looks_shown());
}

#[test]
fn the_new_keys_work_in_the_window() {
    let mut w = Window::new(1280.0, 800.0);
    let all = Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT;
    w.key(Key::A, all);
    assert!(
        w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::OnAir(true)))
    );
    let by_hand = w.app.settings.picture;
    w.key(Key::R, all);
    assert!(w.app.record_open, "record, not a reset of Adjust");
    assert_eq!(w.app.settings.picture, by_hand);
    w.key(Key::F, Modifiers::COMMAND);
    assert!(w.app.picker.is_some());
}

#[test]
fn small_targets_are_large_enough() {
    let mut w = Window::new(1280.0, 800.0);
    let id = Id::unique(("piece", &"hat".to_string()));
    assert!(w.rect_of(id.with("eye")).width() >= 32.0);
    assert!(w.rect_of(id.with("bar")).height() >= 24.0);
    w.app.open(Some(Panel::Picture));
    w.quiet();
    let auto = w.rect_of(Id::unique(("auto", 0_usize)));
    assert!(auto.height() >= 36.0, "{auto:?}");
    assert_eq!(w.rect_of(Id::unique("panel")).width(), 360.0);
}

#[test]
fn the_tags_of_the_pointed_effect_are_links_and_leave_with_the_pointer() {
    let mut w = full_library(1280.0, 800.0);
    w.press("add");
    w.quiet();
    let first = w.app.listed()[0].clone();
    let cell = w.rect_of(Id::unique(("try", &first)));
    w.frame(vec![Event::PointerMoved(cell.center())]);
    w.quiet();
    w.quiet();
    let links = w.ctx.memory(|m| m.area_rect(Id::unique("tag-links")));
    let links = links.expect("tags shown");
    assert!(
        links.top() >= cell.bottom() - 1.0,
        "under the name: {links:?}"
    );
    w.click(links.left_center() + vec2(16.0, 0.0));
    assert!(
        !w.app.picker.as_ref().unwrap().search.is_empty(),
        "a search"
    );
    w.frame(vec![Event::PointerMoved(pos2(5.0, 5.0))]);
    w.quiet();
    assert!(w.app.picker.as_ref().unwrap().tags.is_none());
}

#[test]
fn an_added_look_can_be_undone() {
    let file = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("undo-import-look.json");
    std::fs::write(&file, picker::look_to_json(&look("Given", &["warm"]))).unwrap();
    let mut w = Window::new(1280.0, 800.0);
    let before = w.app.settings.looks.len();
    w.app.add_paths(vec![file.clone()]);
    assert_eq!(w.app.settings.looks.len(), before + 1);
    // A list over the window takes two frames to know its size and find its place.
    w.quiet();
    w.quiet();
    w.press("undo");
    assert_eq!(w.app.settings.looks.len(), before);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn one_panel_at_a_time_in_the_smallest_window() {
    let mut w = Window::new(960.0, 600.0);
    w.press("record");
    w.quiet();
    assert!(w.app.record_bar_shown());
    w.press(("card", "Video"));
    w.quiet();
    assert!(!w.app.record_bar_shown());
    w.press("record");
    w.press("record");
    assert!(w.app.panel.is_none() || !w.app.record_bar_shown());
}

fn taking(seconds: u64, paused: bool) -> Option<(crate::engine::record::Status, bool)> {
    let recorded = std::time::Duration::from_secs(seconds);
    let take = crate::engine::record::Status {
        recorded,
        ..Default::default()
    };
    Some((take, paused))
}

#[test]
fn the_mini_window_and_the_icon_say_the_state() {
    use crate::corner::{Badge, Mark};
    let mut s = Status::default();
    let said = |s: &Status| (air::state(s), air::mark(s).badge);
    assert_eq!(said(&s), ("Camera off".into(), Badge::None));
    s.on_air = true;
    assert_eq!(said(&s), ("Camera on".into(), Badge::On));
    s.hidden = true;
    assert_eq!(said(&s), ("Hidden".into(), Badge::Still));
    s.take = taking(65, false);
    assert_eq!(
        said(&s),
        ("Hidden, recording 1:05".into(), Badge::Recording)
    );
    s.take = taking(65, true);
    let mark: Mark = air::mark(&s);
    assert_eq!(mark.tip, "NJ-Camera: Hidden, recording paused 1:05");
    for size in [(440.0, 280.0), (520.0, 340.0)] {
        let mut w = Window::with(size.0, size.1, |s| {
            (s.on_air, s.hidden) = (true, true);
            s.take = taking(65, false);
        });
        w.app.small = true;
        w.frame(Vec::new());
        let state = w.rect_of(Id::unique("small-state"));
        assert!(state.left() > 0.0 && state.right() < size.0, "it fits");
    }
}

#[test]
fn hide_me_from_the_icon_hides() {
    let mut w = Window::new(960.0, 600.0);
    w.app.asked.lock().unwrap().push(crate::corner::Ask::Hide);
    w.frame(Vec::new());
    let sent = w.sent.borrow();
    assert!(sent.iter().any(|c| matches!(c, Command::ToggleHide)));
}

#[test]
fn a_photo_is_named_like_a_video_and_its_words_offer_to_show_it() {
    let mut w = Window::new(960.0, 600.0);
    w.click(w.rect_of(Id::unique("photo")).center());
    let named = w.sent.borrow().iter().any(|c| {
        matches!(c, Command::Photo(p) if p.file_name().is_some_and(|n| {
            let n = n.to_string_lossy();
            n.starts_with("NJ-Camera 2") && n.ends_with(".png")
        }))
    });
    assert!(named);
    // "Show" opens Explorer, so it is only looked for, never pressed.
    let show = |words: &'static str| {
        let mut w = Window::with(960.0, 600.0, |s| {
            s.note = Some(words.into());
            s.photo = Some(PathBuf::from("a.png"));
        });
        w.frame(Vec::new());
        w.ctx.read_response(Id::unique("photo-show")).is_some()
    };
    assert!(show("Photo saved: a.png"));
    assert!(!show("Video saved: a.mp4"), "other words offer no photo");
}

#[test]
fn the_record_bar_lists_earlier_takes() {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("past-ui-test");
    std::fs::create_dir_all(&dir).unwrap();
    for minute in 0..7 {
        let name = format!("NJ-Camera 2026-12-24 11.0{minute}.mp4");
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    let mut w = Window::new(1280.0, 800.0);
    w.app.videos.clone_from(&dir);
    w.app.record_open = true;
    w.frame(Vec::new());
    w.frame(Vec::new());
    let open = |w: &Window, i: usize| {
        w.ctx
            .read_response(Id::unique(("past", "Open", i)))
            .is_some()
    };
    assert!((0..5).all(|i| open(&w, i)) && !open(&w, 5), "five at most");
    assert!(
        w.ctx
            .read_response(Id::unique(("past", "Show", 0usize)))
            .is_some()
    );
}

#[test]
fn not_working_is_one_click_from_the_help() {
    for size in [(960.0, 600.0), (1280.0, 800.0)] {
        let mut w = Window::new(size.0, size.1);
        w.app.help = true;
        w.frame(Vec::new());
        w.frame(Vec::new());
        // A sheet takes one frame more than a list to reach the middle.
        w.frame(Vec::new());
        w.click(w.rect_of(Id::unique("help-trouble")).center());
        assert!(w.app.trouble && w.app.help);
        w.click(w.rect_of(Id::unique("help-trouble")).center());
        assert!(!w.app.trouble, "and back");
        w.click(w.rect_of(Id::unique("help-close")).center());
        assert!(!w.app.help);
    }
}

#[test]
fn calls_or_streaming_lead_to_the_apps_steps_once() {
    let uses = |calls, stream, look| crate::settings::Uses {
        calls,
        stream,
        look,
        ..Default::default()
    };
    let mut w = Window::new(960.0, 600.0);
    w.app.answer(Some(uses(false, false, true)));
    assert!(w.app.app_steps.is_none(), "nothing to lead to");
    w.app.answer(None);
    assert!(w.app.app_steps.is_none() && !w.app.settings.app_steps_shown);
    w.app.answer(Some(uses(true, true, false)));
    assert_eq!(w.app.app_steps, Some((vec![1, 2, 3, 0], 1)));
    for _ in 0..3 {
        w.frame(Vec::new());
    }
    w.click(w.rect_of(Id::unique(("steps", "OBS"))).center());
    assert_eq!(w.app.app_steps.as_ref().unwrap().1, 0);
    w.click(w.rect_of(Id::unique(("steps", "Skip"))).center());
    assert!(w.app.app_steps.is_none());
    w.app.answer(Some(uses(true, false, false)));
    assert!(w.app.app_steps.is_none(), "shown once");
    assert!(
        !w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::OnAir(true))),
        "it starts nothing"
    );
    let mut w = Window::new(960.0, 600.0);
    w.app.answer(Some(uses(false, true, false)));
    assert_eq!(w.app.app_steps, Some((vec![0], 0)));
    w.frame(Vec::new());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.app_steps.is_none());
}

#[test]
fn the_name_box_of_a_look_covers_no_other_look() {
    let mut w = Window::launched(
        960.0,
        600.0,
        |_| {},
        |s| {
            s.looks = vec![look("A", &["hat"]), look("B", &["warm"])];
        },
    );
    w.app.renaming = Some((0, "A".into()));
    w.frame(Vec::new());
    w.frame(Vec::new());
    let name = w.rect_of(Id::unique("rename"));
    let next = w.rect_of(Id::unique(("worn-look", 1usize)));
    assert!(name.right() <= next.left(), "{name:?} {next:?}");
}

/// Only Delete in a look's own list takes a saved look away.
#[test]
fn no_key_and_no_start_takes_a_saved_look_away() {
    let held = [
        Modifiers::NONE,
        Modifiers::SHIFT,
        Modifiers::COMMAND,
        Modifiers::ALT,
        Modifiers::CTRL | Modifiers::SHIFT,
        Modifiers::CTRL | Modifiers::ALT,
    ];
    for modifiers in held {
        for key in Key::ALL {
            let mut w = Window::launched(
                1280.0,
                800.0,
                |_| {},
                |s| {
                    s.stack = crate::model::Stack::default();
                    s.looks = vec![look("My look 1", &["warm"])];
                },
            );
            w.click(w.rect_of(Id::unique("air")).center());
            w.key(*key, modifiers);
            w.key(Key::Space, Modifiers::NONE);
            assert_eq!(w.app.settings.looks.len(), 1, "{modifiers:?} {key:?}");
        }
    }
}

impl Window {
    /// The node of this name, as a screen reader finds it.
    fn node(&self, name: &str) -> (NodeId, &Node) {
        let found = self.tree.iter().find(|(_, n)| n.label() == Some(name));
        let names: Vec<_> = self.tree.iter().filter_map(|(_, n)| n.label()).collect();
        let (id, node) = found.unwrap_or_else(|| panic!("no {name} among {names:?}"));
        (*id, node)
    }

    /// Words on the window, which egui gives a screen reader as a label's value.
    fn said(&self, words: &str) -> bool {
        self.tree
            .iter()
            .any(|(_, n)| n.label() == Some(words) || n.value() == Some(words))
    }

    fn has(&self, name: &str) -> bool {
        self.tree.iter().any(|(_, n)| n.label() == Some(name))
    }

    fn ask(&mut self, name: &str, action: Act, data: Option<ActionData>) {
        let target_node = self.node(name).0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data,
        })]);
        self.quiet();
        self.quiet();
    }

    /// Everything that takes the keys, or is a button, box or slider, says what it is.
    fn all_named(&self, view: &str) -> usize {
        let mut controls = 0;
        for (_, n) in &self.tree {
            let control = n.supports_action(Act::Focus)
                || matches!(n.role(), Role::Button | Role::CheckBox | Role::Slider);
            if control && n.role() != Role::Window {
                controls += 1;
                let name = n.label().unwrap_or_default();
                assert!(!name.trim().is_empty(), "{view}: unnamed {n:?}");
            }
        }
        controls
    }
}

#[test]
fn a_screen_reader_finds_every_control_by_name_in_every_view() {
    type Open = fn(&mut Window);
    let views: [(&str, &str, Open); 15] = [
        ("main", "Hide me", |_| {}),
        ("video", "Custom", |w| {
            w.app.panel = Some(Panel::Frame);
            (w.app.advanced, w.app.presets) = (true, true);
        }),
        ("adjust", "Reset all to Auto", |w| {
            w.app.panel = Some(Panel::Picture)
        }),
        ("effect", "Remove", |w| {
            w.app.panel = Some(Panel::Effect("hat".into()))
        }),
        ("shortcuts", "Reset shortcuts", |w| {
            w.app.panel = Some(Panel::Keys)
        }),
        ("list", "Done", |w| w.app.toggle_picker(&w.ctx.clone())),
        ("menu", "Mini window", |w| w.app.menu = true),
        ("record", "Start recording", |w| w.app.record_open = true),
        ("install", "Install camera", |w| w.app.install_sheet = true),
        ("question", "Skip", |w| w.app.ask = true),
        ("help", "Not working?", |w| w.app.help = true),
        ("mini", "Full window", |w| w.app.small = true),
        ("status", "Copy", |w| w.app.status_open = true),
        ("surprise", "Again", |w| {
            w.app.toggle_picker(&w.ctx.clone());
            w.app.surprise_me();
        }),
        ("slow", "Keep it", |w| {
            w.app.shown_slow = Some(crate::engine::Slow {
                effect: Some("hat".into()),
                saves: 0.3,
            });
        }),
    ];
    for (view, known, open) in views {
        let mut w = Window::new(1280.0, 800.0);
        open(&mut w);
        for _ in 0..4 {
            w.quiet();
        }
        assert!(w.all_named(view) >= 3, "{view}: the tree is empty");
        assert!(w.has(known), "{view}: no {known}");
    }
    let w = Window::new(1280.0, 800.0);
    for name in [
        "Photo", "Record", "Hide me", "Menu", "Quit", "Close", "Video",
    ] {
        w.node(name);
    }
    let hat = w.app.engine.info("hat").unwrap().name.clone();
    let value = w.node(&hat).1.value().unwrap_or_default().to_owned();
    assert!(value.starts_with("Strength 100"), "{value}");
    w.node(&format!("{hat} strength"));
    w.node(&format!("Switch off {hat}"));
}

#[test]
fn a_screen_reader_hears_states_and_values_and_can_act() {
    use crate::model::Control;
    let mut w = Window::new(1280.0, 800.0);
    w.ask("Hide me", Act::Click, None);
    assert!(
        w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::ToggleHide))
    );
    w.app.panel = Some(Panel::Frame);
    w.quiet();
    w.quiet();
    let was = w.app.settings.framing.mirror;
    let state = |w: &Window| w.node("Mirror").1.toggled();
    assert_eq!(
        state(&w),
        Some(if was { Toggled::True } else { Toggled::False })
    );
    w.ask("Mirror", Act::Click, None);
    assert_eq!(w.app.settings.framing.mirror, !was);
    assert_eq!(
        state(&w),
        Some(if was { Toggled::False } else { Toggled::True })
    );
    w.app.panel = Some(Panel::Picture);
    w.quiet();
    w.quiet();
    let (lo, hi, _) = Control::Tint.range();
    let tint = w.node("Tint").1;
    assert_eq!(tint.min_numeric_value(), Some(f64::from(lo)));
    assert_eq!(tint.max_numeric_value(), Some(f64::from(hi)));
    w.ask(
        "Tint",
        Act::SetValue,
        Some(ActionData::NumericValue(f64::from(hi))),
    );
    assert_eq!(w.app.settings.picture.get(Control::Tint).value, hi);
    assert_eq!(w.node("Tint").1.numeric_value(), Some(f64::from(hi)));
    // No microphone: the switch is there and says it cannot be used.
    w.app.panel = None;
    w.app.record_open = true;
    w.quiet();
    w.quiet();
    assert!(w.node("Record sound").1.is_disabled());
    assert!(!w.node("With effects").1.is_disabled());
}

/// A recording on its way out, without the person's Recycle Bin.
fn fake_bin(path: &std::path::Path) -> Result<(), String> {
    std::fs::rename(path, path.with_extension("binned")).map_err(|e| e.to_string())
}

fn takes(folder: &str, count: u32) -> PathBuf {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(folder);
    let _ = std::fs::remove_dir_all(&dir); // sabotage-ok: the test's own folder, beside its program
    std::fs::create_dir_all(&dir).unwrap();
    for minute in 0..count {
        let name = format!("NJ-Camera 2026-12-24 12.0{minute}.mp4");
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    dir
}

#[test]
fn a_removed_recording_goes_to_the_bin_only_when_undo_has_passed() {
    let dir = takes("doomed-take", 2);
    let file = dir.join("NJ-Camera 2026-12-24 12.00.mp4");
    let mut w = Window::with(1280.0, 800.0, |_| {});
    w.app.bin = fake_bin;
    w.app.delete_take(&file);
    w.quiet();
    w.quiet();
    assert!(file.exists(), "nothing on disk yet");
    w.press("undo");
    for _ in 0..30 {
        w.quiet();
    }
    assert!(file.exists(), "taken back");
    w.app.delete_take(&file);
    for _ in 0..30 {
        w.quiet();
    }
    assert!(!file.exists() && file.with_extension("binned").exists());
    // Closing the program does not wait out the eight seconds.
    let file = dir.join("NJ-Camera 2026-12-24 12.01.mp4");
    w.app.delete_take(&file);
    drop(w);
    assert!(!file.exists() && file.with_extension("binned").exists());
}

#[test]
fn a_removed_file_of_your_own_comes_back_with_undo() {
    let mut w = Window::new(1280.0, 800.0);
    w.app.settings.favorites = vec!["warm".into()];
    let worn = w.order();
    let own = |w: &Window| w.app.engine.own().first().cloned();
    w.app.remove_added(own(&w).unwrap());
    w.quiet();
    w.quiet();
    assert!(!w.order().contains(&"warm".into()) && w.removed.borrow().is_empty());
    w.press("undo");
    assert_eq!(w.order(), worn);
    assert_eq!(w.app.settings.favorites, ["warm"]);
    w.app.remove_added(own(&w).unwrap());
    for _ in 0..30 {
        w.quiet();
    }
    assert_eq!(*w.removed.borrow(), ["mine"]);
}

#[test]
fn a_slider_set_back_by_a_double_click_can_be_taken_back() {
    use crate::model::Control;
    let mut w = Window::new(1280.0, 800.0);
    w.app.settings.picture.set_manual(Control::Tint, 40.0);
    let by_hand = w.app.settings.picture;
    w.app.panel = Some(Panel::Picture);
    w.quiet();
    w.quiet();
    let name = w
        .rect_of(Id::unique(("name", Control::Tint as usize)))
        .center();
    let double = |w: &mut Window| {
        w.step = 0.05;
        w.click(name);
        w.click(name);
        w.step = 0.5;
        w.quiet();
        w.quiet();
    };
    double(&mut w);
    assert_ne!(w.app.settings.picture, by_hand, "set back");
    w.press("undo");
    assert_eq!(w.app.settings.picture, by_hand, "and back again");
}

#[test]
fn every_recording_row_is_in_sight_in_the_smallest_window() {
    use crate::engine::record::{MicState, Microphone};
    let dir = takes("rows-in-sight", 6);
    let saved = dir.join("NJ-Camera 2026-12-24 12.05.mp4");
    for (saved, microphone) in [(None, true), (Some(saved), true), (None, false)] {
        let just = saved.is_some();
        let mut w = Window::with(960.0, 600.0, |s| {
            s.saved.clone_from(&saved);
            if microphone {
                s.microphone = MicState::Available(Microphone {
                    id: "one".into(),
                    name: "A microphone".into(),
                });
            }
        });
        w.app.videos.clone_from(&dir);
        w.app.settings.record_sound = true;
        w.app.record_open = true;
        for _ in 0..4 {
            w.quiet();
        }
        let bar = w.rect_of(Id::unique("record-bar"));
        let last = if just { 3usize } else { 4 };
        let row = w.rect_of(Id::unique(("past", "Show", last)));
        assert!(
            row.bottom() <= bar.bottom() - 8.0,
            "saved {just}: {row:?} {bar:?}"
        );
        if just {
            w.node("Delete 2026-12-24 12.05");
        }
    }
}

#[test]
fn opening_and_closing_take_their_time_only_when_windows_allows() {
    for (motion, least, most) in [(0.16, 0.12, 0.18), (0.0, 0.0, 0.0)] {
        let mut w = Window::new(960.0, 600.0);
        w.app.motion = motion;
        w.quiet();
        w.quiet();
        let got = w.ctx.global_style().animation_time;
        assert!(got >= least && got <= most, "{got}");
    }
}

#[test]
fn only_the_mini_window_is_kept_on_top() {
    use egui::WindowLevel::{AlwaysOnTop, Normal};
    // Settings as the old "On top" button left them.
    let old = crate::settings::parse(br#"{"version":2,"on_top":true}"#).unwrap();
    assert!(old.mini_on_top);
    let mut w = Window::launched(1280.0, 800.0, |_| {}, |s| *s = old);
    assert_eq!(w.level, None, "a full window is never told to stay on top");
    w.app.set_small(&w.ctx.clone(), true);
    w.quiet();
    assert_eq!(w.level, Some(AlwaysOnTop));
    w.press("small-on-top");
    w.quiet();
    assert_eq!((w.level, w.app.settings.mini_on_top), (Some(Normal), false));
    w.press("small-on-top");
    w.quiet();
    assert_eq!(w.level, Some(AlwaysOnTop));
    w.app.set_small(&w.ctx.clone(), false);
    w.quiet();
    assert_eq!(w.level, Some(Normal));
    w.app.menu = true;
    for _ in 0..3 {
        w.quiet();
    }
    assert!(!w.has("Keep on top"));
}

/// A screen too small for the window, or the first frames at a larger scale, must not end the
/// program.
#[test]
fn no_view_panics_below_the_least_size() {
    for (width, height) in [(640.0, 400.0), (480.0, 300.0)] {
        for view in 0..9 {
            let mut w = Window::new(width, height);
            match view {
                0 => w.app.toggle_picker(&w.ctx.clone()),
                1 => w.app.panel = Some(Panel::Frame),
                2 => w.app.panel = Some(Panel::Picture),
                3 => w.app.panel = Some(Panel::Keys),
                4 => w.app.record_open = true,
                5 => w.app.install_sheet = true,
                6 => w.app.ask = true,
                7 => w.app.about = Some(0.0),
                _ => w.app.help = true,
            }
            for _ in 0..4 {
                w.quiet();
            }
        }
    }
}

/// A key held down, or let go.
fn held(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn the_plain_webcam_shows_only_while_c_or_the_button_is_held() {
    let mut w = Window::new(1280.0, 800.0);
    let plain = |w: &Window| w.app.scene().hold_plain;
    w.frame(vec![held(Key::C, true, Modifiers::NONE)]);
    w.quiet();
    assert!(plain(&w), "held");
    assert!(w.said("Your plain webcam. Only you see this."));
    assert_eq!(w.app.split, None, "C does not open the line");
    w.frame(vec![held(Key::C, false, Modifiers::NONE)]);
    w.quiet();
    assert!(!plain(&w), "let go");

    // The window loses the keyboard while it is held: let go, and it stays let go.
    w.frame(vec![held(Key::C, true, Modifiers::NONE)]);
    assert!(plain(&w));
    w.focused = false;
    w.quiet();
    assert!(!plain(&w), "another window has the keyboard");
    w.focused = true;
    w.quiet();
    assert!(!plain(&w), "it does not come back by itself");
    w.frame(vec![held(Key::C, false, Modifiers::NONE)]);

    // With Ctrl it is another key, and in a text field it is a letter.
    w.frame(vec![held(Key::C, true, Modifiers::COMMAND)]);
    assert!(!plain(&w));
    w.frame(vec![held(Key::C, false, Modifiers::COMMAND)]);
    w.app.panel = Some(Panel::Effect("glasses".into()));
    w.app.settings.stack.add(Piece::new("glasses"));
    w.quiet();
    w.quiet();
    w.press(("words", "glasses", "First line"));
    w.frame(vec![held(Key::C, true, Modifiers::NONE)]);
    assert!(!plain(&w), "typing");
    w.frame(vec![held(Key::C, false, Modifiers::NONE)]);

    // The button: down shows, up hides.
    let mut w = Window::new(1280.0, 800.0);
    let at = w.rect_of(Id::unique("compare")).center();
    w.frame(vec![Event::PointerMoved(at)]);
    w.button(at, true);
    w.quiet();
    assert!(plain(&w), "pressed and held");
    w.button(at, false);
    w.quiet();
    assert!(!plain(&w));
    // Nothing worn or adjusted: nothing to compare.
    w.app.settings.stack.0.clear();
    w.app.settings.picture.all_auto();
    w.quiet();
    assert!(!w.has("Hold to compare"));
}

#[test]
fn a_look_keeps_zoom_and_light_only_when_asked_and_one_undo_brings_all_back() {
    use crate::model::Control;
    let mut w = Window::new(1280.0, 800.0);
    w.app.settings.looks = vec![look("Near", &["warm"])];
    w.app.settings.stack = look("x", &["warm"]).pieces;
    w.app.settings.framing.zoom = 1.5;
    w.app.settings.picture.set_manual(Control::Contrast, 0.5);
    w.quiet();
    w.press(("look-more", 0_usize));
    w.quiet();
    assert!(w.said("Holds 1 effect"), "what it holds is said");
    w.press(("item", "Also keep zoom"));
    w.quiet();
    assert!(w.app.look_menu.is_some(), "a tick leaves the list open");
    assert!(w.said("Holds 1 effect and zoom 1.5"));
    w.press(("item", "Also keep light"));
    w.quiet();
    assert!(w.said("Holds 1 effect, zoom 1.5 and light"));
    let kept = w.app.settings.looks[0].clone();
    assert!(kept.framing.is_some() && kept.picture.is_some());
    w.key(Key::Escape, Modifiers::NONE);

    // Other effects, zoom and light; the look changes all three, and one Undo all three.
    w.app.settings.stack = look("y", &["hat"]).pieces;
    w.app.settings.framing.zoom = 1.0;
    w.app.settings.picture.all_auto();
    let before = w.app.settings.clone();
    w.app.wear_look(0);
    w.quiet();
    assert_eq!(w.order(), ["warm"]);
    assert!((w.app.settings.framing.zoom - 1.5).abs() < 0.01);
    assert_eq!(w.app.settings.picture, kept.picture.unwrap());
    // The bar finds its place in the frame after it first shows.
    w.quiet();
    w.press("undo");
    assert_eq!(w.app.settings.stack, before.stack);
    assert_eq!(w.app.settings.framing, before.framing);
    assert_eq!(w.app.settings.picture, before.picture);

    // The same effects already worn: the zoom is still put on.
    w.app.settings.stack = look("z", &["warm"]).pieces;
    w.app.wear_look(0);
    assert!((w.app.settings.framing.zoom - 1.5).abs() < 0.01);

    // With Enhance on, switching it off later keeps the look's light.
    w.app.settings.picture.all_auto();
    w.app.toggle_enhance();
    w.app.wear_look(0);
    w.app.toggle_enhance();
    assert_eq!(w.app.settings.picture, kept.picture.unwrap());

    // Unticking can be taken back.
    w.quiet();
    w.press(("look-more", 0_usize));
    w.quiet();
    w.press(("item", "Also keep zoom"));
    w.quiet();
    assert!(w.app.settings.looks[0].framing.is_none());
    w.press("undo");
    assert_eq!(w.app.settings.looks[0], kept);
}

#[test]
fn status_says_it_in_words_and_copies_the_report() {
    let mut w = Window::with(960.0, 600.0, |s| {
        s.on_air = true;
        s.camera = Some("Anna's phone".into());
        s.mode = Some(crate::engine::Mode {
            width: 1280,
            height: 720,
            fps: 30,
        });
        s.sent = s.mode;
        s.readers = vec!["Discord".into()];
        s.dropped = 12;
        s.picture_ms = 8.25;
        s.webcam_fps = 29.8;
    });
    w.press("more");
    w.frame(Vec::new());
    w.frame(Vec::new());
    w.press(("item", "Status"));
    w.quiet();
    assert!(w.app.status_open);
    assert!(w.said("Sent to apps: Others get your picture. 1280 × 720, 30 a second"));
    assert!(w.said("Programs: Discord"));
    assert!(w.said("Time per picture: Fast enough. 8.2 ms each, 33 ms to spare for one"));
    w.press("status-copy");
    let copied = w.copied.clone().expect("copied");
    assert!(copied.contains("Programs: Discord"), "{copied}");
    assert!(!copied.contains("Anna"), "no names of people: {copied}");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.app.status_open);
}

#[test]
fn a_slow_effect_is_named_and_removed_only_when_asked() {
    let slow = |effect: Option<&str>| crate::engine::Slow {
        effect: effect.map(str::to_owned),
        saves: 0.35,
    };
    let mut w = Window::with(960.0, 600.0, |s| {
        s.slow = Some(crate::engine::Slow {
            effect: Some("hat".into()),
            saves: 0.35,
        });
    });
    let name = w.app.engine.info("hat").unwrap().name.clone();
    let words = format!("{name} is slowing your picture. Removing it saves about 35%.");
    assert!(w.said(&words));
    let worn = w.order();
    assert!(worn.contains(&"hat".to_owned()), "never by itself");
    w.press(("slow-answer", "Remove"));
    w.quiet();
    assert!(!w.order().contains(&"hat".to_owned()));
    let told = |w: &Window| {
        w.sent
            .borrow()
            .iter()
            .filter(|c| matches!(c, Command::SlowSeen))
            .count()
    };
    assert_eq!(told(&w), 1);
    w.press("undo");
    w.quiet();
    assert_eq!(w.order(), worn);
    assert!(!w.said(&words), "answered, so it does not come back");

    // A busy PC blames no effect.
    w.app.shown_slow = Some(slow(None));
    w.quiet();
    assert!(w.said("Your PC is busy. So pictures arrive late. No effect is to blame."));
    w.press(("slow-answer", "OK"));
    w.quiet();
    assert_eq!(told(&w), 2);
    // One that names an effect no longer worn says nothing.
    w.app.shown_slow = Some(slow(Some("crown")));
    w.quiet();
    assert!(w.tree.iter().all(|(_, n)| n.label() != Some("Keep it")));
}

#[test]
fn surprise_me_is_tried_then_kept_drawn_again_or_put_back() {
    let mut w = Window::new(960.0, 600.0);
    let worn = w.order();
    w.app.toggle_picker(&w.ctx.clone());
    w.quiet();
    w.press("surprise-me");
    w.quiet();
    let scene = w.app.scene();
    assert_eq!(scene.surprise.len(), 2);
    assert!(!scene.share_preview, "private unless sharing is on");
    assert_eq!(w.order(), worn, "only tried");
    let first = scene.surprise.clone();
    w.press(("surprise", "Again"));
    w.quiet();
    assert_ne!(w.app.scene().surprise, first);
    w.press(("surprise", "Undo"));
    w.quiet();
    assert!(w.app.scene().surprise.is_empty());
    assert_eq!(w.order(), worn);

    // Kept: added on top, nothing taken off, and Undo takes it back.
    w.press("surprise-me");
    w.quiet();
    let tried: Vec<String> = w.app.surprise.iter().map(|p| p.effect.clone()).collect();
    w.press(("surprise", "Keep"));
    w.quiet();
    assert_eq!(w.order(), [worn.clone(), tried].concat());
    assert!(w.app.surprise.is_empty());
    w.press("undo");
    assert_eq!(w.order(), worn);

    // Escape puts it back and leaves the list open; closing the list drops it too.
    w.press("surprise-me");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.surprise.is_empty() && w.app.picker.is_some());
    w.press("surprise-me");
    w.quiet();
    w.press("done");
    w.quiet();
    assert!(w.app.surprise.is_empty() && w.app.scene().surprise.is_empty());
}

#[test]
fn a_name_tag_takes_two_lines_of_forty_in_arabic_too() {
    let mut w = Window::new(1280.0, 800.0);
    w.app.settings.stack.add(Piece::new("glasses"));
    w.app.panel = Some(Panel::Effect("glasses".into()));
    w.quiet();
    w.quiet();
    let words = |w: &Window| {
        let at = w.app.settings.stack.position("glasses").unwrap();
        w.app.settings.stack.0[at].text.clone().map(|t| t.0)
    };
    assert_eq!(words(&w), None, "the effect's own until typed over");
    let first = ("words", "glasses", "First line");
    w.press(first);
    w.key(Key::A, Modifiers::COMMAND);
    w.frame(vec![Event::Text("الاسم هنا".into())]);
    w.quiet();
    assert_eq!(words(&w).as_deref(), Some("الاسم هنا\nWhat you do"));
    w.key(Key::A, Modifiers::COMMAND);
    w.frame(vec![Event::Text("x".repeat(60))]);
    w.quiet();
    assert_eq!(words(&w), Some(format!("{}\nWhat you do", "x".repeat(40))));
    // Both cleared is nothing on the picture, not the effect's own words again.
    for field in [first, ("words", "glasses", "Second line")] {
        w.press(field);
        w.key(Key::A, Modifiers::COMMAND);
        w.key(Key::Backspace, Modifiers::NONE);
    }
    assert_eq!(words(&w).as_deref(), Some(""));
}

#[test]
fn a_screen_reader_hears_a_slider_as_it_is_shown() {
    use crate::model::Control;
    let mut w = Window::new(1280.0, 800.0);
    w.app
        .settings
        .picture
        .set_manual(Control::WhiteBalance, -0.25);
    w.app.panel = Some(Panel::Picture);
    w.quiet();
    w.quiet();
    let name = Control::WhiteBalance.name();
    let node = w.node(name).1;
    let shown = Control::WhiteBalance.format(-0.25);
    assert!(shown.ends_with(" K"), "{shown}");
    assert_eq!(node.value(), Some(shown.as_str()));
    assert!(node.numeric_value().is_some());
}

#[test]
fn compare_goes_up_a_line_when_the_looks_need_it_all() {
    let mut w = Window::new(960.0, 600.0);
    let at = |w: &Window| w.rect_of(Id::unique("compare"));
    let low = at(&w);
    w.app.settings.looks = (1..=4)
        .map(|i| look(&format!("Look {i}"), &["warm"]))
        .collect();
    w.app.panel = Some(Panel::Effect("hat".into()));
    w.quiet();
    w.quiet();
    assert!(at(&w).bottom() < low.top(), "{:?}", at(&w));
}

#[test]
fn advanced_is_in_sight_without_a_scroll_in_the_smallest_window() {
    let mut w = Window::new(960.0, 600.0);
    w.app.settings.framing.mirror = true;
    w.press(("card", "Video"));
    w.quiet();
    let panel = w.rect_of(Id::unique("panel"));
    let inside = panel.shrink2(vec2(20.0, 16.0));
    let advanced = w.node("Advanced").1.bounds().expect("placed");
    assert!(
        advanced.y1 as f32 <= inside.bottom(),
        "{advanced:?} below {inside:?}"
    );
}

#[test]
fn the_looks_row_cuts_no_button_beside_shortcuts() {
    let mut w = Window::new(960.0, 600.0);
    w.app.settings.looks = ["Evening", "Calls", "Hat on"]
        .map(|n| look(n, &["hat"]))
        .to_vec();
    w.app.open(Some(Panel::Keys));
    w.quiet();
    w.quiet();
    let last = w.rect_of(Id::unique(("looks-tail", "Shortcuts")));
    let edge = 960.0 - 16.0 - w.app.right_side();
    assert!(last.right() <= edge + 0.01, "{last:?} past {edge}");
}

#[test]
fn a_webcam_slider_goes_back_to_the_usual_value_only_when_there_is_one() {
    for default in [Some(50), None] {
        let mut w = Window::with(1280.0, 800.0, |s| s.controls[0].default = default);
        w.app.panel = Some(Panel::Picture);
        w.quiet();
        w.quiet();
        let name = Id::unique(("name", ("device", 6_u32)));
        // Below the foot of the panel: brought into sight by the wheel.
        let at = w.app.picture_at.center();
        let right = pos2(1280.0 - 100.0, at.y);
        for _ in 0..20 {
            w.wheel_by(right, -200.0);
        }
        let centre = w.rect_of(name).center();
        w.step = 0.05;
        w.click(centre);
        w.click(centre);
        w.step = 0.5;
        w.quiet();
        let sent: Vec<(i32, bool)> = w
            .sent
            .borrow()
            .iter()
            .filter_map(|c| match c {
                Command::Control { value, auto, .. } => Some((*value, *auto)),
                _ => None,
            })
            .collect();
        match default {
            Some(usual) => {
                assert_eq!(sent, [(usual, false)]);
                w.press("undo");
                w.quiet();
                assert!(
                    w.sent.borrow().iter().any(|c| matches!(
                        c,
                        Command::Control {
                            value: 35,
                            auto: true,
                            ..
                        }
                    )),
                    "Undo puts back what it was"
                );
            }
            None => assert!(sent.is_empty(), "{sent:?}"),
        }
    }
}

#[test]
fn a_screen_reader_presses_compare_on_and_off() {
    let mut w = Window::new(1280.0, 800.0);
    let plain = |w: &Window| w.app.scene().hold_plain;
    let press = |w: &mut Window| w.ask("Hold to compare", Act::Click, None);
    press(&mut w);
    assert!(plain(&w), "it stays up");
    press(&mut w);
    assert!(!plain(&w), "the second press lets go");
    press(&mut w);
    w.app.panel = Some(Panel::Picture);
    w.quiet();
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!plain(&w), "Escape lets go");
    assert_eq!(w.app.panel, Some(Panel::Picture), "and does nothing else");
    press(&mut w);
    w.app.status_open = true;
    w.quiet();
    assert!(!plain(&w), "a sheet lets go");
}

/// Against the engine itself, not the stand-in: what the interface asks of it is answered.
#[test]
fn the_interface_calls_the_engine_as_it_is_built() {
    use crate::engine::local::{Local, tests as real};
    let pack = real::pack();
    let mut w = Window::new(1280.0, 800.0);
    let options = real::options(Box::<crate::output::NoOutput>::default());
    w.app.engine = Box::new(Local::new(options, &pack, w.ctx.clone()));
    w.app.sent = None;
    w.app.settings.stack.0.clear();
    let until = |w: &mut Window, what: &str, done: &dyn Fn(&Window) -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !done(w) {
            assert!(std::time::Instant::now() < end, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(10));
            w.frame(Vec::new());
        }
    };
    w.app.engine.send(Command::Start);
    w.app.engine.send(Command::OnAir(true));

    // The numbers of Status are the engine's.
    until(&mut w, "no numbers", &|w| {
        let s = w.app.engine.status();
        s.sent.is_some() && s.picture_ms > 0.0 && s.source[0] > 0.0
    });
    w.app.status_open = true;
    w.quiet();
    assert!(
        w.tree.iter().any(|(_, n)| {
            [n.label(), n.value()]
                .into_iter()
                .flatten()
                .any(|t| t.starts_with("Time per picture:") && t.contains("ms each"))
        }),
        "the time per picture is said"
    );
    w.app.status_open = false;

    // A look's zoom is fitted to the real picture, and its light put on.
    let mut saved = look("Close", &["warm"]);
    let mut framing = w.app.settings.framing;
    framing.set_zoom(1.5, w.app.engine.status().source);
    saved.framing = Some(framing);
    let mut light = w.app.settings.picture;
    light.set_manual(Control::Tint, 25.0);
    saved.picture = Some(light);
    w.app.settings.looks = vec![saved];
    w.app.wear_look(0);
    assert_eq!(w.app.settings.framing.zoom, 1.5);
    assert_eq!(w.app.settings.picture, light);

    // Compare: the engine draws the plain webcam only while it is held.
    w.quiet();
    until(&mut w, "drawn", &|w| w.app.engine.screen().is_some());
    w.frame(vec![held(Key::C, true, Modifiers::NONE)]);
    until(&mut w, "no plain picture", &|w| {
        w.app.engine.plain().is_some()
    });
    w.frame(vec![held(Key::C, false, Modifiers::NONE)]);
    until(&mut w, "still drawn", &|w| w.app.engine.plain().is_none());

    // Surprise me draws from the engine's own effects.
    w.app.settings.stack.0.clear();
    w.app.toggle_picker(&w.ctx.clone());
    w.app.surprise_me();
    assert!(
        (2..=3).contains(&w.app.surprise.len()),
        "{:?}",
        w.app.surprise
    );
    for piece in &w.app.surprise {
        assert!(
            w.app.engine.info(&piece.effect).is_some(),
            "{}",
            piece.effect
        );
    }
    assert_eq!(w.app.scene().surprise, w.app.surprise);
    w.app.picker = None;

    // The name tag's own words are in its field.
    w.app.settings.stack.add(Piece::new("plain-name-tag"));
    w.app.panel = Some(Panel::Effect("plain-name-tag".into()));
    w.quiet();
    w.quiet();
    assert_eq!(w.node("First line").1.value(), Some("Your name"));
}

/// Where the list has got to: the top of its first effect.
fn list_top(w: &Window) -> f32 {
    let first = w.app.listed()[0].clone();
    w.ctx
        .read_response(Id::unique(("try", &first)))
        .map_or(f32::NEG_INFINITY, |r| r.rect.top())
}

#[test]
fn the_wheel_scrolls_the_list_after_a_search_and_after_the_arrows() {
    let mut w = full_library(1280.0, 800.0);
    w.press("add");
    w.quiet();
    let list = layout::picker(layout::layout(Rect::from_min_size(Pos2::ZERO, w.size)).area);
    let at = pos2(list.center().x, list.top() + 120.0);
    w.key(Key::ArrowRight, Modifiers::NONE);
    w.quiet();
    let before = list_top(&w);
    assert_eq!(w.app.picker.as_ref().unwrap().cursor, Some(0));
    for _ in 0..6 {
        w.wheel_by(at, -100.0);
    }
    for _ in 0..6 {
        w.quiet();
    }
    assert!(list_top(&w) < before - 500.0, "{} {before}", list_top(&w));
}

#[test]
fn the_wheel_scrolls_the_list_from_on_top_of_the_tags() {
    let mut w = full_library(1280.0, 800.0);
    w.press("add");
    w.quiet();
    let id = w.app.listed()[0].clone();
    let cell = w.rect_of(Id::unique(("try", &id)));
    w.frame(vec![Event::PointerMoved(cell.center())]);
    w.quiet();
    let tags = w.app.picker.as_ref().unwrap().tags.clone().expect("tags").1;
    let before = list_top(&w);
    for _ in 0..3 {
        w.wheel_by(tags.center(), -100.0);
    }
    assert!(list_top(&w) < before - 150.0, "{} {before}", list_top(&w));
}

// The Sources panel.

fn input(name: &str, source: Source) -> Input {
    Input {
        name: name.into(),
        source,
    }
}

fn user(name: &str, control: PerApp) -> User {
    User {
        name: name.into(),
        since: std::time::Instant::now(),
        control,
        still: false,
    }
}

/// Two webcams and a picture that is gone, with these programs reading; the panel open.
fn sources(users: Vec<User>) -> Window {
    // Tall enough that the whole panel is in sight.
    let mut w = Window::launched(
        1280.0,
        1100.0,
        |s| {
            s.camera = Some("Cam A".into());
            s.cameras = vec!["Cam A".into(), "Cam B".into()];
            s.users = users;
        },
        |s| {
            s.inputs = vec![
                input("Cam A", Source::Webcam("Cam A".into())),
                input("Desk", Source::Webcam("Cam B".into())),
                input("Poster", Source::Picture("no-such-poster.png".into())),
            ];
        },
    );
    w.app.open(Some(Panel::Sources));
    w.quiet();
    w
}

fn press(w: &mut Window, id: Id) {
    w.click(w.rect_of(id).center());
}

#[test]
fn an_input_is_pressed_to_switch_and_the_live_one_cannot_be_removed() {
    let mut w = sources(Vec::new());
    for name in ["Cam A. Live", "Desk. Ready", "Poster. Not connected"] {
        assert!(w.has(name), "{name}");
    }
    assert!(w.said("One is live at a time. To remove it, switch to another first."));
    w.sent.borrow_mut().clear();
    press(&mut w, Id::unique(("remove-input", 0_usize)));
    assert_eq!(w.app.settings.inputs.len(), 3, "the live one stays");
    press(&mut w, Id::unique(("input", 1_usize)));
    assert_eq!(w.app.settings.selected_camera.as_deref(), Some("Cam B"));
    assert!(
        w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::Input(Source::Webcam(name)) if name == "Cam B"))
    );
    press(&mut w, Id::unique(("input", 2_usize)));
    let poster = Source::Picture("no-such-poster.png".into());
    assert_eq!(w.app.settings.other_input, Some(poster));
    press(&mut w, Id::unique(("remove-input", 1_usize)));
    let left: Vec<_> = w.app.settings.inputs.iter().map(|i| &i.name).collect();
    assert_eq!(left, ["Cam A", "Poster"]);
}

#[test]
fn an_input_is_renamed_and_adding_lists_what_is_there() {
    let mut w = sources(Vec::new());
    press(&mut w, Id::unique(("rename-input", 1_usize)));
    w.frame(Vec::new());
    w.frame(vec![Event::Text(" two".into())]);
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.app.settings.inputs[1].name, "Desk two");
    w.app.settings.inputs.truncate(1);
    w.quiet();
    w.sent.borrow_mut().clear();
    w.ask("Add", Act::Click, None);
    w.quiet();
    assert!(
        w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::ListSources))
    );
    assert!(w.has("Picture file"));
    w.ask("Cam B", Act::Click, None);
    w.quiet();
    assert_eq!(
        w.app.settings.inputs[1],
        input("Cam B", Source::Webcam("Cam B".into()))
    );
}

#[test]
fn a_program_gets_the_still_alone_only_where_that_works() {
    let mut w = sources(vec![
        user("Discord", PerApp::Yes),
        user("Zoom", PerApp::Update),
        user("Meetings", PerApp::Windows),
    ]);
    w.sent.borrow_mut().clear();
    let still = |name: &str| Id::unique(("still", &name.to_string()));
    press(&mut w, still("Zoom"));
    assert!(
        w.sent
            .borrow()
            .iter()
            .all(|c| !matches!(c, Command::Still(..)))
    );
    assert!(w.said("To hide from Zoom alone, update the camera when you are not in a call."));
    assert!(w.said(
        "Meetings reads the Windows camera, which apps share, so you cannot hide from it alone."
    ));
    assert!(w.ctx.read_response(still("Meetings")).is_none());
    press(&mut w, still("Discord"));
    assert!(
        w.sent
            .borrow()
            .iter()
            .any(|c| matches!(c, Command::Still(name, true) if name == "Discord"))
    );
    assert!(!w.app.install_sheet);
    press(&mut w, Id::unique(("update-camera", &"Zoom".to_string())));
    assert!(w.app.install_sheet, "the usual way to update");
}

#[test]
fn with_nobody_reading_it_says_how_to_be_picked() {
    let w = sources(Vec::new());
    assert!(w.said("No app is using it. In your call or recording app, pick NJ-Camera."));
}

#[test]
fn seen_by_opens_the_list_and_leaves_the_camera_on() {
    let mut w = Window::with(960.0, 600.0, |s| {
        s.on_air = true;
        s.readers = vec!["Discord".into()];
        s.users = vec![user("Discord", PerApp::Yes)];
    });
    w.sent.borrow_mut().clear();
    press(&mut w, Id::unique("seen-by"));
    assert_eq!(w.app.panel, Some(Panel::Sources));
    assert!(
        w.sent
            .borrow()
            .iter()
            .all(|c| !matches!(c, Command::OnAir(_)))
    );
    assert!(w.app.scene().sources, "readers are asked while it is open");
    assert!(!w.app.to_users, "brought into sight once");
}

#[test]
fn updates_are_asked_for_by_a_button_and_a_row_of_the_menu() {
    use crate::update::{State, sample};
    let mut w = Window::new(960.0, 600.0);
    w.app.menu = true;
    w.quiet();
    w.ask("Check for updates", Act::Click, None);
    w.quiet();
    assert!(w.app.about.is_some());
    assert_eq!(w.app.updater.state, State::Checking);
    w.app.updater.state = State::Rest;
    w.quiet();
    w.press("about-update");
    assert_eq!(w.app.updater.state, State::Checking);
    let found = sample([9, 9, 9]);
    w.app.updater.state = State::Found(found);
    w.quiet();
    assert!(w.said("Version 9.9.9 is out."));
    w.press("about-update");
    assert_eq!(w.app.updater.state, State::Installing(found));
    w.press("about-update");
    assert_eq!(
        w.app.updater.state,
        State::Installing(found),
        "once is enough"
    );
    w.app.updater.state = State::Ready(found);
    w.quiet();
    assert!(!w.app.quitting);
    w.press("about-update");
    assert!(w.app.quitting, "the new one starts when this one has ended");
}

#[test]
fn what_the_simulated_users_missed_is_there() {
    let mut w = sources(Vec::new());
    // The Windows Camera app says whether it is on, and one press changes it.
    let on = w.app.settings.windows_camera;
    press(&mut w, Id::unique("windows-switch"));
    w.quiet();
    assert_eq!(w.app.settings.windows_camera, !on);
    // Hidden: the still itself is shown.
    let mut w = Window::with(1280.0, 800.0, |s| (s.on_air, s.hidden) = (true, true));
    w.quiet();
    assert!(w.said("What others see: a card saying NJ-Camera is paused"));
    // Help for when it does not work, and who made it, are in the menu.
    for (row, open) in [("Not working?", 0), ("About NJ-Camera", 1)] {
        let mut w = Window::with(1280.0, 800.0, |_| ());
        w.app.menu = true;
        w.quiet();
        w.ask(row, Act::Click, None);
        w.quiet();
        assert_eq!(w.app.help && w.app.trouble, open == 0, "{row}");
        assert_eq!(w.app.about.is_some(), open == 1, "{row}");
    }
}

#[test]
fn while_hidden_the_words_and_the_card_stand_beside_an_open_panel() {
    for (width, height) in [(1280.0, 800.0), (960.0, 600.0)] {
        for panel in [
            None,
            Some(Panel::Sources),
            Some(Panel::Frame),
            Some(Panel::Picture),
        ] {
            let mut w = Window::with(width, height, |s| (s.on_air, s.hidden) = (true, true));
            w.app.open(panel.clone());
            w.quiet();
            let area = layout::layout(Rect::from_min_size(Pos2::ZERO, w.size)).area;
            let words = w.rect_of(Id::unique("hidden-words"));
            let card = w.rect_of(Id::unique("others-see"));
            let taken = match &panel {
                None => Rect::NOTHING,
                Some(Panel::Picture) => layout::right_panel(area),
                Some(_) => layout::left_panel(area),
            };
            for part in [words, card] {
                assert!(area.contains_rect(part), "{panel:?} {width}: {part:?}");
                assert!(
                    !part.intersects(taken),
                    "{panel:?} {width}: {part:?} {taken:?}"
                );
            }
            assert!(
                !words.intersects(card),
                "{panel:?} {width}: {words:?} {card:?}"
            );
        }
    }
}

#[test]
fn the_mini_window_and_the_star_are_there_without_looking_for_them() {
    let mut w = Window::with(960.0, 600.0, |_| ());
    w.press("mini");
    w.quiet();
    assert!(w.app.small, "one press on the bar");
    let mut w = full_library(1280.0, 800.0);
    w.press("add");
    w.quiet();
    // Nobody points at the third effect; its star keeps it all the same.
    let id = w.app.listed()[2].clone();
    press(&mut w, Id::unique(("star", &id)));
    assert_eq!(w.app.settings.favorites, [id]);
}
