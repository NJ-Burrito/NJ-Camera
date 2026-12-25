//! The picture: fitted above the tray, the fold, the crop handles and dragging the picture.

use super::theme::{self, AMBER, INK, NIGHT};
use super::{App, Panel, layout};
use crate::engine::{Command, Shown};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Key, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

/// The round handle on the line, and how near the line the mouse takes hold of it.
const HANDLE: f32 = 18.0;
const NEAR: f32 = 14.0;

fn picture(painter: &egui::Painter, shown: Shown, place: Rect, outline: &[Pos2], tint: Color32) {
    let mut mesh = Mesh::with_texture(shown.id);
    for &p in outline {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: p,
            uv: shown.uv.lerp_inside(vec2(
                (p.x - place.left()) / place.width(),
                (p.y - place.top()) / place.height(),
            )),
            color: tint,
        });
    }
    for i in 2..outline.len() as u32 {
        mesh.add_triangle(0, i - 1, i);
    }
    painter.add(Shape::mesh(mesh));
}

fn corners(r: Rect) -> [Pos2; 4] {
    [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
}

impl App {
    pub(super) fn stage(&mut self, ui: &mut Ui, area: Rect) {
        if self.panel == Some(Panel::Frame) {
            self.crop(ui, area);
            return;
        }
        let framing = self.settings.framing;
        let aspect = framing.size[0] as f32 / framing.size[1] as f32;
        // With a panel at a side the picture moves into the rest of the width.
        let inset = |name: &str, width: f32| {
            ui.ctx()
                .animate_value_with_time(Id::unique(name), width, self.motion)
        };
        let left = inset(
            "inset-left",
            match self.panel {
                Some(Panel::Effect(_) | Panel::Keys | Panel::Sources) => layout::FRAME_PANEL + 34.0,
                _ => 0.0,
            },
        );
        let right = inset("inset-right", self.right_side());
        let free = Rect::from_min_max(
            area.min + vec2(left, 0.0),
            pos2(
                (area.right() - right).max(area.left() + left + 120.0),
                area.bottom(),
            ),
        );
        let resting = if left + right > 0.5 {
            layout::fit(aspect, free)
        } else {
            layout::place(aspect, area)
        };
        self.picture_at = resting;
        // With the picker open the picture moves up into the band above it, a little of its
        // foot behind the panel, so a hat or a crown being tried stays in sight.
        let open = ui.ctx().animate_value_with_time(
            Id::unique("lift"),
            f32::from(u8::from(self.picker.is_some())),
            self.motion,
        );
        let band = Rect::from_min_max(
            area.min,
            pos2(
                area.right(),
                area.top() + (area.height() - layout::picker(area).height()) * 1.1,
            ),
        );
        let lifted = layout::fit(aspect, band);
        let place = Rect::from_min_max(
            resting.min + (lifted.min - resting.min) * open,
            resting.max + (lifted.max - resting.max) * open,
        );
        self.picture_now = place;
        let response = ui.interact(area, Id::unique("picture"), Sense::CLICK | Sense::DRAG);
        let painter = ui.painter_at(area);
        let Some(screen) = self.engine.screen() else {
            self.waiting(ui, area);
            return;
        };
        picture(&painter, screen, place, &corners(place), theme::TINT_ON);

        self.before_and_after(ui, &painter, place);

        // Dragging: the line compares, the rest of the picture pans.
        let on_line = |x: f32| (x - self.split_at(place)).abs() <= NEAR;
        let hover = response.hover_pos();
        let over = self.split.is_some() && hover.is_some_and(|p| on_line(p.x));
        if over || self.split_grab {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if response.drag_started()
            && self.split.is_some()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            self.split_grab = on_line(p.x);
            // Taken by the hand, it no longer goes away by itself.
            self.split_until = None;
        }
        if response.dragged() {
            if self.split_grab {
                if let Some(p) = response.interact_pointer_pos() {
                    let share = (p.x - place.left()) / place.width();
                    self.split = Some(share.clamp(0.02, 0.98));
                }
            } else if self.picker.is_none() {
                let k = framing.crop(self.engine.status().source)[2] / place.width();
                let d = response.drag_delta();
                let flip = if framing.mirror { -1.0 } else { 1.0 };
                self.settings
                    .framing
                    .pan(-d.x * k * flip, -d.y * k, self.engine.status().source);
            }
        }
        if response.drag_stopped() {
            self.split_grab = false;
        }
        self.wheel_zoom(ui, &response);
    }

    fn split_at(&self, place: Rect) -> f32 {
        place.left() + place.width() * self.split.unwrap_or(0.5)
    }

    /// The plain webcam left of a straight line, the finished picture right of it.
    fn before_and_after(&mut self, ui: &mut Ui, painter: &egui::Painter, place: Rect) {
        let Some(share) = self.split else { return };
        let x = self.split_at(place);
        if let Some(plain) = self.engine.plain() {
            let left = place.with_max_x(x);
            picture(painter, plain, place, &corners(left), theme::TINT_ON);
        }
        painter.vline(x, place.y_range(), Stroke::new(4.0, theme::SHADE_EDGE));
        painter.vline(x, place.y_range(), Stroke::new(2.0, INK));
        let middle = pos2(x, painter.clip_rect().intersect(place).center().y);
        let grip = Rect::from_center_size(middle, vec2(HANDLE, HANDLE) * 2.0);
        let r = ui.interact(grip, Id::unique("split"), Sense::focusable_noninteractive());
        // The mouse uses the whole line; the keyboard and a screen reader use the handle.
        let mut percent = f64::from(share * 100.0).round();
        let was = percent;
        theme::range(ui, &r, "Before and after", &mut percent, (2.0, 98.0), 5.0);
        if r.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    r.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                );
            });
            let step = ui.input(|i| {
                i.num_presses(Key::ArrowRight) as f64 - i.num_presses(Key::ArrowLeft) as f64
            });
            percent = (percent + step * 5.0).clamp(2.0, 98.0);
        }
        if percent != was {
            self.split = Some(percent as f32 / 100.0);
        }
        painter.circle(middle, HANDLE, NIGHT, Stroke::new(2.0, INK));
        for side in [-1.0, 1.0] {
            let at = |dx: f32, dy: f32| middle + vec2(side * dx, dy);
            painter.line(
                vec![at(6.0, -5.0), at(11.0, 0.0), at(6.0, 5.0)],
                Stroke::new(2.0, INK),
            );
        }
        theme::focus_ring(painter, &r, HANDLE as u8);
        for (words, side) in [("Before", -1.0), ("After", 1.0)] {
            let font = theme::bold(theme::NOTE);
            let width = theme::text_width(ui, words, font.clone()) + 20.0;
            let centre = pos2(x + side * (width / 2.0 + 10.0), middle.y + HANDLE + 24.0);
            let tag = Rect::from_center_size(centre, vec2(width, 26.0));
            if place.x_range().contains(tag.left()) && place.x_range().contains(tag.right()) {
                theme::fill(painter, tag, theme::R_SMALL, theme::panel_fill());
                theme::text(
                    painter,
                    tag.center(),
                    Align2::CENTER_CENTER,
                    words,
                    font,
                    INK,
                );
            }
        }
    }

    fn wheel_zoom(&mut self, ui: &Ui, response: &egui::Response) {
        if !response.hovered() {
            return;
        }
        // The plain wheel zooms only while Video is open, so that what others see does not
        // change by accident. With Ctrl it zooms anywhere.
        let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let wheel = if self.panel == Some(Panel::Frame) {
            wheel
        } else {
            0.0
        };
        let by = (wheel / 400.0).exp() * pinch;
        if by != 1.0 {
            let source = self.engine.status().source;
            let zoom = self.settings.framing.zoom * by;
            self.settings.framing.set_zoom(zoom, source);
        }
    }

    /// How much of the width a panel at the right takes.
    pub(super) fn right_side(&self) -> f32 {
        if self.panel == Some(Panel::Picture) {
            layout::PICTURE_PANEL + 34.0
        } else if self.record_bar_shown() {
            super::record::WIDTH + 34.0
        } else {
            0.0
        }
    }

    /// "Zoom 1.4 · Reset" at the foot of the picture while it is zoomed. Returns the room
    /// it takes of that line.
    pub(super) fn zoom_words(&mut self, ui: &mut Ui, foot: Rect) -> f32 {
        let zoom = self.settings.framing.zoom;
        if zoom <= 1.001 || self.picker.is_some() || self.panel == Some(Panel::Frame) {
            return 0.0;
        }
        let words = format!("Zoom {zoom:.1} · Reset");
        let width = theme::text_width(ui, &words, theme::sans(theme::NOTE)) + 28.0;
        let corner = foot.right_bottom() - vec2(16.0 + self.right_side(), theme::GAP_M);
        let rect = Rect::from_min_max(corner - vec2(width, 36.0), corner);
        let id = Id::unique("zoom-reset");
        let font = theme::sans(theme::NOTE);
        if theme::button_at(ui, rect, id, &words, font, theme::Look::Plain).clicked() {
            let before = self.settings.framing;
            let source = self.engine.status().source;
            self.settings.framing.set_zoom(1.0, source);
            self.offer_undo("Zoom was reset.", super::Undo::Framing(before));
        }
        width + theme::GAP_M
    }

    fn waiting(&mut self, ui: &mut Ui, area: Rect) {
        if let Some(why) = self.engine.status().lost {
            self.lost_webcam(ui, area, why);
            return;
        }
        let started = self.engine.status().camera.is_some();
        let words = if started {
            "Opening the webcam…"
        } else {
            "The webcam is not running."
        };
        theme::text(
            ui.painter(),
            area.center() - vec2(0.0, 30.0),
            Align2::CENTER_CENTER,
            words,
            theme::display(theme::SHEET),
            INK,
        );
        let rect = Rect::from_center_size(area.center() + vec2(0.0, 24.0), vec2(180.0, 44.0));
        if theme::button_at(
            ui,
            rect,
            Id::unique("start"),
            "Open webcam",
            theme::bold(theme::LEAD),
            theme::Look::Amber,
        )
        .clicked()
        {
            self.engine.send(Command::Refresh);
        }
    }

    /// While the Frame panel is open the whole camera picture is shown with the crop on it,
    /// beside the panel.
    fn crop(&mut self, ui: &mut Ui, area: Rect) {
        let space = Rect::from_min_max(
            pos2(area.left() + layout::FRAME_PANEL + 44.0, area.top() + 12.0),
            area.max - vec2(22.0 + self.right_side(), 22.0),
        );
        let status_source = self.engine.status().source;
        let [sw, sh] = self.settings.framing.turned(status_source);
        let place = layout::fit(sw / sh, space);
        let Some(shown) = self.engine.source() else {
            self.waiting(ui, space);
            return;
        };
        let painter = ui.painter_at(area);
        picture(&painter, shown, place, &corners(place), theme::TINT_ON);
        let k = place.width() / sw;
        let mirror = self.settings.framing.mirror;
        // Camera pixels to screen, and back.
        let to_screen = move |x: f32, y: f32| {
            let x = if mirror { sw - x } else { x };
            place.min + vec2(x, y) * k
        };
        let to_source = move |p: Pos2| {
            let x = (p.x - place.left()) / k;
            [if mirror { sw - x } else { x }, (p.y - place.top()) / k]
        };
        let [x, y, w, h] = self.settings.framing.crop(status_source);
        let crop = Rect::from_two_pos(to_screen(x, y), to_screen(x + w, y + h));

        let id = Id::unique("crop");
        let body = ui.interact(place, id, Sense::click_and_drag());
        theme::named(&body, "Crop: arrows move it");
        self.wheel_zoom(ui, &body);
        if body.dragged() {
            let d = body.drag_delta() / k;
            let flip = if mirror { -1.0 } else { 1.0 };
            self.settings.framing.pan(d.x * flip, d.y, status_source);
        }
        if body.has_focus() {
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
            let (dx, dy) = ui.input(|i| {
                let n = |k| i.num_presses(k) as f32;
                (
                    n(Key::ArrowRight) - n(Key::ArrowLeft),
                    n(Key::ArrowDown) - n(Key::ArrowUp),
                )
            });
            if dx != 0.0 || dy != 0.0 {
                let flip = if mirror { -1.0 } else { 1.0 };
                self.settings
                    .framing
                    .pan(dx * flip * sw / 100.0, dy * sh / 100.0, status_source);
            }
        }

        let dim = theme::SHADE_OUT;
        for r in [
            Rect::from_min_max(place.min, pos2(place.right(), crop.top())),
            Rect::from_min_max(pos2(place.left(), crop.bottom()), place.max),
            Rect::from_min_max(
                pos2(place.left(), crop.top()),
                pos2(crop.left(), crop.bottom()),
            ),
            Rect::from_min_max(
                pos2(crop.right(), crop.top()),
                pos2(place.right(), crop.bottom()),
            ),
        ] {
            painter.rect_filled(r, 0, dim);
        }
        painter.rect_stroke(crop, 0, Stroke::new(2.0, INK), StrokeKind::Inside);

        let mut dragging = body.dragged();
        for (i, at) in corners(crop).into_iter().enumerate() {
            // Screen order to the model's order: top left, top right, bottom left, bottom right.
            let mut corner = [0, 1, 3, 2][i];
            if mirror {
                corner ^= 1;
            }
            let handle = Rect::from_center_size(at, vec2(20.0, 20.0));
            let r = ui.interact(handle.expand(4.0), Id::unique(("handle", i)), Sense::DRAG);
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(if i % 2 == 0 {
                    CursorIcon::ResizeNwSe
                } else {
                    CursorIcon::ResizeNeSw
                });
            }
            if r.dragged()
                && let Some(p) = r.interact_pointer_pos()
            {
                dragging = true;
                self.settings
                    .framing
                    .drag_corner(corner, to_source(p), status_source);
            }
            painter.rect_filled(handle, theme::R_TICK, AMBER);
        }
        if dragging {
            let line = Stroke::new(1.0, theme::THIRDS);
            for t in [1.0 / 3.0, 2.0 / 3.0] {
                let (x, y) = (
                    crop.left() + crop.width() * t,
                    crop.top() + crop.height() * t,
                );
                painter.vline(x, crop.y_range(), line);
                painter.hline(crop.x_range(), y, line);
            }
        }
        theme::focus_ring(&painter, &body, theme::R_BAR);
    }
}
