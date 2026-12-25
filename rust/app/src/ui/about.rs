//! The card about the program, behind the mark and the signature. The signature writes itself.

use super::App;
use super::theme::{self, INK, MUTED};
use super::{mark, start};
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
        let title = "About Open Camera";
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
                "Open Camera",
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
        });
    }
}
