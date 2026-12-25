//! "Surprise me": two or three effects tried at once, then kept, drawn again or put back.

use super::theme::{self, INK, LINE, MUTED};
use super::{App, Undo, layout};
use eframe::egui::{self, Align2, Id, Order, Rect, Sense, Ui, pos2, vec2};

/// "A, B and C".
pub(super) fn listed_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

impl App {
    fn surprise_names(&self) -> String {
        let names: Vec<String> = self
            .surprise
            .iter()
            .filter_map(|p| self.engine.info(&p.effect))
            .map(|e| e.name.clone())
            .collect();
        listed_names(&names)
    }

    /// Draws a handful, another one than is being tried.
    pub fn surprise_me(&mut self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        for _ in 0..8 {
            self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15) ^ now;
            let found = self.engine.surprise(&self.settings.stack, self.seed);
            if found != self.surprise {
                self.surprise = found;
                break;
            }
        }
        if self.surprise.is_empty() {
            self.say("Nothing more goes with what you wear. Remove an effect first.".into());
        }
    }

    fn keep_surprise(&mut self) {
        let before = self.settings.stack.clone();
        let words = format!("Added {}.", self.surprise_names());
        for piece in std::mem::take(&mut self.surprise) {
            self.add_effect(&piece.effect);
        }
        self.offer_undo(words, Undo::Stack(before));
    }

    /// What is being tried, beside the picture and above the list, so it covers no face.
    pub(super) fn surprise_card(&mut self, ui: &mut Ui, area: Rect) {
        if self.picker.is_none() || self.surprise.is_empty() {
            return;
        }
        let words = format!("Trying {}", self.surprise_names());
        let line = if self.settings.share_preview {
            "Others see it too while you try."
        } else {
            "Only you see this until you keep it."
        };
        let width = (self.picture_now.left() - area.left() - 32.0).clamp(232.0, 300.0);
        let inner = width - 24.0;
        let p = ui.painter();
        let names = p.layout(words.clone(), theme::bold(theme::LEAD), INK, inner);
        let note = p.layout(line.into(), theme::sans(theme::NOTE), MUTED, inner);
        let size = vec2(width, names.size().y + note.size().y + theme::HIT + 30.0);
        let foot = pos2(
            area.left() + 16.0,
            layout::picker(area).top() - theme::GAP_M,
        );
        let mut pressed = None;
        egui::Area::new(Id::unique("surprise-card"))
            .order(Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(foot)
            .show(ui.ctx(), |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::CLICK);
                let said = rect.with_max_y(rect.bottom() - theme::HIT - 16.0);
                let all = format!("{words}. {line}");
                theme::says(ui, said, Id::unique("surprise-words"), &all);
                theme::fill(ui.painter(), rect, theme::R_CARD, theme::panel_fill());
                theme::outline(ui.painter(), rect, theme::R_CARD, 1.0, LINE);
                let at = rect.min + vec2(12.0, 10.0);
                let under = at + vec2(0.0, names.size().y + theme::GAP_XS);
                ui.painter().galley(at, names, INK);
                ui.painter().galley(under, note, MUTED);
                let each = (inner - 2.0 * theme::GAP_S) / 3.0;
                let mut left = rect.left() + 12.0;
                for (name, look) in [
                    ("Keep", theme::Look::Amber),
                    ("Again", theme::Look::Plain),
                    ("Undo", theme::Look::Plain),
                ] {
                    let r = Rect::from_min_size(
                        pos2(left, rect.bottom() - theme::HIT - 10.0),
                        vec2(each, theme::HIT),
                    );
                    let id = Id::unique(("surprise", name));
                    if theme::button_at(ui, r, id, name, theme::bold(theme::BODY), look).clicked() {
                        pressed = Some(name);
                    }
                    left += each + theme::GAP_S;
                }
            });
        match pressed {
            Some("Keep") => self.keep_surprise(),
            Some("Again") => self.surprise_me(),
            Some(_) => self.surprise.clear(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_listed_as_a_person_says_them() {
        let names = |n: &[&str]| {
            super::listed_names(&n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(names(&["Crown"]), "Crown");
        assert_eq!(names(&["Crown", "Warm", "Fox"]), "Crown, Warm and Fox");
    }
}
