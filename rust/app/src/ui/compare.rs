//! Hold to compare: C, or a press on the Compare button, shows the plain webcam until it is
//! let go. A screen reader cannot hold: its press keeps it up until the next one or Escape.
//! Only in this window.

use super::App;
use super::theme::{self, AMBER};
use eframe::egui::accesskit::Action;
use eframe::egui::{self, Align2, Event, Id, Key, Rect, Sense, Ui, vec2};

/// What keeps the plain webcam up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Held {
    Key,
    Pointer,
    /// Space or Enter on the focused button.
    Button,
    /// Pressed by a screen reader.
    Reader,
}

impl App {
    pub(super) fn held(&self) -> bool {
        self.holding.is_some() || self.shown_held
    }

    fn sheet_open(&self) -> bool {
        self.install_sheet
            || self.ask
            || self.app_steps.is_some()
            || self.help
            || self.status_open
            || self.about.is_some()
    }

    /// Lets go when what held it is up, or the window loses the keyboard.
    pub(super) fn compare_keys(&mut self, ui: &Ui) {
        let typing = ui.ctx().text_edit_focused() || self.capturing.is_some() || self.sheet_open();
        let covered = self.sheet_open() || self.small;
        let holding = self.holding;
        self.holding = ui.input(|i| {
            // C alone: with Ctrl or Alt it is another key.
            let c = i.events.iter().any(|e| {
                matches!(e, Event::Key { key: Key::C, pressed: true, modifiers, .. }
                    if modifiers.is_none())
            });
            if !i.focused {
                return None;
            }
            match holding {
                Some(Held::Reader) if !covered => holding,
                Some(Held::Key) if i.key_down(Key::C) => holding,
                Some(Held::Pointer) if i.pointer.primary_down() => holding,
                Some(Held::Button) if i.key_down(Key::Space) || i.key_down(Key::Enter) => holding,
                _ if !typing && c => Some(Held::Key),
                _ => None,
            }
        });
    }

    /// The button at the foot of the picture, there while there is something to compare.
    /// Returns how much of the foot it takes.
    pub(super) fn compare_button(&mut self, ui: &mut Ui, foot: Rect) -> f32 {
        let s = &self.settings;
        let changed = !s.stack.0.is_empty()
            || s.enhance
            || s.picture.count_auto() < crate::model::Control::ALL.len();
        let split = self.split.is_some();
        if !(changed || split)
            || self.picker.is_some()
            || self.panel == Some(super::Panel::Frame)
            || self.engine.screen().is_none()
        {
            // With no button there is nothing to press it off with.
            if self.holding == Some(Held::Reader) {
                self.holding = None;
            }
            return 0.0;
        }
        let words = "Hold to compare";
        let width = theme::text_width(ui, words, theme::sans(theme::NOTE)) + 28.0;
        let corner = foot.right_bottom() - vec2(16.0 + self.right_side(), theme::GAP_M);
        // The line between before and after, open until it is closed.
        let side = if split {
            "Close before / after"
        } else {
            "Before / after"
        };
        let side_width = theme::text_width(ui, side, theme::sans(theme::NOTE)) + 28.0;
        let rect = Rect::from_min_max(corner - vec2(side_width, theme::HIT), corner);
        let look = if split {
            theme::Look::Chosen
        } else {
            theme::Look::Plain
        };
        let id = Id::unique("before-after");
        if theme::button_at(ui, rect, id, side, theme::sans(theme::NOTE), look).clicked() {
            self.split = if split { None } else { Some(0.5) };
            self.split_until = None;
        }
        if split {
            if self.holding == Some(Held::Reader) {
                self.holding = None;
            }
            return side_width + theme::GAP_M;
        }
        let corner = corner - vec2(side_width + theme::GAP_M, 0.0);
        let rect = Rect::from_min_max(corner - vec2(width, theme::HIT), corner);
        let id = Id::unique("compare");
        let r = ui.interact(rect, id, Sense::click_and_drag());
        theme::switched(&r, self.held(), words);
        let look = if self.held() {
            theme::Look::Chosen
        } else {
            theme::Look::Plain
        };
        let face = theme::look_face(theme::state(&r), look, theme::panel_fill());
        let ink = theme::surface(ui.painter(), rect, theme::R, face);
        theme::text(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            words,
            theme::sans(theme::NOTE),
            ink,
        );
        theme::focus_ring(ui.painter(), &r, theme::R);
        if ui.input(|i| i.has_accesskit_action_request(r.id, Action::Click)) {
            self.holding = match self.holding {
                Some(Held::Reader) => None,
                _ => Some(Held::Reader),
            };
            ui.ctx().request_repaint();
        }
        if r.is_pointer_button_down_on() && ui.input(|i| i.focused && i.pointer.primary_pressed()) {
            self.holding = Some(Held::Pointer);
        }
        if r.has_focus()
            && ui.input(|i| i.focused && (i.key_pressed(Key::Space) || i.key_pressed(Key::Enter)))
        {
            self.holding = Some(Held::Button);
        }
        width + side_width + 2.0 * theme::GAP_M
    }

    /// Said for as long as the plain webcam is up.
    pub(super) fn compare_words(&self, ui: &mut Ui, area: Rect, top: f32) -> f32 {
        if !self.held() {
            return top;
        }
        let words = "Your plain webcam. Only you see this.";
        let galley =
            ui.painter()
                .layout_no_wrap(words.into(), theme::bold(theme::BODY), theme::INK);
        let size = galley.size() + vec2(28.0, 14.0);
        let rect = Rect::from_min_size(egui::pos2(area.center().x - size.x / 2.0, top), size);
        // Over the panels and the picker.
        let p = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("compare-words"),
        ));
        theme::says(ui, rect, Id::unique("compare-said"), words);
        theme::fill(&p, rect, theme::R, theme::panel_fill());
        theme::outline(&p, rect, theme::R, 1.5, AMBER);
        p.galley(rect.min + vec2(14.0, 7.0), galley, theme::INK);
        rect.bottom() + theme::GAP_M
    }
}
