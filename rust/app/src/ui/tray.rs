//! Video, Adjust, the worn effects in order, "Add effect", and the signature.

use super::theme::{self, AMBER, CONTROL, INK, LINE, MUTED, NIGHT, SURFACE, TEAL, TRACK};
use super::{App, Panel, layout::Layout, mark, undo::Undo};
use crate::model::{Control, Thumb};
use eframe::egui::{
    self, Align2, CursorIcon, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui, pos2,
    vec2,
};

const GAP: f32 = 6.0;
/// The arrow at each end of a row that is too long, and the room it takes.
const END: f32 = 26.0;

fn card(ui: &mut Ui, rect: Rect, name: &str, selected: bool) -> Response {
    let response = ui.interact(rect, Id::unique(("card", name)), Sense::click_and_drag());
    theme::switched(&response, selected, name);
    let p = ui.painter();
    theme::card(p, rect, &response, selected);
    theme::focus_ring(p, &response, theme::R_CARD);
    response
}

impl App {
    pub(super) fn tray(&mut self, ui: &mut Ui, l: &Layout) {
        // Clicks on the tray itself go nowhere else.
        ui.interact(l.tray, Id::unique("tray"), Sense::CLICK | Sense::DRAG);
        theme::fill(ui.painter(), l.tray, 0, NIGHT);
        ui.painter()
            .hline(l.tray.x_range(), l.tray.top() + 0.5, Stroke::new(1.0, LINE));
        self.badge(ui, l.mark);

        // By hand: a dot on Adjust, without opening it.
        let by_hand = self.settings.picture.count_auto() < Control::ALL.len();
        let cards = [
            (Panel::Frame, "Video", l.frame_card),
            (Panel::Picture, "Adjust", l.picture_card),
            (Panel::Sources, "Sources", l.sources_card),
        ];
        for (panel, name, rect) in cards {
            let response = card(ui, rect, name, self.panel.as_ref() == Some(&panel));
            let p = ui.painter();
            let thumb =
                Rect::from_center_size(pos2(rect.center().x, rect.top() + 36.0), vec2(56.0, 54.0));
            theme::fill(p, thumb, theme::R, TEAL);
            if panel == Panel::Frame {
                mark::frame_icon(p, thumb.center());
            } else if panel == Panel::Sources {
                mark::sources_icon(p, thumb.center());
            } else {
                mark::picture_icon(p, thumb.center());
                if by_hand {
                    let dot = pos2(rect.right() - 10.0, rect.top() + 10.0);
                    p.circle_filled(dot, 5.0, AMBER);
                }
            }
            let at = pos2(rect.center().x, rect.bottom() - 13.0);
            theme::text(
                ui.painter(),
                at,
                Align2::CENTER_CENTER,
                name,
                theme::bold(theme::NOTE),
                INK,
            );
            if response.clicked() {
                self.open(Some(panel));
            }
        }
        ui.painter().vline(
            l.divider,
            l.tray.top() + 24.0..=l.tray.top() + 88.0,
            Stroke::new(1.0, CONTROL),
        );

        // Somebody who only wants a better picture gets three things, until a piece is on.
        if self.settings.simple_tray && self.settings.stack.0.is_empty() {
            self.enhance_card(ui, l);
            self.sign(ui, l.signature);
            return;
        }
        self.pieces(ui, l);

        let add = ui.interact(l.add, Id::unique("add"), Sense::click());
        theme::named(&add, "Add effect");
        let p = ui.painter();
        let face = theme::face(theme::state(&add), true, AMBER);
        theme::surface(p, l.add, theme::R_CARD, face);
        theme::text(
            p,
            l.add.center(),
            Align2::CENTER_CENTER,
            if l.compact {
                "Add\neffect"
            } else {
                "Add effect"
            },
            theme::bold(theme::LEAD),
            NIGHT,
        );
        theme::focus_ring(p, &add, theme::R_CARD);
        if add.clicked() {
            self.toggle_picker(ui.ctx());
        }
        self.sign(ui, l.signature);
    }

    /// The mark, in an amber ring while others see the person; broken in two shades of the
    /// same ring when they get the still.
    fn badge(&mut self, ui: &mut Ui, place: Rect) {
        let r = ui.interact(place, Id::unique("mark"), Sense::click());
        let s = self.engine.status();
        let (live, still) = (s.on_air, s.hidden || s.lost.is_some());
        let state = match (live, still) {
            (true, false) => "Others see you",
            (true, true) => "Others see a paused card",
            (false, _) => "Camera off",
        };
        theme::named(&r, "About Open Camera");
        theme::detail(ui, r.id, state);
        let p = ui.painter();
        let (at, radius) = (place.center(), place.width() / 2.0 - 3.0);
        if r.hovered() {
            p.circle_filled(at, radius, SURFACE);
        }
        if live {
            let width = if still { 1.5 } else { 4.0 };
            p.circle_stroke(at, radius, Stroke::new(width, AMBER));
        } else {
            p.circle_stroke(at, radius, Stroke::new(1.0, LINE));
        }
        // Inside the ring, corners and all.
        let side = radius * 1.24;
        mark::nj(p, Rect::from_center_size(at, vec2(side, side * 0.97)));
        theme::focus_ring(p, &r, theme::R_CARD);
        if r.clicked() {
            self.about = Some(ui.input(|i| i.time));
        }
        r.on_hover_text(state);
    }

    /// The signature; a press shows who made this.
    fn sign(&mut self, ui: &mut Ui, place: Rect) {
        let r = ui.interact(
            place.expand2(vec2(4.0, 12.0)),
            Id::unique("signature"),
            Sense::click(),
        );
        theme::named(&r, "Signature: who made Open Camera");
        let written = self.written(ui);
        self.signature.draw(ui.painter(), place, written);
        if r.hovered() {
            let foot = r.rect.bottom() - 4.0;
            ui.painter()
                .hline(place.x_range(), foot, Stroke::new(1.5, AMBER));
        }
        theme::focus_ring(ui.painter(), &r, theme::R);
        if r.clicked() {
            self.about = Some(ui.input(|i| i.time));
        }
    }

    /// Everything worn off with one press, and the way back.
    fn clear_all(&mut self, ui: &mut Ui, place: Rect) {
        let id = Id::unique("clear-all");
        let font = theme::bold(theme::NOTE);
        let r = theme::button_at(ui, place, id, "Clear\nall", font, theme::Look::Plain);
        theme::named(&r, "Clear all effects");
        if r.clicked() {
            let before = self.settings.stack.clone();
            self.settings.stack.0.clear();
            if matches!(self.panel, Some(Panel::Effect(_))) {
                self.panel = None;
            }
            self.offer_undo("All effects removed.", Undo::Stack(before));
        }
    }

    /// The way along a row that is longer than its room: an arrow at each end.
    fn row_ends(&mut self, ui: &mut Ui, whole: Rect, step: f32, overflow: f32) {
        for (name, sign) in [("Effects before", -1.0_f32), ("Effects after", 1.0)] {
            let edge = if sign < 0.0 {
                whole.left()
            } else {
                whole.right() - END
            };
            let place = Rect::from_min_size(pos2(edge, whole.top() + 8.0), vec2(END, 88.0));
            let more = if sign < 0.0 {
                self.scroll > 0.5
            } else {
                self.scroll < overflow - 0.5
            };
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place));
            if !more {
                child.disable();
            }
            let look = theme::Look::Plain;
            let r = theme::button_at(
                &mut child,
                place,
                Id::unique(name),
                "",
                theme::sans(theme::SMALL),
                look,
            );
            theme::named(&r, name);
            let ink = if more { INK } else { CONTROL };
            let tip = place.center() + vec2(sign * 3.0, 0.0);
            ui.painter().line(
                vec![
                    tip + vec2(sign * -6.0, -8.0),
                    tip,
                    tip + vec2(sign * -6.0, 8.0),
                ],
                Stroke::new(2.0, ink),
            );
            if r.clicked() {
                self.scroll = (self.scroll + sign * step * 2.0).clamp(0.0, overflow);
            }
        }
    }

    fn enhance_card(&mut self, ui: &mut Ui, l: &Layout) {
        let on = self.settings.enhance;
        let rect = Rect::from_min_size(
            pos2(l.divider + 12.0, l.picture_card.top()),
            vec2(178.0, l.picture_card.height()),
        );
        let response = card(ui, rect, "Enhance", on);
        let p = ui.painter();
        let at = |y: f32| rect.min + vec2(16.0, y);
        theme::text(
            p,
            at(18.0),
            Align2::LEFT_TOP,
            "Enhance",
            theme::bold(theme::LEAD),
            INK,
        );
        let words = if on {
            format!("On, {}", (self.settings.enhance_strength * 100.0).round())
        } else {
            "Off".into()
        };
        theme::text(
            p,
            at(41.0),
            Align2::LEFT_TOP,
            words,
            theme::sans(theme::SMALL),
            MUTED,
        );
        theme::text(
            p,
            at(56.0),
            Align2::LEFT_TOP,
            "Strength is in Adjust",
            theme::sans(theme::SMALL),
            MUTED,
        );
        if response.clicked() {
            self.toggle_enhance();
        }
        // The way back to every piece, without answering the question again.
        let all = Rect::from_min_size(
            pos2(rect.right() + 12.0, rect.top() + 26.0),
            vec2(96.0, 36.0),
        );
        let id = Id::unique("all-pieces");
        if theme::button_at(
            ui,
            all,
            id,
            "Show effects",
            theme::sans(theme::NOTE),
            theme::Look::Plain,
        )
        .clicked()
        {
            self.settings.simple_tray = false;
        }
    }

    fn pieces(&mut self, ui: &mut Ui, l: &Layout) {
        let width = if l.compact { 112.0 } else { 128.0 };
        let step = width + GAP;
        let count = self.settings.stack.0.len();
        let long = count as f32 * step - GAP;
        // Too long for its room: an arrow at each end, and the row between them.
        let mut strip = l.strip;
        if long > strip.width() {
            strip = strip.shrink2(vec2(END + GAP, 0.0));
        }
        let overflow = (long - strip.width()).max(0.0);
        // One put on just now is brought into sight.
        if count > std::mem::replace(&mut self.worn_before, count) {
            self.scroll = overflow;
        }
        if ui.rect_contains_pointer(l.strip) {
            let wheel = ui.input(|i| i.smooth_scroll_delta);
            self.scroll -= wheel.x + wheel.y;
        }
        self.scroll = self.scroll.clamp(0.0, overflow);
        if overflow > 0.0 {
            self.row_ends(ui, l.strip, step, overflow);
        }
        let painter = ui.painter_at(strip);
        if count == 0 {
            theme::text(
                &painter,
                strip.left_center() + vec2(4.0, 0.0),
                Align2::LEFT_CENTER,
                "No effects yet",
                theme::sans(theme::BODY),
                MUTED,
            );
        }
        let slot = |i: usize, scroll: f32| {
            Rect::from_min_size(
                pos2(strip.left() + i as f32 * step - scroll, l.tray.top() + 12.0),
                vec2(width, 88.0),
            )
        };
        // Where a dragged piece would land: None takes it off.
        let landing = |p: Pos2, scroll: f32| {
            (p.y > l.tray.top() - 24.0).then(|| {
                (((p.x - strip.left() + scroll) / step).max(0.0) as usize)
                    .min(count.saturating_sub(1))
            })
        };
        let pieces = self.settings.stack.0.clone();
        let mut change = None;
        for (i, piece) in pieces.iter().enumerate() {
            let rect = slot(i, self.scroll);
            self.thumbs.push(Thumb::Worn(piece.effect.clone()));
            let name = self
                .engine
                .info(&piece.effect)
                .map_or_else(|| "Effect not found".into(), |e| e.name.clone());
            let id = Id::unique(("piece", &piece.effect));
            let visible = strip.intersect(rect);
            // Pieces scrolled out of sight stay reachable with Tab.
            let response = ui.interact(
                rect.intersect(strip.expand(1.0)),
                id,
                Sense::click_and_drag(),
            );
            theme::named(&response, &name);
            let worth = (piece.strength * 100.0).round();
            let on_off = if piece.on { "on" } else { "off" };
            theme::detail(ui, response.id, &format!("Strength {worth}, {on_off}"));
            if response.gained_focus() {
                if rect.left() < strip.left() {
                    self.scroll -= strip.left() - rect.left();
                } else if rect.right() > strip.right() {
                    self.scroll += rect.right() - strip.right();
                }
            }
            let selected = matches!(&self.panel, Some(Panel::Effect(e)) if *e == piece.effect);
            theme::card(&painter, rect, &response, selected);

            let thumb = Rect::from_min_size(rect.min + vec2(7.0, 7.0), vec2(50.0, 50.0));
            theme::fill(&painter, thumb, theme::R, TEAL);
            if self
                .engine
                .thumb(&Thumb::Worn(piece.effect.clone()))
                .is_none()
            {
                // No picture to show: the effect's first letter, not an empty square.
                theme::text(
                    &painter,
                    thumb.center(),
                    Align2::CENTER_CENTER,
                    name.chars().next().unwrap_or(' '),
                    theme::display(theme::LETTER),
                    INK,
                );
            }
            if let Some(t) = self.engine.thumb(&Thumb::Worn(piece.effect.clone())) {
                let tint = if piece.on {
                    theme::TINT_ON
                } else {
                    theme::TINT_OFF
                };
                let mut cut = ui.new_child(egui::UiBuilder::new().max_rect(visible));
                cut.set_clip_rect(visible);
                egui::Image::new((t.id, thumb.size()))
                    .uv(t.uv)
                    .corner_radius(theme::R)
                    .tint(tint)
                    .paint_at(&cut, thumb);
            }
            theme::text(
                &painter,
                pos2(rect.right() - 32.0, rect.top() + 7.0),
                Align2::RIGHT_TOP,
                // The narrow card of a small window has no room for the sign.
                format!(
                    "{}{}",
                    (piece.strength * 100.0).round(),
                    if width < 120.0 { "" } else { "%" }
                ),
                theme::sans(theme::SMALL),
                INK,
            );
            let clip = painter.with_clip_rect(rect.shrink(5.0).intersect(strip));
            theme::text(
                &clip,
                pos2(rect.left() + 8.0, rect.top() + 61.0),
                Align2::LEFT_TOP,
                &name,
                theme::bold(theme::SMALL),
                if piece.on { INK } else { MUTED },
            );
            let bar = Rect::from_min_size(
                pos2(rect.left() + 8.0, rect.bottom() - 10.0),
                vec2(width - 16.0, 6.0),
            );
            theme::fill(&painter, bar, theme::R_BAR, TRACK);
            let mut filled = bar;
            filled.set_width(bar.width() * piece.strength);
            theme::fill(
                &painter,
                filled,
                theme::R_BAR,
                if piece.on { AMBER } else { CONTROL },
            );
            theme::focus_ring(&painter, &response, theme::R_CARD);

            // The eye and the strength bar sit on top of the card.
            let eye = Rect::from_center_size(
                pos2(rect.right() - 17.0, rect.top() + 45.0),
                vec2(32.0, 32.0),
            );
            let eye_response = ui.interact(eye.intersect(strip), id.with("eye"), Sense::click());
            let words = if piece.on { "Switch off" } else { "Switch on" };
            theme::named(&eye_response, &format!("{words} {name}"));
            let state = theme::state(&eye_response);
            if state != theme::State::Rest {
                let face = theme::face(state, false, SURFACE);
                theme::surface(&painter, eye.shrink(3.0), theme::R_SMALL, face);
            }
            mark::eye(&painter, eye.center(), piece.on, theme::sign(state));
            theme::focus_ring(&painter, &eye_response, theme::R_SMALL);
            if eye_response.clicked() {
                self.settings.stack.0[i].on = !piece.on;
            }
            // Off with one press, without opening anything.
            let off = Rect::from_center_size(
                pos2(rect.right() - 16.0, rect.top() + 15.0),
                vec2(28.0, 28.0),
            );
            let r = ui.interact(off.intersect(strip), id.with("off"), Sense::click());
            theme::named(&r, &format!("Remove {name}"));
            let state = theme::state(&r);
            if state != theme::State::Rest {
                theme::fill(&painter, off.shrink(2.0), theme::R_SMALL, theme::DANGER);
            }
            for d in [vec2(4.5, 4.5), vec2(4.5, -4.5)] {
                painter.line_segment(
                    [off.center() - d, off.center() + d],
                    Stroke::new(
                        1.8,
                        if state == theme::State::Rest {
                            MUTED
                        } else {
                            INK
                        },
                    ),
                );
            }
            theme::focus_ring(&painter, &r, theme::R_SMALL);
            if r.clicked() {
                change = Some((i, None));
            }
            let grab = ui.interact(
                bar.expand2(vec2(0.0, 9.0)).intersect(strip),
                id.with("bar"),
                // The keyboard changes strength on the card itself.
                Sense::CLICK | Sense::DRAG,
            );
            if grab.hovered() || grab.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            // A screen reader sets the strength here too.
            let mut asked = f64::from(worth);
            theme::range(
                ui,
                &grab,
                &format!("{name} strength"),
                &mut asked,
                (0.0, 100.0),
                5.0,
            );
            theme::detail(ui, grab.id, &format!("{worth}"));
            if asked != f64::from(worth) {
                self.settings.stack.0[i].strength = (asked as f32 / 100.0).clamp(0.0, 1.0);
            }
            if (grab.dragged() || grab.clicked())
                && let Some(p) = grab.interact_pointer_pos()
            {
                self.settings.stack.0[i].strength =
                    ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            }

            if response.clicked() {
                self.open(Some(Panel::Effect(piece.effect.clone())));
                response.request_focus();
            }
            if response.drag_started() {
                self.drag = Some(piece.effect.clone());
            }
            if response.has_focus() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    );
                });
                let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
                let moved = |key| ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, key));
                if pressed(Key::Delete) || pressed(Key::Backspace) {
                    change = Some((i, None));
                }
                if moved(Key::ArrowLeft) && i > 0 {
                    change = Some((i, Some(i - 1)));
                }
                if moved(Key::ArrowRight) && i + 1 < count {
                    change = Some((i, Some(i + 1)));
                }
                if pressed(Key::E) {
                    self.settings.stack.0[i].on = !piece.on;
                }
                let steps = f32::from(u8::from(pressed(Key::ArrowUp)))
                    - f32::from(u8::from(pressed(Key::ArrowDown)));
                if steps != 0.0 {
                    let s = &mut self.settings.stack.0[i].strength;
                    *s = (*s + steps * 0.05).clamp(0.0, 1.0);
                }
            }
            if response.drag_stopped()
                && self.drag.take().is_some()
                && let Some(p) = response.interact_pointer_pos()
            {
                change = Some((i, landing(p, self.scroll)));
            }
        }
        if let Some(dragged) = &self.drag
            && let Some(p) = ui.input(|i| i.pointer.latest_pos())
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let name = self
                .engine
                .info(dragged)
                .map_or(dragged.as_str(), |e| &e.name);
            let top = ui
                .ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("drag")));
            let ghost = Rect::from_center_size(p, vec2(width, 40.0));
            theme::fill(&top, ghost, theme::R_CARD, SURFACE);
            theme::outline(&top, ghost, theme::R_CARD, 2.0, AMBER);
            let words = match landing(p, self.scroll) {
                Some(to) => {
                    let x = slot(to, self.scroll).left() - GAP / 2.0;
                    painter.vline(
                        x,
                        l.tray.top() + 12.0..=l.tray.top() + 100.0,
                        Stroke::new(3.0, AMBER),
                    );
                    name.to_owned()
                }
                None => format!("Remove {name}"),
            };
            theme::text(
                &top,
                ghost.center(),
                Align2::CENTER_CENTER,
                words,
                theme::bold(theme::NOTE),
                INK,
            );
        }
        if overflow > 0.0 {
            let track = Rect::from_min_max(
                pos2(strip.left(), l.tray.bottom() - 9.0),
                pos2(strip.right(), l.tray.bottom() - 3.0),
            );
            let r = ui.interact(
                track.expand2(vec2(0.0, 3.0)),
                Id::unique("worn-bar"),
                Sense::CLICK | Sense::DRAG,
            );
            let w = track.width() * strip.width() / (strip.width() + overflow);
            if (r.dragged() || r.clicked())
                && let Some(p) = r.interact_pointer_pos()
            {
                let part = (p.x - track.left() - w / 2.0) / (track.width() - w);
                self.scroll = overflow * part.clamp(0.0, 1.0);
            }
            let x = track.left() + (track.width() - w) * self.scroll / overflow;
            theme::fill(ui.painter(), track, 3, TRACK);
            let handle = Rect::from_min_size(pos2(x, track.top()), vec2(w, track.height()));
            theme::fill(ui.painter(), handle, 3, theme::knob(theme::state(&r)));
        }
        if count > 0 {
            self.clear_all(ui, l.clear);
        }
        match change {
            Some((from, Some(to))) => self.settings.stack.move_to(from, to),
            Some((at, None)) => self.remove_effect(at),
            None => {}
        }
    }
}
