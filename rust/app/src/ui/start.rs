//! The one question of the first start, the help for other programs, and the small window.

use super::theme::{self, AMBER, INK, LINE, MUTED, NIGHT, TEAL};
use super::{App, air, looks};
use crate::engine::{Command, Mode};
use crate::hotkeys::Action;
use crate::settings::Uses;
use eframe::egui::{
    self, Align2, Id, Painter, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2, ViewportCommand,
    WidgetInfo, WindowLevel, pos2, vec2,
};

const SMALL: egui::Vec2 = vec2(520.0, 340.0);
const SMALL_MIN: egui::Vec2 = vec2(440.0, 280.0);
const FULL_MIN: egui::Vec2 = vec2(960.0, 600.0);

const CHOICES: [(&str, &str); 4] = [
    ("Calls", "Discord, Teams, a browser"),
    ("Look better", "A better picture"),
    ("Streaming", "OBS and live shows"),
    ("Recording", "Videos to keep"),
];

/// The usual causes, each with what to do.
const TROUBLE: [(&str, &str); 5] = [
    (
        "No live picture there?",
        "Here, press Start camera. It then says Camera on.",
    ),
    (
        "Open Camera not in the list?",
        "That app was open before the camera was installed: close it, then open it again.",
    ),
    (
        "Another picture there?",
        "In that app, choose Open Camera as the camera.",
    ),
    (
        "In a browser?",
        "Allow the site to use your camera, then reload the page.",
    ),
    (
        "Others see \"Open Camera is paused\"?",
        "Press Show me. If your webcam stopped, press Try again.",
    ),
];
const REFUSE: &str = "Some websites refuse software cameras; there it cannot be used.";

/// Other programs get a picture only while this one is on air, so that comes first.
const HELP: [(&str, [&str; 4]); 4] = [
    (
        "OBS",
        [
            "Here, press Start camera.",
            "In OBS, under Sources, press +.",
            "Choose Video Capture Device.",
            "As the device, pick Open Camera.",
        ],
    ),
    (
        "Discord",
        [
            "Here, press Start camera.",
            "Open User Settings, Voice & Video.",
            "As the camera, pick Open Camera.",
            "Keep the camera on meanwhile.",
        ],
    ),
    (
        "Teams",
        [
            "Here, press Start camera.",
            "In Teams, open Settings, Devices.",
            "In the Camera list, pick Open Camera.",
            "Keep the camera on meanwhile.",
        ],
    ),
    (
        "Browsers",
        [
            "Here, press Start camera.",
            "Allow the site to use a camera.",
            "In the site's list, pick Open Camera.",
            "Not listed? Close it and open it.",
        ],
    ),
];

fn picture(p: &Painter, which: usize, at: Pos2, ink: egui::Color32) {
    let line = Stroke::new(3.0, ink);
    match which {
        // Two people talking.
        0 => {
            for (dx, r) in [(-12.0, 9.0), (14.0, 7.0)] {
                p.circle_stroke(at + vec2(dx, -8.0), r, line);
                let y = at.y + 16.0;
                p.line_segment(
                    [pos2(at.x + dx - r - 3.0, y), pos2(at.x + dx + r + 3.0, y)],
                    line,
                );
            }
        }
        // A sparkle.
        1 => {
            for (c, r) in [(at + vec2(-4.0, 2.0), 20.0), (at + vec2(16.0, -16.0), 8.0)] {
                p.line_segment([c - vec2(0.0, r), c + vec2(0.0, r)], line);
                p.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], line);
            }
        }
        // Going out to many.
        2 => {
            p.circle_filled(at, 6.0, ink);
            p.circle_stroke(at, 14.0, line);
            p.circle_stroke(at, 23.0, Stroke::new(2.0, ink));
        }
        // The record sign.
        _ => {
            p.circle_stroke(at, 22.0, line);
            p.circle_filled(at, 12.0, ink);
        }
    }
}

/// Numbered lines, one under the other. Returns how tall they are; `at` `None` only measures.
fn steps(p: &Painter, at: Option<Pos2>, width: f32, lines: &[&str]) -> f32 {
    let mut tall = 0.0;
    for (n, words) in lines.iter().enumerate() {
        let galley = p.layout(
            format!("{}. {words}", n + 1),
            theme::sans(theme::BODY),
            INK,
            width,
        );
        let line = galley.size().y;
        if let Some(at) = at {
            p.galley(at + vec2(0.0, tall), galley, INK);
        }
        tall += line + theme::GAP_M + 2.0;
    }
    tall - theme::GAP_M - 2.0
}

fn trouble(ui: &Ui, rect: Rect) {
    for (i, (cause, step)) in TROUBLE.iter().enumerate() {
        let top = rect.top() + theme::CAUSES_TOP + theme::SHEET_CAUSE * i as f32;
        let at = |dy: f32| pos2(rect.left() + theme::SHEET_PAD, top + dy);
        let p = ui.painter();
        theme::text(
            p,
            at(0.0),
            Align2::LEFT_CENTER,
            cause,
            theme::bold(theme::BODY),
            AMBER,
        );
        theme::text(
            p,
            at(theme::CAUSE_STEP),
            Align2::LEFT_CENTER,
            step,
            theme::sans(theme::BODY),
            INK,
        );
    }
}

/// A sheet over the dimmed window. The focus stays inside it.
pub(super) fn sheet(ui: &mut Ui, size: egui::Vec2, title: &str, add: impl FnOnce(&mut Ui, Rect)) {
    let frame = egui::Frame::NONE
        .fill(NIGHT)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(theme::R_PANEL);
    egui::Modal::new(Id::unique("sheet"))
        .frame(frame)
        .backdrop_color(theme::SHADE_SHEET)
        .show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let top = Rect::from_min_size(rect.min, vec2(size.x, 66.0));
            theme::says(ui, top, Id::unique("sheet-title"), title);
            add(ui, rect);
        });
}

impl App {
    /// Applies what was chosen; `None` is Skip.
    pub fn answer(&mut self, uses: Option<Uses>) {
        self.ask = false;
        self.settings.asked = true;
        let Some(uses) = uses else { return };
        self.settings.apply(uses);
        if (uses.calls || uses.stream) && !self.settings.app_steps_shown {
            self.settings.app_steps_shown = true;
            // Discord, Teams and browsers for calls; OBS for streaming.
            let mut apps = Vec::new();
            if uses.calls {
                apps.extend([1, 2, 3]);
            }
            if uses.stream {
                apps.push(0);
            }
            let first = apps[0];
            self.app_steps = Some((apps, first));
        }
        if uses.record && !uses.all {
            self.record_open = true;
        }
        if let Some([width, height, fps]) = self.settings.camera_mode {
            self.engine.send(Command::Mode(Mode { width, height, fps }));
            // The output takes the camera's best rate once it is known.
            self.follow_rate = fps > 60;
        }
    }

    pub(super) fn follow_camera_rate(&mut self) {
        if !self.follow_rate {
            return;
        }
        let mode = self.engine.status().mode;
        if let Some(m) = mode.filter(|m| m.fps <= 120) {
            self.settings.framing.fps = m.fps;
            self.follow_rate = false;
        }
    }

    pub(super) fn question(&mut self, ui: &mut Ui) {
        let title = "What will you use it for?";
        sheet(ui, theme::QUESTION_SHEET, title, |ui, rect| {
            self.question_in(ui, rect)
        });
    }

    fn question_in(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter();
        theme::text(
            p,
            pos2(rect.center().x, rect.top() + theme::SHEET_HEAD_LOW),
            Align2::CENTER_CENTER,
            "What will you use it for?",
            theme::display(theme::SHEET),
            INK,
        );
        theme::text(
            p,
            pos2(rect.center().x, rect.top() + theme::SHEET_BODY),
            Align2::CENTER_CENTER,
            "Choose as many as you like. It only sets the starting values.",
            theme::sans(theme::BODY),
            MUTED,
        );
        for (i, (name, about)) in CHOICES.iter().enumerate() {
            let step = theme::CARD.x + theme::GAP_M;
            let card = Rect::from_min_size(
                pos2(
                    rect.left() + theme::SHEET_EDGE + step * i as f32,
                    rect.top() + theme::SHEET_BODY + theme::SHEET_EDGE,
                ),
                theme::CARD,
            );
            let on = self.picked[i];
            let r = ui.interact(card, Id::unique(("use", i)), Sense::click());
            r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, *name));
            let p = ui.painter();
            theme::card(p, card, &r, on);
            let art = Rect::from_min_size(card.min + Vec2::splat(theme::GAP_L), theme::CARD_ART);
            theme::fill(p, art, theme::R, TEAL);
            picture(p, i, art.center(), if on { AMBER } else { INK });
            let at = |y: f32| pos2(card.center().x, card.top() + y);
            theme::text(
                p,
                at(theme::CARD_NAME),
                Align2::CENTER_CENTER,
                name,
                theme::bold(theme::HEAD),
                INK,
            );
            theme::text(
                p,
                at(theme::CARD_ABOUT),
                Align2::CENTER_CENTER,
                about,
                theme::sans(theme::SMALL),
                MUTED,
            );
            theme::focus_ring(p, &r, theme::R_CARD);
            if r.clicked() {
                self.picked[i] = !on;
            }
        }
        let y = rect.bottom() - theme::SHEET_FOOT - theme::GAP_L;
        let at = |x: f32, w: f32| Rect::from_min_size(pos2(x, y), vec2(w, theme::HIT_BIG));
        let button = |ui: &mut Ui, r: Rect, words: &str, look| {
            let id = Id::unique(("answer", words));
            theme::button_at(ui, r, id, words, theme::bold(theme::LEAD), look).clicked()
        };
        if button(
            ui,
            at(rect.left() + theme::SHEET_EDGE, theme::SHEET_BUTTON.x),
            "Skip",
            theme::Look::Plain,
        ) {
            self.answer(None);
        }
        let any = self.picked.iter().any(|p| *p);
        let wide = theme::ANSWER_BUTTON;
        let these = at(rect.right() - theme::SHEET_EDGE - wide, wide);
        if any && button(ui, these, "Use these", theme::Look::Amber) {
            let [calls, look, stream, record] = self.picked;
            self.answer(Some(Uses {
                calls,
                look,
                stream,
                record,
                all: false,
            }));
        }
        let all = at(these.left() - theme::GAP_L - wide, wide);
        let style = if any {
            theme::Look::Plain
        } else {
            theme::Look::Amber
        };
        if button(ui, all, "All of it", style) {
            self.answer(Some(Uses::everything()));
        }
    }

    pub(super) fn help_sheet(&mut self, ui: &mut Ui) {
        let title = if self.trouble {
            "Not working?"
        } else {
            "Use in another program"
        };
        let words = if self.trouble {
            let last = (TROUBLE.len() - 1) as f32;
            theme::CAUSES_TOP + theme::SHEET_CAUSE * last + theme::CAUSE_STEP + theme::BODY
        } else {
            let p = ui.painter();
            let tall = HELP
                .iter()
                .map(|(_, lines)| steps(p, None, theme::SHEET_WORDS, lines))
                .fold(0.0, f32::max);
            theme::STEPS_TOP + tall
        };
        let height = words + theme::SHEET_FOOT + 2.0 * theme::GAP_L;
        sheet(ui, vec2(theme::HELP_WIDTH, height), title, |ui, rect| {
            self.help_in(ui, rect, title)
        });
    }

    fn help_in(&mut self, ui: &mut Ui, rect: Rect, title: &str) {
        theme::text(
            ui.painter(),
            rect.left_top() + vec2(theme::SHEET_PAD, theme::SHEET_HEAD),
            Align2::LEFT_CENTER,
            title,
            theme::display(theme::SHEET),
            INK,
        );
        let notes: &[&str] = if self.trouble {
            trouble(ui, rect);
            &[REFUSE]
        } else {
            for (i, (name, lines)) in HELP.iter().enumerate() {
                let left = rect.left() + theme::SHEET_PAD + theme::SHEET_COLUMN * i as f32;
                theme::text(
                    ui.painter(),
                    pos2(left, rect.top() + theme::SHEET_BODY + theme::GAP_L),
                    Align2::LEFT_CENTER,
                    name,
                    theme::bold(theme::HEAD),
                    AMBER,
                );
                let at = Some(pos2(left, rect.top() + theme::STEPS_TOP));
                steps(ui.painter(), at, theme::SHEET_WORDS, lines);
            }
            &[
                "It is the same Open Camera in every program, all at once.",
                REFUSE,
            ]
        };
        let foot = rect.bottom() - theme::NOTES_FOOT - theme::SHEET_LINE * (notes.len() - 1) as f32;
        for (i, words) in notes.iter().enumerate() {
            theme::text(
                ui.painter(),
                pos2(
                    rect.left() + theme::SHEET_PAD,
                    foot + theme::SHEET_LINE * i as f32,
                ),
                Align2::LEFT_CENTER,
                words,
                theme::sans(theme::BODY),
                MUTED,
            );
        }
        let corner = vec2(theme::SHEET_PAD + theme::SHEET_BUTTON.x, theme::SHEET_FOOT);
        let close = Rect::from_min_size(rect.max - corner, theme::SHEET_BUTTON);
        let wide = theme::SHEET_WIDE_BUTTON;
        let other = Rect::from_min_size(close.min - vec2(wide.x + theme::GAP_L, 0.0), wide);
        let words = if self.trouble { "Back" } else { "Not working?" };
        let id = Id::unique("help-trouble");
        let font = theme::bold(theme::BODY);
        if theme::button_at(ui, other, id, words, font.clone(), theme::Look::Plain).clicked() {
            self.trouble ^= true;
        }
        let id = Id::unique("help-close");
        if theme::button_at(ui, close, id, "Close", font, theme::Look::Amber).clicked() {
            self.help = false;
        }
    }

    pub(super) fn steps_sheet(&mut self, ui: &mut Ui) {
        let title = "Now, in your app";
        sheet(ui, theme::STEPS_SHEET, title, |ui, rect| {
            self.steps_in(ui, rect)
        });
    }

    fn steps_in(&mut self, ui: &mut Ui, rect: Rect) {
        let Some((apps, mut shown)) = self.app_steps.clone() else {
            return;
        };
        theme::text(
            ui.painter(),
            rect.left_top() + vec2(theme::SHEET_PAD, theme::SHEET_HEAD),
            Align2::LEFT_CENTER,
            "Now, in your app",
            theme::display(theme::SHEET),
            INK,
        );
        let mut x = rect.left() + theme::SHEET_PAD;
        for &app in &apps {
            let name = HELP[app].0;
            let width = theme::text_width(ui, name, theme::bold(theme::BODY)) + theme::CHIP_PAD;
            let top = rect.top() + theme::SHEET_BODY;
            let chip = Rect::from_min_size(pos2(x, top), vec2(width, theme::HIT));
            let look = if app == shown {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            };
            let id = Id::unique(("steps", name));
            if theme::button_at(ui, chip, id, name, theme::bold(theme::BODY), look).clicked() {
                shown = app;
            }
            x = chip.right() + theme::GAP_M;
        }
        let at = pos2(
            rect.left() + theme::SHEET_PAD,
            rect.top() + theme::APP_STEPS_TOP,
        );
        let width = rect.width() - 2.0 * theme::SHEET_PAD;
        steps(ui.painter(), Some(at), width, &HELP[shown].1);
        theme::text(
            ui.painter(),
            pos2(
                rect.left() + theme::SHEET_PAD,
                rect.bottom() - theme::SHEET_FOOT - theme::SHEET_PAD,
            ),
            Align2::LEFT_CENTER,
            "Later: menu, then Use in other apps.",
            theme::sans(theme::BODY),
            MUTED,
        );
        self.app_steps = Some((apps, shown));
        let y = rect.bottom() - theme::SHEET_FOOT;
        let button = |ui: &mut Ui, left: f32, words: &str, look| {
            let r = Rect::from_min_size(pos2(left, y), theme::SHEET_BUTTON);
            let id = Id::unique(("steps", words));
            theme::button_at(ui, r, id, words, theme::bold(theme::BODY), look).clicked()
        };
        let skip = button(
            ui,
            rect.left() + theme::SHEET_PAD,
            "Skip",
            theme::Look::Plain,
        );
        let done = rect.right() - theme::SHEET_PAD - theme::SHEET_BUTTON.x;
        if button(ui, done, "Done", theme::Look::Amber) || skip {
            self.app_steps = None;
        }
    }

    pub fn set_small(&mut self, ctx: &egui::Context, small: bool) {
        self.small = small;
        self.panel = None;
        self.picker = None;
        self.split = None;
        if small {
            let now = ctx.content_rect().size();
            self.full_size = now.max(FULL_MIN);
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }
        let (min, size) = if small {
            (SMALL_MIN, SMALL)
        } else {
            (FULL_MIN, self.full_size)
        };
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(min));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        self.keep_on_top(ctx);
    }

    /// The picture with Looks, Hide me and Record only.
    pub(super) fn small_window(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        self.stage(ui, screen);
        let status = self.engine.status();
        let (hidden, taking) = (status.hidden, status.take.is_some());
        let at = |x: f32, w: f32| Rect::from_min_size(pos2(x, screen.top() + 8.0), vec2(w, 34.0));
        let font = theme::bold(theme::NOTE);
        let button = |ui: &mut Ui, r: Rect, words: &str, look| {
            let id = Id::unique(("small", r.left() as i32));
            theme::button_at(ui, r, id, words, font.clone(), look).clicked()
        };
        let amber = |on| {
            if on {
                theme::Look::Amber
            } else {
                theme::Look::Plain
            }
        };
        let chosen = |on| {
            if on {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            }
        };
        let hide = at(screen.left() + 8.0, 88.0);
        let words = if hidden { "Show me" } else { "Hide me" };
        if button(ui, hide, words, amber(hidden)) {
            self.engine.send(Command::ToggleHide);
        }
        let record = at(hide.right() + 6.0, 80.0);
        let words = match (taking, self.counting()) {
            (true, _) => "Stop".to_string(),
            (false, Some(n)) => format!("in {n}"),
            _ => "Record".into(),
        };
        if button(ui, record, &words, amber(taking)) {
            self.act(Action::Record);
            self.record_open = false;
        }
        let top = at(record.right() + 6.0, 96.0);
        let on = self.settings.mini_on_top;
        let id = Id::unique("small-on-top");
        let r = theme::button_at(ui, top, id, "Keep on top", font.clone(), chosen(on));
        theme::switched(&r, on, "Keep on top");
        if r.clicked() {
            self.settings.mini_on_top = !on;
        }
        let close = at(screen.right() - 42.0, 34.0);
        if button(ui, close, "×", theme::Look::Plain) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        let full = at(close.left() - 108.0, 102.0);
        if button(ui, full, "Full window", theme::Look::Plain) {
            self.set_small(ui.ctx(), false);
        }
        if hidden {
            theme::outline(ui.painter(), screen, 0, 4.0, AMBER);
        }
        self.small_state(ui, screen);
        if !self.settings.looks.is_empty() {
            let row = Rect::from_min_max(
                pos2(screen.left() + 8.0, screen.bottom() - looks::ROW),
                pos2(screen.right() - 8.0, screen.bottom()),
            );
            self.looks_row(ui, row);
        }
    }

    /// Under the buttons: camera on, hidden, or recording with its time.
    fn small_state(&self, ui: &mut Ui, screen: Rect) {
        let status = self.engine.status();
        let words = air::state(status);
        let width = theme::text_width(ui, &words, theme::bold(theme::NOTE)) + 40.0;
        let rect = Rect::from_min_size(
            pos2(screen.center().x - width / 2.0, screen.top() + 48.0),
            vec2(width, 26.0),
        );
        ui.interact(rect, Id::unique("small-state"), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
        let p = ui.painter();
        theme::fill(p, rect, theme::R, theme::panel_fill());
        let dot = rect.left_center() + vec2(15.0, 0.0);
        let recording = status.take.as_ref().is_some_and(|t| !t.1);
        if recording || (status.on_air && !status.hidden && status.lost.is_none()) {
            p.circle_filled(dot, 4.5, AMBER);
        } else {
            let color = if status.on_air { AMBER } else { MUTED };
            p.circle_stroke(dot, 4.0, Stroke::new(1.6, color));
        }
        theme::text(
            p,
            rect.left_center() + vec2(28.0, 0.0),
            Align2::LEFT_CENTER,
            words,
            theme::bold(theme::NOTE),
            INK,
        );
    }

    pub(super) fn keep_on_top(&mut self, ctx: &egui::Context) {
        let wanted = self.small && self.settings.mini_on_top;
        if wanted != self.on_top {
            self.on_top = wanted;
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }));
        }
    }
}
