//! The row of saved looks above the tray, and the panel where the global keys are chosen.

use super::theme::{self, AMBER, INK, LINE, MUTED};
use super::{App, Panel, Undo};
use crate::hotkeys::{self, Action, Combo};
use crate::model::Look;
use eframe::egui::{
    self, Align2, CursorIcon, Event, Id, Key, Modifiers, Rect, Role, Sense, Ui, WidgetInfo, pos2,
    vec2,
};

/// The keys that work only while this window is in front.
const IN_WINDOW: [(&str, &str); 14] = [
    ("Ctrl+F", "Add effect"),
    ("C held", "Show the plain webcam"),
    ("L", "Keep the looks row"),
    ("F", "Keep an effect in Mine"),
    ("E", "Effect on or off"),
    ("Delete", "Remove the effect"),
    ("↑ ↓", "Effect strength"),
    ("Ctrl+← →", "Move the effect or look"),
    ("Alt+1 to 9", "Colour effects"),
    ("Ctrl+Shift+M", "Mirror"),
    ("Ctrl+Shift+R", "Reset all to Auto"),
    ("F5 or Ctrl+R", "Look for webcams"),
    ("Tab", "Next button"),
    ("Esc", "Close"),
];

/// The row takes this much of the picture's foot.
pub const ROW: f32 = 52.0;

/// "Holds 3 effects, zoom 1.4 and light".
fn holds(look: &Look) -> String {
    let count = look.pieces.0.len();
    let mut parts = vec![match count {
        1 => "1 effect".to_owned(),
        n => format!("{n} effects"),
    }];
    if let Some(f) = &look.framing {
        parts.push(format!("zoom {:.1}", f.zoom));
    }
    if look.picture.is_some() {
        parts.push("light".into());
    }
    format!("Holds {}", super::surprise::listed_names(&parts))
}

/// The narrowest the box for a look's name is.
const NAME_BOX: f32 = 150.0;

impl App {
    /// Shown whenever something is worn or there are looks to use; never over the picker.
    pub(super) fn looks_shown(&self) -> bool {
        self.picker.is_none()
            && (self.small
                || self.settings.looks_open
                || !self.settings.stack.0.is_empty()
                || self.settings.looks.len() >= 2)
    }

    /// Puts a saved look on, with a short cross-fade.
    pub fn wear_look(&mut self, at: usize) {
        let Some(look) = self.settings.looks.get(at) else {
            return;
        };
        // Effects that are in no look would be lost.
        let worn = &self.settings.stack;
        let unsaved = !worn.0.is_empty() && self.settings.looks.iter().all(|l| &l.pieces != worn);
        let source = match self.engine.status().source {
            // No webcam picture yet: the zoom is fitted to what is asked for.
            [w, h] if w > 0.0 && h > 0.0 => [w, h],
            _ => self.settings.framing.size.map(|v| v as f32),
        };
        let look = look.clone();
        let s = &mut self.settings;
        let before = (s.stack.clone(), s.framing, s.picture, s.before_enhance);
        look.put_on(&mut s.stack, &mut s.framing, &mut s.picture, source);
        // Enhance switched off later gives back the look's light, not the one before it.
        if s.enhance && look.picture.is_some() {
            s.before_enhance = look.picture;
        }
        let moved = s.framing != before.1 || s.picture != before.2;
        let changed = s.stack != before.0;
        // No movement when Windows asks for none.
        if changed && self.motion > 0.0 {
            self.fade = self.fade.wrapping_add(1);
        }
        if moved || (changed && unsaved) {
            let (stack, framing, picture, enhanced) = before;
            let back = Undo::Wore {
                stack,
                framing,
                picture,
                enhanced,
            };
            self.offer_undo(format!("Using {}.", look.name), back);
        }
    }

    pub(super) fn save_look(&mut self) {
        let looks = &mut self.settings.looks;
        if self.settings.stack.0.is_empty() {
            self.say("Add an effect first, then save it as a look.".into());
        } else if let Some(same) = looks
            .iter()
            .find(|l| l.pieces == self.settings.stack && l.framing.is_none() && l.picture.is_none())
        {
            let words = format!("This is already saved as {}.", same.name);
            self.say(words);
        } else {
            let name = (1..)
                .map(|n| format!("My look {n}"))
                .find(|n| looks.iter().all(|l| &l.name != n))
                .unwrap_or_default();
            looks.push(Look {
                name,
                pieces: self.settings.stack.clone(),
                ..Default::default()
            });
        }
    }

    /// One row: the looks in order, then "Save this look" and "Shortcuts". The wheel scrolls it.
    pub(super) fn looks_row(&mut self, ui: &mut Ui, row: Rect) {
        let font = theme::bold(theme::NOTE);
        let names: Vec<String> = self
            .settings
            .looks
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{}  {}", i + 1, l.name))
            .collect();
        let tail = if self.small {
            Vec::new()
        } else {
            vec!["Save this look", "Shortcuts"]
        };
        // A look's button has room for its "..." too.
        let dots = if self.small { 0.0 } else { 24.0 };
        let mut widths: Vec<f32> = names
            .iter()
            .map(|s| theme::text_width(ui, s, font.clone()) + 27.0 + dots)
            .chain(
                tail.iter()
                    .map(|s| theme::text_width(ui, s, font.clone()) + 27.0),
            )
            .collect();
        // The looks after the name box make room for it.
        if let Some(width) = self.renaming.as_ref().and_then(|r| widths.get_mut(r.0)) {
            *width = width.max(NAME_BOX);
        }
        let whole: f32 = widths.iter().map(|w| w + 8.0).sum();
        if (whole - self.looks_need).abs() > 0.5 {
            self.looks_need = whole;
            ui.ctx().request_repaint();
        }
        // A little too wide: each button gives up some padding before any is cut.
        let over = whole - theme::GAP_M - row.width();
        let count = widths.len().max(1) as f32;
        if over > 0.0 && over <= 10.0 * count {
            widths.iter_mut().for_each(|w| *w -= over / count);
        }
        let shown: f32 = widths.iter().map(|w| w + theme::GAP_M).sum();
        let overflow = (shown - theme::GAP_M - row.width()).max(0.0);
        if ui.rect_contains_pointer(row) {
            let wheel = ui.input(|i| i.smooth_scroll_delta);
            self.looks_scroll -= wheel.x + wheel.y;
        }
        self.looks_scroll = self.looks_scroll.clamp(0.0, overflow);
        let mut x = row.left() - self.looks_scroll;
        let rects: Vec<Rect> = widths
            .iter()
            .map(|&w| {
                let r = Rect::from_min_size(pos2(x, row.top() + 8.0), vec2(w, 36.0));
                x += w + theme::GAP_M;
                r
            })
            .collect();
        let painter = ui.painter_at(row.expand(4.0));
        let count = names.len();
        let mut moved: Option<(usize, usize)> = None;
        let mut wear = None;
        for (i, (name, &rect)) in names.iter().zip(&rects).enumerate() {
            let id = Id::unique(("worn-look", i));
            if self.renaming.as_ref().is_some_and(|r| r.0 == i) {
                self.rename_box(ui, rect);
                continue;
            }
            let r = ui.interact(rect.intersect(row.expand(1.0)), id, Sense::click_and_drag());
            let on = self.settings.looks[i].pieces == self.settings.stack;
            theme::switched(&r, on, name);
            let look = if on {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            };
            let face = theme::look_face(theme::state(&r), look, theme::panel_fill());
            let ink = theme::surface(&painter, rect, theme::R, face);
            if on {
                theme::outline(&painter, rect, theme::R, 2.0, face.line);
            }
            theme::text(
                &painter,
                rect.center() - vec2(dots / 2.0, 0.0),
                Align2::CENTER_CENTER,
                name,
                font.clone(),
                ink,
            );
            theme::focus_ring(&painter, &r, theme::R);
            if !self.small {
                let spot = Rect::from_min_max(pos2(rect.right() - 28.0, rect.top()), rect.max);
                let more = ui.interact(
                    spot.intersect(row.expand(1.0)),
                    Id::unique(("look-more", i)),
                    Sense::click(),
                );
                let words = format!("Change {}", self.settings.looks[i].name);
                theme::named(&more, &words);
                if more.hovered() {
                    theme::outline(&painter, spot.shrink(3.0), theme::R_SMALL, 1.0, ink);
                }
                for dy in [-5.0, 0.0, 5.0] {
                    painter.circle_filled(spot.center() + vec2(0.0, dy), 1.6, ink);
                }
                theme::focus_ring(&painter, &more, theme::R);
                if more.clicked() || r.secondary_clicked() {
                    self.look_menu = Some((i, rect.left_top()));
                }
            }
            if r.clicked() {
                wear = Some(i);
            }
            if r.has_focus() {
                let pressed = |k| ui.input_mut(|s| s.consume_key(Modifiers::COMMAND, k));
                if pressed(Key::ArrowLeft) && i > 0 {
                    moved = Some((i, i - 1));
                }
                if pressed(Key::ArrowRight) && i + 1 < count {
                    moved = Some((i, i + 1));
                }
            }
            if r.dragged()
                && let Some(p) = r.interact_pointer_pos()
            {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                painter.vline(p.x, rect.y_range(), egui::Stroke::new(3.0, AMBER));
            }
            if r.drag_stopped()
                && let Some(p) = r.interact_pointer_pos()
            {
                // Its new place is the number of other looks left of where it was let go.
                let to = rects[..count]
                    .iter()
                    .enumerate()
                    .filter(|&(j, other)| j != i && other.center().x < p.x)
                    .count();
                moved = Some((i, to));
            }
        }
        // Cut at the row's end, as the looks are, so that nothing beside it is painted over.
        let mut cut = ui.new_child(egui::UiBuilder::new().max_rect(row));
        cut.set_clip_rect(row.expand(4.0).intersect(ui.clip_rect()));
        for (words, &rect) in tail.iter().zip(&rects[count..]) {
            let id = Id::unique(("looks-tail", words));
            let r = theme::button_at(&mut cut, rect, id, words, font.clone(), theme::Look::Plain);
            if r.clicked() {
                if *words == "Shortcuts" {
                    self.open(Some(Panel::Keys));
                } else {
                    self.save_look();
                }
            }
        }
        if let Some(i) = wear {
            self.wear_look(i);
        }
        if let Some((from, to)) = moved {
            let look = self.settings.looks.remove(from);
            self.settings.looks.insert(to, look);
        }
    }

    fn rename_box(&mut self, ui: &mut Ui, rect: Rect) {
        let Some((at, mut name)) = self.renaming.take() else {
            return;
        };
        let id = Id::unique("rename");
        let size = vec2(rect.width(), rect.height());
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(rect.min, size)));
        let r = theme::text_box(&mut child, size, id, "Name of the look", &mut name, "Name");
        if r.lost_focus() {
            let name = name.trim();
            if !ui.input(|i| i.key_pressed(Key::Escape))
                && !name.is_empty()
                && let Some(look) = self.settings.looks.get_mut(at)
            {
                look.name = name.chars().take(40).collect();
            }
            return;
        }
        // Asked for until it is given: the box is new in this frame.
        if !r.has_focus() {
            r.request_focus();
        }
        self.renaming = Some((at, name));
    }

    /// The list of one look: rename, replace, share, delete.
    pub(super) fn look_list(&mut self, ui: &mut Ui) {
        let Some((at, corner)) = self.look_menu else {
            return;
        };
        let Some(look) = self.settings.looks.get(at).cloned() else {
            self.look_menu = None;
            return;
        };
        let rows = [
            ("Rename", None),
            ("Replace with what I wear", None),
            ("Also keep zoom", Some(look.framing.is_some())),
            ("Also keep light", Some(look.picture.is_some())),
            ("Share", None),
            ("Delete", None),
        ];
        let corner = corner - vec2(0.0, 6.0);
        // The list opens above its button, and a click on that button must not close it.
        let holds = holds(&look);
        let (chosen, close) = super::menu::list(
            ui,
            "look",
            corner,
            Align2::LEFT_BOTTOM,
            260.0,
            Some(&holds),
            &rows,
        );
        // A tick is changed with the list left open, to see what the look holds now.
        let close = close && !matches!(chosen, Some(2 | 3));
        let again = ui
            .ctx()
            .read_response(Id::unique(("look-more", at)))
            .is_some_and(|r| r.clicked());
        if close && !again {
            self.look_menu = None;
        }
        let before = self.settings.looks.clone();
        match chosen {
            Some(0) => self.renaming = Some((at, look.name)),
            Some(1) if !self.settings.stack.0.is_empty() => {
                let s = &mut self.settings;
                let kept = &mut s.looks[at];
                kept.pieces = s.stack.clone();
                kept.framing = kept.framing.map(|_| s.framing);
                kept.picture = kept.picture.map(|_| s.picture);
                let words = format!("{} now holds what you wear.", look.name);
                self.offer_undo(words, Undo::Looks(before));
            }
            Some(1) => self.say("Add an effect first.".into()),
            Some(2) => {
                let kept = &mut self.settings.looks[at];
                if kept.framing.take().is_some() {
                    let words = format!("{} no longer keeps zoom.", look.name);
                    self.offer_undo(words, Undo::Looks(before));
                } else {
                    kept.framing = Some(self.settings.framing);
                }
            }
            Some(3) => {
                let kept = &mut self.settings.looks[at];
                if kept.picture.take().is_some() {
                    let words = format!("{} no longer keeps light.", look.name);
                    self.offer_undo(words, Undo::Looks(before));
                } else {
                    kept.picture = Some(self.settings.picture);
                }
            }
            Some(4) => self.share_look(&look),
            Some(5) => {
                self.settings.looks.remove(at);
                self.offer_undo(format!("{} deleted.", look.name), Undo::Looks(before));
            }
            _ => {}
        }
    }

    /// While a key is being chosen every press belongs to the choice.
    pub(super) fn capture_key(&mut self, ui: &mut Ui) {
        let Some(action) = self.capturing else { return };
        if self.panel != Some(Panel::Keys) {
            self.capturing = None;
            return;
        }
        let pressed = ui.input_mut(|i| {
            let mut found = None;
            i.events.retain(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    found = Some((*key, *modifiers));
                    false
                }
                _ => true,
            });
            found
        });
        let Some((key, held)) = pressed else { return };
        if key == Key::Escape {
            self.capturing = None;
            return;
        }
        let mut words = String::new();
        for (on, word) in [
            (held.ctrl, "Ctrl+"),
            (held.alt, "Alt+"),
            (held.shift, "Shift+"),
        ] {
            if on {
                words.push_str(word);
            }
        }
        words.push_str(key.name());
        if let Some(c) = Combo::parse(&words) {
            let used =
                Action::all().find(|&a| a != action && hotkeys::combo(&self.settings.keys, a) == c);
            match used {
                Some(other) => self.say(format!("{} is already {}.", c.text(), other.name())),
                None => {
                    self.settings.keys.insert(action.key(), c.text());
                    self.capturing = None;
                }
            }
        }
    }

    pub(super) fn keys_panel(&mut self, ui: &mut Ui) {
        ui.label(
            egui::RichText::new("Shortcuts")
                .font(theme::display(theme::TITLE))
                .color(INK),
        );
        ui.label(
            egui::RichText::new("They work while another program is in front.")
                .font(theme::sans(theme::NOTE))
                .color(MUTED),
        );
        ui.add_space(theme::GAP_XS);
        let taken = self
            .hotkeys
            .as_ref()
            .map_or_else(|| self.shown_taken.clone(), |h| h.taken());
        if let Some(words) = hotkeys::refused(&taken) {
            ui.label(
                egui::RichText::new(words)
                    .font(theme::sans(theme::NOTE))
                    .color(AMBER),
            );
        }
        ui.spacing_mut().item_spacing.y = theme::GAP_XS;
        for action in Action::all() {
            let c = hotkeys::combo(&self.settings.keys, action);
            let look = match action {
                Action::Look(i) => self.settings.looks.get(usize::from(i)),
                _ => None,
            };
            let name = look.map_or_else(
                || action.name(),
                |l| format!("{}: {}", action.name(), l.name),
            );
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let button = Rect::from_min_max(pos2(rect.right() - 140.0, rect.top()), rect.max);
            theme::text(
                &ui.painter_at(Rect::from_min_max(
                    rect.min,
                    pos2(button.left() - 8.0, rect.bottom()),
                )),
                rect.left_center(),
                Align2::LEFT_CENTER,
                &name,
                theme::sans(theme::BODY),
                INK,
            );
            let words = if self.capturing == Some(action) {
                "Press the keys…".to_string()
            } else {
                c.text()
            };
            let refused = taken.iter().any(|t| t.0 == action);
            let style = if self.capturing == Some(action) {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            };
            let id = Id::unique(("key", action.key()));
            let r = theme::button_at(ui, button, id, &words, theme::sans(theme::BODY), style);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name}, {words}")));
            if refused {
                theme::outline(ui.painter(), button, theme::R, 2.0, AMBER);
            }
            if r.clicked() {
                self.capturing = Some(action);
            }
        }
        ui.add_space(theme::GAP_S);
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            egui::Stroke::new(1.0, LINE),
        );
        ui.add_space(theme::GAP_S);
        ui.horizontal_wrapped(|ui| {
            let on = self.settings.hotkeys;
            if theme::toggle(ui, if on { "Shortcuts on" } else { "Shortcuts off" }, on).clicked() {
                self.settings.hotkeys = !on;
            }
            if theme::chip(ui, "Reset shortcuts").clicked() {
                let before = std::mem::take(&mut self.settings.keys);
                self.offer_undo("Shortcuts were reset.", Undo::Keys(before));
                self.capturing = None;
            }
        });
        ui.add_space(theme::GAP_L);
        ui.label(
            egui::RichText::new("In this window")
                .font(theme::bold(theme::LEAD))
                .color(INK),
        );
        for (keys, what) in IN_WINDOW {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            theme::text(
                ui.painter(),
                rect.left_center(),
                Align2::LEFT_CENTER,
                what,
                theme::sans(theme::NOTE),
                INK,
            );
            theme::text(
                ui.painter(),
                rect.right_center(),
                Align2::RIGHT_CENTER,
                keys,
                theme::sans(theme::NOTE),
                MUTED,
            );
        }
    }
}
