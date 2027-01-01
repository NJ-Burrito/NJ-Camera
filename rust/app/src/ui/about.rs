//! The card about the program, behind the mark and the signature. The signature writes itself.

use super::App;
use super::theme::{self, INK, MUTED};
use super::{mark, start};
use crate::update::{self, State};
use eframe::egui::{Align2, Id, Rect, Ui, pos2, vec2};

/// How long the pen takes, in seconds.
const WRITING: f64 = 1.6;

impl App {
    /// How much of the signature is written: all of it at once when Windows asks for no motion.
    pub(super) fn written(&self, ui: &Ui) -> f32 {
        let Some(since) = self.about.filter(|_| self.motion > 0.0) else {
            return 1.0;
        };
        let part = ((ui.input(|i| i.time) - since) / WRITING).clamp(0.0, 1.0) as f32;
        if part < 1.0 {
            ui.ctx().request_repaint();
        }
        part
    }

    pub(super) fn about_sheet(&mut self, ui: &mut Ui) {
        let title = "About NJ-Camera";
        start::sheet(ui, theme::ABOUT_SHEET, title, |ui, rect| {
            let written = self.written(ui);
            let p = ui.painter();
            let sheet = Rect::from_min_size(
                rect.min + vec2(theme::SHEET_PAD, theme::SHEET_PAD),
                vec2(116.0, 113.0),
            );
            mark::nj(p, sheet);
            let line = |y: f32| pos2(sheet.right() + theme::SHEET_PAD, sheet.top() + y);
            let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
            let left = Align2::LEFT_TOP;
            theme::text(
                p,
                line(2.0),
                left,
                "NJ-Camera",
                theme::display(theme::SHEET),
                INK,
            );
            theme::text(
                p,
                line(44.0),
                left,
                &version,
                theme::sans(theme::BODY),
                MUTED,
            );
            let made = "Made by Nader Alzghoul";
            theme::text(p, line(68.0), left, made, theme::bold(theme::BODY), INK);
            let licence = "Open source, MIT licence";
            theme::text(
                p,
                line(92.0),
                left,
                licence,
                theme::sans(theme::BODY),
                MUTED,
            );
            let said = Rect::from_min_max(line(0.0), pos2(rect.right(), sheet.bottom()));
            let words = format!("{version}. {made}. {licence}.");
            theme::says(ui, said, Id::unique("about-words"), &words);
            let width = 330.0;
            let pen = Rect::from_min_size(
                pos2(rect.center().x - width / 2.0, sheet.bottom() + 24.0),
                vec2(width, width * 518.0 / 1340.0),
            );
            self.signature.draw(ui.painter(), pen, written);
            let close = Rect::from_min_size(
                pos2(
                    rect.right() - theme::SHEET_PAD - theme::SHEET_BUTTON.x,
                    rect.bottom() - theme::SHEET_FOOT,
                ),
                theme::SHEET_BUTTON,
            );
            let id = Id::unique("about-close");
            let font = theme::bold(theme::BODY);
            if theme::button_at(ui, close, id, "Close", font, theme::Look::Plain).clicked() {
                self.about = None;
            }
            self.updates(ui, rect);
        });
    }

    /// The button that asks for a newer version, and what came of it in the line above.
    fn updates(&mut self, ui: &mut Ui, sheet: Rect) {
        let (button, main, line) = match &self.updater.state {
            State::Rest => (
                "Check for updates".into(),
                false,
                "NJ-Camera goes online only when you press this.".into(),
            ),
            State::Checking => ("Checking...".into(), false, "Asking GitHub.".into()),
            State::Latest => (
                "Check again".into(),
                false,
                "You have the newest version.".into(),
            ),
            State::Found(r) => (
                format!("Update to {}", update::dotted(r.version)),
                true,
                format!("Version {} is out.", update::dotted(r.version)),
            ),
            State::Installing(_) => (
                "Updating...".into(),
                false,
                "Downloading it. You can go on using NJ-Camera.".into(),
            ),
            State::Ready(r) => (
                "Restart now".into(),
                true,
                format!(
                    "Version {} is ready. NJ-Camera closes and opens again.",
                    update::dotted(r.version)
                ),
            ),
            State::Failed(why) => ("Try again".to_string(), false, why.clone()),
        };
        let place = Rect::from_min_size(
            sheet.left_bottom() + vec2(theme::SHEET_PAD, -theme::SHEET_FOOT),
            theme::UPDATE_BUTTON,
        );
        let words = Rect::from_min_max(
            pos2(place.left(), place.top() - theme::SHEET_LINE - theme::GAP_S),
            pos2(sheet.right() - theme::SHEET_PAD, place.top() - theme::GAP_S),
        );
        theme::text(
            ui.painter(),
            words.left_center(),
            Align2::LEFT_CENTER,
            &line,
            theme::sans(theme::NOTE),
            MUTED,
        );
        theme::says(ui, words, Id::unique("about-update-words"), &line);
        let look = if main {
            theme::Look::Amber
        } else {
            theme::Look::Plain
        };
        let id = Id::unique("about-update");
        if !theme::button_at(ui, place, id, &button, theme::bold(theme::BODY), look).clicked() {
            return;
        }
        match self.updater.state.clone() {
            State::Checking | State::Installing(_) => {}
            State::Found(release) => self.updater.install(ui.ctx(), release),
            State::Ready(_) => {
                update::restart_after_quit();
                self.quit(ui.ctx());
            }
            State::Rest | State::Latest | State::Failed(_) => self.updater.check(ui.ctx()),
        }
    }
}
