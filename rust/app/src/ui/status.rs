//! "Status": what comes in and what goes out, plain words first and numbers under them; and
//! the one line when pictures take too long.

use super::theme::{self, INK, LINE, MUTED};
use super::{App, start};
use crate::engine::{Command, Slow, Status};
use eframe::egui::{self, Align2, Id, Rect, Sense, Ui, pos2, vec2};

/// Name, what it means, and the numbers.
fn rows(s: &Status) -> [(&'static str, String, String); 5] {
    let webcam = match (&s.camera, s.mode) {
        (Some(name), Some(m)) if s.lost.is_none() => {
            let [w, h] = s.source;
            let arriving = if s.webcam_fps > 0.0 {
                format!("{:.0} arriving", s.webcam_fps)
            } else {
                "counting arrivals".into()
            };
            (
                name.clone(),
                format!("{w} × {h} · {} a second asked · {arriving}", m.fps),
            )
        }
        _ => ("No webcam is running.".into(), String::new()),
    };
    let what = if !s.on_air {
        "Nothing: the camera is off."
    } else if s.hidden || s.lost.is_some() {
        "Others see a paused card, not you."
    } else if s.readers.is_empty() && !s.obs {
        "Your picture, but no app is watching yet."
    } else {
        "Others get your picture."
    };
    let size = s.sent.map_or_else(String::new, |m| {
        format!("{} × {}, {} a second", m.width, m.height, m.fps)
    });
    let programs = if s.obs {
        "OBS cannot say who is watching.".into()
    } else if s.readers.is_empty() {
        "No app is watching.".into()
    } else {
        s.readers.join(", ")
    };
    let (dropped, count) = if s.dropped == 0 {
        ("None were dropped.", String::new())
    } else {
        (
            "Some webcam pictures were never drawn.",
            format!("{} since this webcam was opened", s.dropped),
        )
    };
    let rate = s.sent.map(|m| m.fps).or(s.mode.map(|m| m.fps));
    let allowed = 1000.0 / rate.unwrap_or(30).max(1) as f32;
    let (speed, time) = if s.picture_ms <= 0.0 {
        ("Not measured yet.", String::new())
    } else {
        (
            if s.picture_ms <= allowed {
                "Fast enough."
            } else {
                "Slower than the pictures arrive."
            },
            format!(
                "{:.1} ms each, {allowed:.0} ms to spare for one",
                s.picture_ms
            ),
        )
    };
    [
        ("Webcam", webcam.0, webcam.1),
        ("Sent to apps", what.into(), size),
        ("Programs", programs, String::new()),
        ("Dropped pictures", dropped.into(), count),
        ("Time per picture", speed.into(), time),
    ]
}

impl App {
    pub(super) fn status_sheet(&mut self, ui: &mut Ui) {
        start::sheet(ui, theme::STATUS_SHEET, "Status", |ui, rect| {
            self.status_in(ui, rect)
        });
    }

    fn status_in(&mut self, ui: &mut Ui, rect: Rect) {
        theme::text(
            ui.painter(),
            rect.left_top() + vec2(theme::SHEET_PAD, theme::SHEET_HEAD),
            Align2::LEFT_CENTER,
            "Status",
            theme::display(theme::SHEET),
            INK,
        );
        for (i, (name, plain, numbers)) in rows(self.engine.status()).iter().enumerate() {
            let top = rect.top() + theme::SHEET_BODY + theme::SHEET_ROW * i as f32;
            let width = rect.width() - 2.0 * theme::SHEET_PAD;
            let row = Rect::from_min_size(
                pos2(rect.left() + theme::SHEET_PAD, top),
                vec2(width, theme::SHEET_ROW - theme::GAP_M),
            );
            theme::says(
                ui,
                row,
                Id::unique(("status-row", i)),
                format!("{name}: {plain} {numbers}").trim_end(),
            );
            let p = ui.painter();
            theme::text(
                p,
                pos2(row.left(), top),
                Align2::LEFT_TOP,
                name,
                theme::sans(theme::NOTE),
                MUTED,
            );
            // A long name is cut at the edge of the sheet.
            let values = row.with_min_x(row.left() + theme::SHEET_NAMES);
            let right = p.with_clip_rect(values.intersect(p.clip_rect()));
            let at = pos2(values.left(), top);
            theme::text(
                &right,
                at,
                Align2::LEFT_TOP,
                plain,
                theme::bold(theme::BODY),
                INK,
            );
            theme::text(
                &right,
                at + vec2(0.0, theme::SHEET_NUMBERS),
                Align2::LEFT_TOP,
                numbers,
                theme::sans(theme::NOTE),
                MUTED,
            );
        }
        let foot = rect.bottom() - theme::SHEET_FOOT;
        ui.painter().hline(
            rect.shrink(theme::SHEET_PAD).x_range(),
            foot - theme::SHEET_RULE,
            egui::Stroke::new(1.0, LINE),
        );
        let note = if self.status_copied {
            "Copied. Paste it into your bug report."
        } else {
            "The copy holds no names of files or people."
        };
        let line = Rect::from_min_size(
            pos2(
                rect.left() + theme::SHEET_PAD,
                foot - theme::SHEET_LINE - theme::GAP_S,
            ),
            vec2(rect.width() - 2.0 * theme::SHEET_PAD, theme::SHEET_LINE),
        );
        theme::says(ui, line, Id::unique("status-note"), note);
        theme::text(
            ui.painter(),
            line.left_center(),
            Align2::LEFT_CENTER,
            note,
            theme::sans(theme::NOTE),
            MUTED,
        );
        let at = |x: f32| Rect::from_min_size(pos2(x, foot), theme::SHEET_BUTTON);
        let font = theme::bold(theme::BODY);
        let close = at(rect.right() - theme::SHEET_PAD - theme::SHEET_BUTTON.x);
        let id = Id::unique("status-close");
        if theme::button_at(ui, close, id, "Close", font.clone(), theme::Look::Plain).clicked() {
            self.status_open = false;
        }
        let copy = at(close.left() - theme::GAP_L - theme::SHEET_BUTTON.x);
        let id = Id::unique("status-copy");
        if theme::button_at(ui, copy, id, "Copy", font, theme::Look::Amber).clicked() {
            ui.ctx().copy_text(self.engine.status().report());
            self.status_copied = true;
        }
        ui.interact(rect, Id::unique("status-back"), Sense::hover());
    }

    /// The notice to show: the engine's, unless it was answered already.
    fn slow(&self) -> Option<Slow> {
        let slow = self
            .shown_slow
            .as_ref()
            .or(self.engine.status().slow.as_ref())?;
        (self.slow_seen.as_ref() != Some(slow)).then(|| slow.clone())
    }

    /// Answered: it goes here at once, and the engine is told.
    fn slow_answered(&mut self, slow: Slow) {
        self.slow_seen = Some(slow);
        self.engine.send(Command::SlowSeen);
    }

    /// Under the top row. Never acts by itself. Returns its foot.
    pub(super) fn slow_notice(&mut self, ui: &mut Ui, area: Rect, top: f32) -> f32 {
        if self.engine.status().slow.is_none() {
            self.slow_seen = None;
        }
        let Some(slow) = self.slow() else { return top };
        // The effect it names, if that is still worn.
        let at = slow.effect.as_ref().and_then(|id| {
            let at = self.settings.stack.position(id)?;
            Some((at, self.engine.info(id)?.name.clone()))
        });
        if slow.effect.is_some() && at.is_none() {
            return top;
        }
        let (words, more) = match &at {
            Some((_, name)) => (
                format!("{name} is slowing your picture."),
                format!("Removing it saves about {:.0}%.", slow.saves * 100.0),
            ),
            None => (
                "Your PC is busy.".into(),
                "So pictures arrive late. No effect is to blame.".into(),
            ),
        };
        let buttons: f32 = if at.is_some() { 196.0 } else { 84.0 };
        let text = theme::text_width(ui, &words, theme::bold(theme::LEAD)).max(theme::text_width(
            ui,
            &more,
            theme::sans(theme::NOTE),
        ));
        let width = text + buttons + 48.0;
        let rect = Rect::from_min_size(pos2(area.center().x - width / 2.0, top), vec2(width, 56.0));
        ui.interact(rect, Id::unique("slow"), Sense::CLICK | Sense::DRAG);
        theme::says(
            ui,
            rect.with_max_x(rect.left() + text + 32.0),
            Id::unique("slow-words"),
            &format!("{words} {more}"),
        );
        theme::fill(ui.painter(), rect, theme::R_CARD, theme::panel_fill());
        theme::outline(ui.painter(), rect, theme::R_CARD, 1.0, theme::AMBER);
        for (y, words, font, ink) in [
            (19.0, &words, theme::bold(theme::LEAD), INK),
            (39.0, &more, theme::sans(theme::NOTE), MUTED),
        ] {
            theme::text(
                ui.painter(),
                pos2(rect.left() + 18.0, rect.top() + y),
                Align2::LEFT_CENTER,
                words,
                font,
                ink,
            );
        }
        let button = |ui: &mut Ui, right: f32, w: f32, words: &str, look| {
            let r = Rect::from_min_size(
                pos2(rect.right() - right, rect.top() + 10.0),
                vec2(w, theme::HIT),
            );
            let id = Id::unique(("slow-answer", words));
            theme::button_at(ui, r, id, words, theme::bold(theme::BODY), look).clicked()
        };
        match at {
            Some((index, _)) => {
                if button(ui, 190.0, 92.0, "Remove", theme::Look::Chosen) {
                    self.remove_effect(index);
                    self.slow_answered(slow);
                } else if button(ui, 90.0, 80.0, "Keep it", theme::Look::Plain) {
                    self.slow_answered(slow);
                }
            }
            None => {
                if button(ui, 78.0, 68.0, "OK", theme::Look::Plain) {
                    self.slow_answered(slow);
                }
            }
        }
        rect.bottom() + theme::GAP_M
    }
}
