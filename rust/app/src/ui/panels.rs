//! The Frame, Picture and effect panels.

use super::theme::{self, INK, LINE, MUTED};
use super::{App, Panel, Undo, layout};
use crate::engine::{Command, DeviceControl, Status, controls};
use crate::model::{Control, PRESETS, Piece, SHAPES, Words};
use crate::output::{Fit, Format};
use crate::settings::Settings;
use eframe::egui::{self, Align2, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use open_camera_effect_core::pack2::clean_text;

const ROW: f32 = 36.0;

/// Width and height behind the three usual qualities.
const QUALITY: [(&str, [u32; 2]); 3] = [
    ("720p", [1280, 720]),
    ("1080p", [1920, 1080]),
    ("4K", [3840, 2160]),
];

pub(super) fn title(ui: &mut Ui, s: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    // Only as wide as the words: "Reset all to Auto" sits at the other end.
    let words = rect.with_max_x(rect.left() + 150.0);
    theme::says(ui, words, Id::unique("panel-title"), s);
    theme::text(
        ui.painter(),
        rect.left_center(),
        Align2::LEFT_CENTER,
        s,
        theme::display(theme::TITLE),
        INK,
    );
    rect
}

pub(super) fn heading(ui: &mut Ui, s: &str) {
    ui.add_space(theme::GAP_XS);
    ui.label(
        egui::RichText::new(s)
            .font(theme::sans(theme::NOTE))
            .color(MUTED),
    );
}

/// A name, a slider, its value and (when the control can do it) Auto.
struct Row<'a> {
    name: &'a str,
    value: f32,
    range: (f32, f32),
    step: f32,
    shown: String,
    auto: Option<bool>,
    /// A double click on the name sets it back.
    resets: bool,
}

#[derive(Default)]
struct Touched {
    value: Option<f32>,
    auto: bool,
    reset: bool,
}

impl Row<'_> {
    fn show(self, ui: &mut Ui, key: impl std::hash::Hash + Copy + std::fmt::Debug) -> Touched {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let mut touched = Touched::default();
        let name = Rect::from_min_size(rect.min, vec2(100.0, ROW));
        let sense = if self.resets {
            Sense::CLICK
        } else {
            Sense::hover()
        };
        let response = ui.interact(name, Id::unique(("name", key)), sense);
        touched.reset = response.double_clicked();
        theme::text(
            ui.painter(),
            name.left_center(),
            Align2::LEFT_CENTER,
            self.name,
            theme::sans(theme::BODY),
            INK,
        );
        let auto_width = if self.auto.is_some() { 56.0 } else { 0.0 };
        let number = rect.right() - auto_width;
        let track = Rect::from_min_max(
            pos2(name.right(), rect.top() + 4.0),
            pos2(number - 46.0, rect.bottom() - 4.0),
        );
        let mut value = self.value;
        if theme::slider(
            ui,
            track,
            Id::unique(("slider", key)),
            self.name,
            &mut value,
            self.range,
            self.step,
        ) {
            touched.value = Some(value);
        }
        // A screen reader hears the value as it is shown, "6400 K".
        theme::detail(ui, Id::unique(("slider", key)), &self.shown);
        theme::text(
            ui.painter(),
            pos2(number, rect.center().y),
            Align2::RIGHT_CENTER,
            self.shown,
            theme::sans(theme::BODY),
            MUTED,
        );
        if let Some(on) = self.auto {
            let button = Rect::from_min_size(
                pos2(rect.right() - 50.0, rect.center().y - 18.0),
                vec2(50.0, 36.0),
            );
            let look = if on {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            };
            let r = theme::button_at(
                ui,
                button,
                Id::unique(("auto", key)),
                "Auto",
                theme::bold(theme::NOTE),
                look,
            );
            r.widget_info(|| {
                WidgetInfo::selected(Role::CheckBox, true, on, format!("Auto {}", self.name))
            });
            touched.auto = r.clicked();
        }
        touched
    }
}

/// The colours a keying program is usually asked for. Green is what an untouched piece has.
const COLOURS: [(&str, [u8; 3]); 6] = [
    ("Green", [0, 177, 64]),
    ("Blue", [0, 71, 187]),
    ("Magenta", [255, 0, 255]),
    ("Grey", [128, 128, 128]),
    ("Black", [0, 0, 0]),
    ("White", [255, 255, 255]),
];

/// A word in a row of buttons, level with them.
pub(super) fn beside(ui: &mut Ui, words: &str) {
    let width = theme::text_width(ui, words, theme::sans(theme::NOTE));
    let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    theme::text(
        ui.painter(),
        rect.left_center(),
        Align2::LEFT_CENTER,
        words,
        theme::sans(theme::NOTE),
        MUTED,
    );
}

fn quality_chip(ui: &mut Ui, name: &str, on: bool) -> bool {
    let font = if on {
        theme::bold(theme::BODY)
    } else {
        theme::sans(theme::BODY)
    };
    let width = theme::text_width(ui, name, font.clone()) + 27.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    let look = if on {
        theme::Look::Chosen
    } else {
        theme::Look::Plain
    };
    let r = theme::button_at(ui, rect, Id::unique(("quality", name)), name, font, look);
    theme::switched(&r, on, name);
    r.clicked()
}

fn swatches(ui: &mut Ui, piece: &mut Piece) {
    let keys = ["red", "green", "blue"];
    let now: [u8; 3] =
        std::array::from_fn(|i| piece.param(keys[i], f32::from(COLOURS[0].1[i])).round() as u8);
    ui.horizontal_wrapped(|ui| {
        for (name, colour) in COLOURS {
            if theme::toggle(ui, name, now == colour).clicked() {
                for (key, v) in keys.iter().zip(colour) {
                    piece.params.insert((*key).into(), f32::from(v));
                }
            }
        }
    });
}

/// The two lines of a name tag, the effect's own until they are typed over.
fn name_tag(ui: &mut Ui, piece: &mut Piece, own: &str) {
    heading(ui, "Words on the picture");
    let now = piece.text.as_ref().map_or(own, |w| w.0.as_str());
    let (first, second) = now.split_once('\n').unwrap_or((now, ""));
    let mut lines = [first.to_owned(), second.to_owned()];
    let mut changed = false;
    for (line, name) in lines.iter_mut().zip(["First line", "Second line"]) {
        let size = vec2(ui.available_width(), theme::HIT);
        let id = Id::unique(("words", &piece.effect, name));
        changed |= theme::text_box(ui, size, id, name, line, name).changed();
    }
    if changed {
        let [first, second] = &lines;
        let typed = clean_text(&format!("{first}\n{second}"));
        piece.text = Some(Words(typed.trim_end_matches('\n').into()));
    }
}

impl App {
    pub(super) fn panels(&mut self, ui: &mut Ui, area: Rect) {
        let Some(panel) = self.panel.clone() else {
            return;
        };
        let mut rect = match panel {
            Panel::Picture => layout::right_panel(area),
            _ => layout::left_panel(area),
        };
        if matches!(panel, Panel::Effect(_)) {
            rect.set_height(rect.height().min(self.effect_height + 36.0));
        }
        // Clicks between the controls stay here.
        ui.interact(rect, Id::unique("panel"), Sense::CLICK | Sense::DRAG);
        theme::fill(ui.painter(), rect, theme::R_PANEL, theme::panel_fill());
        theme::outline(ui.painter(), rect, theme::R_PANEL, 1.0, LINE);
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(20.0, 16.0))));
        let effect = matches!(panel, Panel::Effect(_));
        let out = egui::ScrollArea::vertical()
            .id_salt(match &panel {
                Panel::Frame => "frame",
                Panel::Picture => "picture-panel",
                Panel::Effect(_) => "effect",
                Panel::Keys => "keys",
                Panel::Sources => "sources",
            })
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                // Room for focus rings at the edges.
                egui::Frame::NONE
                    .inner_margin(theme::scroll_margin())
                    .show(ui, |ui| match panel {
                        Panel::Frame => self.frame_panel(ui),
                        Panel::Picture => self.picture_panel(ui),
                        Panel::Effect(id) => self.effect_panel(ui, &id),
                        Panel::Keys => self.keys_panel(ui),
                        Panel::Sources => self.sources_panel(ui),
                    });
                ui.min_rect().bottom()
            });
        theme::more_below(ui.painter(), out.inner_rect, out.inner);
        if effect && (out.content_size.y - self.effect_height).abs() > 0.5 {
            self.effect_height = out.content_size.y;
            ui.ctx().request_repaint();
        }
    }

    fn frame_panel(&mut self, ui: &mut Ui) {
        let status = self.engine.status().clone();
        // Close rows: Quality stays in sight in the smallest window.
        ui.spacing_mut().item_spacing.y = theme::GAP_XS;
        let head = title(ui, "Video");
        let back = Rect::from_min_size(pos2(head.right() - 72.0, head.top()), vec2(72.0, ROW));
        let font = theme::sans(theme::BODY);
        let key = Id::unique("video-reset");
        if theme::button_at(ui, back, key, "Reset", font, theme::Look::Plain).clicked() {
            let before = self.settings.framing;
            self.settings.framing.reset();
            self.offer_undo("Video was reset.", Undo::Framing(before));
        }
        heading(ui, "Webcam");
        ui.horizontal(|ui| {
            let none = if self.settings.other_input.is_some() {
                "Not in use"
            } else {
                "No webcam"
            };
            let name = status.camera.clone().unwrap_or_else(|| none.into());
            let width = ui.available_width() - 90.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
            let r = theme::button_at(
                ui,
                rect,
                Id::unique("camera"),
                "",
                theme::sans(theme::BODY),
                theme::Look::Plain,
            );
            r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
            theme::text(
                &ui.painter_at(rect.shrink2(vec2(12.0, 0.0))),
                rect.left_center() + vec2(14.0, 0.0),
                Align2::LEFT_CENTER,
                &name,
                theme::sans(theme::BODY),
                INK,
            );
            if r.clicked() {
                self.camera_list = !self.camera_list;
            }
            if theme::chip(ui, "Refresh").clicked() {
                self.engine.send(Command::Refresh);
            }
        });
        if self.camera_list {
            ui.horizontal_wrapped(|ui| {
                for camera in &status.cameras {
                    if theme::toggle(ui, camera, status.camera.as_ref() == Some(camera)).clicked() {
                        self.settings.selected_camera = Some(camera.clone());
                        self.settings.other_input = None;
                        self.engine.send(Command::Camera(camera.clone()));
                        self.camera_list = false;
                    }
                }
            });
        }
        // Problems with the graphics card are worth a line; its name is under Advanced.
        self.slow_lines(ui, &status);

        heading(ui, "Shape");
        let source = status.source;
        ui.horizontal_wrapped(|ui| {
            for (name, shape) in SHAPES {
                if theme::toggle(ui, name, self.settings.framing.shape == shape).clicked() {
                    self.settings.framing.set_shape(shape, source);
                }
            }
            let [a, b] = self.custom_shape;
            let id = Id::unique("shape-w");
            if let Some(v) = theme::number_field(ui, id, "Custom shape, width", a, 44.0) {
                self.custom_shape[0] = v;
            }
            ui.label(egui::RichText::new(":").color(MUTED));
            let id = Id::unique("shape-h");
            if let Some(v) = theme::number_field(ui, id, "Custom shape, height", b, 44.0) {
                self.custom_shape[1] = v;
            }
            if theme::chip(ui, "Use").clicked() {
                let [a, b] = self.custom_shape;
                self.settings.framing.set_shape(Some((a, b)), source);
            }
        });

        let zoom = Row {
            name: "Zoom",
            value: self.settings.framing.zoom,
            range: (1.0, crate::model::MAX_ZOOM),
            step: 0.1,
            shown: format!("{:.1}", self.settings.framing.zoom),
            auto: None,
            resets: true,
        }
        .show(ui, "zoom");
        if let Some(z) = zoom.value {
            self.settings.framing.set_zoom(z, source);
        }
        if zoom.reset {
            let before = self.settings.framing;
            self.settings.framing.set_zoom(1.0, source);
            if self.settings.framing != before {
                self.offer_undo("Zoom was set back.", Undo::Framing(before));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if theme::toggle(ui, "Rotate", self.settings.framing.turn != 0).clicked() {
                self.settings.framing.turn = (self.settings.framing.turn + 1) % 4;
            }
            if theme::toggle(ui, "Mirror", self.settings.framing.mirror).clicked() {
                self.settings.framing.mirror ^= true;
            }
            if self.settings.framing.mirror {
                let both = self.settings.framing.mirror_output;
                if theme::toggle(ui, "Mirror for others", both).clicked() {
                    self.settings.framing.mirror_output = !both;
                }
            }
        });

        self.quality(ui);

        ui.add_space(theme::GAP_S);
        if theme::toggle(ui, "Advanced", self.advanced).clicked() {
            self.advanced = !self.advanced;
            self.to_fields = self.advanced;
        }
        if self.advanced {
            self.advanced_rows(ui, &status);
        }
    }

    /// One row for the size others get; any other size and speed under "Custom".
    fn quality(&mut self, ui: &mut Ui) {
        let size = self.settings.framing.size;
        let known = QUALITY.iter().any(|q| q.1 == size);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::GAP_S;
            beside(ui, "Quality");
            for (name, [w, h]) in QUALITY {
                if quality_chip(ui, name, !self.presets && size == [w, h]) {
                    self.settings.framing.set_size(w, h);
                    self.presets = false;
                }
            }
            if quality_chip(ui, "Custom", self.presets || !known) {
                self.presets = !self.presets;
                self.to_fields = self.presets;
            }
        });
        if !self.presets {
            return;
        }
        let [w, h] = self.settings.framing.size;
        let fields = ui.horizontal(|ui| {
            if let Some(v) = theme::number_field(ui, Id::unique("out-w"), "Output width", w, 70.0) {
                self.settings.framing.set_size(v, h);
            }
            ui.label(egui::RichText::new("×").color(MUTED));
            if let Some(v) = theme::number_field(ui, Id::unique("out-h"), "Output height", h, 70.0)
            {
                self.settings.framing.set_size(w, v);
            }
            let fps = self.settings.framing.fps;
            let id = Id::unique("out-fps");
            if let Some(v) = theme::number_field(ui, id, "Output frames a second", fps, 46.0) {
                self.settings.framing.fps = v.clamp(1, 240);
            }
            ui.label(egui::RichText::new("fps").color(MUTED));
        });
        // Opened low in a short panel: brought into sight.
        if std::mem::take(&mut self.to_fields) {
            fields.response.scroll_to_me(None);
        }
        ui.horizontal_wrapped(|ui| {
            for (name, w, h) in PRESETS {
                if theme::toggle(ui, name, self.settings.framing.size == [w, h]).clicked() {
                    self.settings.framing.set_size(w, h);
                }
            }
        });
    }

    fn advanced_rows(&mut self, ui: &mut Ui, status: &Status) {
        // They open below the foot of a short panel.
        if std::mem::take(&mut self.to_fields) {
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
        heading(ui, "From your webcam");
        let mut sizes: Vec<(u32, u32)> = status.modes.iter().map(|m| (m.width, m.height)).collect();
        sizes.sort_by_key(|s| std::cmp::Reverse(u64::from(s.0) * u64::from(s.1)));
        sizes.dedup();
        let current = status.mode;
        let mut wanted = None;
        ui.horizontal_wrapped(|ui| {
            for (width, height) in sizes {
                let on = current.is_some_and(|m| (m.width, m.height) == (width, height));
                if theme::toggle(ui, &format!("{width} × {height}"), on).clicked() {
                    // Keep the speed if this size has it, else take its fastest.
                    wanted = status
                        .modes
                        .iter()
                        .filter(|m| (m.width, m.height) == (width, height))
                        .max_by_key(|m| (current.is_some_and(|c| c.fps == m.fps), m.fps))
                        .copied();
                }
            }
        });
        let mut speeds: Vec<u32> = status
            .modes
            .iter()
            .filter(|m| current.is_some_and(|c| (c.width, c.height) == (m.width, m.height)))
            .map(|m| m.fps)
            .collect();
        speeds.sort_unstable();
        speeds.dedup();
        ui.horizontal_wrapped(|ui| {
            let last = speeds.last().copied();
            for fps in speeds {
                let words = if Some(fps) == last {
                    format!("{fps} fps")
                } else {
                    fps.to_string()
                };
                let on = current.is_some_and(|c| c.fps == fps);
                if theme::toggle(ui, &words, on).clicked() {
                    wanted = current.map(|c| crate::engine::Mode { fps, ..c });
                }
            }
        });
        if let Some(mode) = wanted {
            self.settings.camera_mode = Some([mode.width, mode.height, mode.fps]);
            self.engine.send(Command::Mode(mode));
        }
        if status.modes.is_empty() {
            ui.label(egui::RichText::new("The webcam has not listed its sizes yet.").color(MUTED));
        }

        let [w, h] = self.settings.framing.size;
        let sent = Format::fitted(w, h, self.settings.framing.fps);
        heading(
            ui,
            &format!(
                "Sent to apps: {} × {}, {} fps",
                sent.width, sent.height, sent.fps
            ),
        );

        heading(ui, "Where a program's shape differs from the picture");
        ui.horizontal_wrapped(|ui| {
            for (fit, words) in [
                (Fit::Fill, "Fill it"),
                (Fit::Letterbox, "Show all, with bars"),
            ] {
                if theme::toggle(ui, words, self.settings.fit == fit).clicked() {
                    self.settings.fit = fit;
                }
            }
        });
        if !self.runs_on.0.is_empty() {
            heading(ui, &format!("Runs on: {}", self.runs_on.0));
        }
    }

    /// A plain word when the processor had to do a graphics card's work, or the webcam is
    /// slower than what was asked for. Never invented.
    fn slow_lines(&self, ui: &mut Ui, status: &Status) {
        let warn = |ui: &mut Ui, words: &str| {
            ui.label(
                egui::RichText::new(words)
                    .font(theme::sans(theme::NOTE))
                    .color(theme::AMBER),
            );
        };
        if self.runs_on.1 {
            warn(
                ui,
                "No graphics card is drawing: the processor is, and it is slow.",
            );
        }
        if let Some((encoder, false)) = &status.encoder {
            warn(
                ui,
                &format!("Video is encoded on the processor ({encoder})."),
            );
        }
        let Some(mode) = status.mode else { return };
        let here = status
            .modes
            .iter()
            .filter(|m| (m.width, m.height) == (mode.width, mode.height))
            .map(|m| m.fps)
            .max()
            .unwrap_or(mode.fps);
        let fastest = status.modes.iter().max_by_key(|m| (m.fps, m.width));
        if self.settings.framing.fps > here
            && let Some(f) = fastest
        {
            warn(
                ui,
                &format!(
                    "Your webcam gives {here} at this size. Its fastest: {} × {} at {}.",
                    f.width, f.height, f.fps
                ),
            );
        }
    }

    fn picture_panel(&mut self, ui: &mut Ui) {
        let status = self.engine.status().clone();
        let head = title(ui, "Adjust");
        let all = Rect::from_min_size(pos2(head.right() - 150.0, head.top()), vec2(150.0, 36.0));
        if theme::button_at(
            ui,
            all,
            Id::unique("all-auto"),
            "Reset all to Auto",
            theme::sans(theme::BODY),
            theme::Look::Plain,
        )
        .clicked()
        {
            self.reset_adjust();
        }
        ui.spacing_mut().item_spacing.y = theme::GAP_S;
        ui.add_space(theme::GAP_XS);
        ui.horizontal(|ui| {
            let on = self.settings.enhance;
            if theme::toggle(ui, "Enhance", on).clicked() {
                self.toggle_enhance();
            }
        });
        if self.settings.enhance {
            let strength = Row {
                name: "Strength",
                value: self.settings.enhance_strength,
                range: (0.0, 1.0),
                step: 0.05,
                shown: format!("{}", (self.settings.enhance_strength * 100.0).round()),
                auto: None,
                resets: true,
            }
            .show(ui, "enhance");
            if let Some(v) = strength.value {
                self.settings.enhance_strength = v;
            }
            let usual = Settings::default().enhance_strength;
            if strength.reset && self.settings.enhance_strength != usual {
                let before = self.settings.enhance_strength;
                self.settings.enhance_strength = usual;
                self.offer_undo("Strength was set back.", Undo::Enhance(before));
            }
        }
        for c in Control::ALL {
            let setting = self.settings.picture.get(c);
            let value = self.settings.picture.value(c, &status.auto);
            let (lo, hi, _) = c.range();
            let touched = Row {
                name: c.name(),
                value,
                range: (lo, hi),
                step: (hi - lo) / 100.0,
                shown: c.format(value),
                auto: Some(setting.auto),
                resets: true,
            }
            .show(ui, c as usize);
            if let Some(v) = touched.value {
                self.settings.picture.set_manual(c, v);
            }
            if touched.auto {
                self.settings
                    .picture
                    .toggle_auto(c, status.auto[c as usize]);
            }
            if touched.reset {
                let s = &self.settings;
                let (picture, before) = (s.picture, s.before_enhance);
                let back = Undo::Picture(picture, s.enhance, before);
                self.settings.picture.reset(c);
                if self.settings.picture != picture {
                    self.offer_undo(format!("{} was set back.", c.name()), back);
                }
            }
        }
        ui.add_space(theme::GAP_S);
        heading(ui, "In the webcam itself");
        if status.controls.is_empty() {
            ui.label(
                egui::RichText::new("This webcam offers no settings of its own.").color(MUTED),
            );
        }
        for c in &status.controls {
            self.device_row(ui, c);
        }
    }

    fn device_row(&mut self, ui: &mut Ui, c: &DeviceControl) {
        let touched = Row {
            name: c.name,
            value: c.value as f32,
            range: (c.min as f32, c.max as f32),
            step: c.step as f32,
            shown: controls::format(c),
            auto: c.can_auto.then_some(c.auto),
            resets: c.default.is_some(),
        }
        .show(ui, ("device", c.id));
        let snap = |v: f32| c.min + ((v - c.min as f32) / c.step as f32).round() as i32 * c.step;
        if let Some(v) = touched.value
            && (snap(v) != c.value || c.auto)
        {
            let (id, value) = (c.id, snap(v).clamp(c.min, c.max));
            self.engine.send(Command::Control {
                id,
                value,
                auto: false,
            });
        }
        if touched.reset
            && let Some(usual) = c.default
            && (usual != c.value || c.auto)
        {
            self.engine.send(Command::Control {
                id: c.id,
                value: usual,
                auto: false,
            });
            let back = Undo::Device {
                id: c.id,
                value: c.value,
                auto: c.auto,
            };
            self.offer_undo(format!("{} was set back.", c.name), back);
        }
        if touched.auto {
            self.engine.send(Command::Control {
                id: c.id,
                value: c.value,
                auto: !c.auto,
            });
        }
    }

    fn effect_panel(&mut self, ui: &mut Ui, id: &str) {
        let Some(at) = self.settings.stack.position(id) else {
            self.panel = None;
            return;
        };
        let info = self.engine.info(id).cloned();
        let head = title(ui, info.as_ref().map_or("Effect not found", |e| &e.name));
        let mut piece = self.settings.stack.0[at].clone();
        let mut set_back = None;
        let switch = Rect::from_min_size(pos2(head.right() - 56.0, head.top()), vec2(56.0, ROW));
        let (words, look) = if piece.on {
            ("On", theme::Look::Chosen)
        } else {
            ("Off", theme::Look::Plain)
        };
        let key = Id::unique("effect-on");
        let r = theme::button_at(ui, switch, key, words, theme::bold(theme::BODY), look);
        theme::switched(&r, piece.on, words);
        if r.clicked() {
            piece.on ^= true;
        }
        ui.add_space(theme::GAP_XS);
        let strength = Row {
            name: "Strength",
            value: piece.strength,
            range: (0.0, 1.0),
            step: 0.05,
            shown: format!("{}", (piece.strength * 100.0).round()),
            auto: None,
            resets: true,
        }
        .show(ui, "strength");
        if let Some(v) = strength.value {
            piece.strength = v;
        }
        if strength.reset && piece.strength != 1.0 {
            piece.strength = 1.0;
            set_back = Some("Strength");
        }
        if info.iter().any(|e| e.params.iter().any(|p| p.key == "red")) {
            swatches(ui, &mut piece);
        }
        for spec in info.iter().flat_map(|e| &e.params) {
            let value = piece.param(&spec.key, spec.default);
            let range = (spec.min, spec.max);
            let shown = if spec.max - spec.min > 5.0 {
                format!("{value:.0}")
            } else {
                format!("{value:.2}")
            };
            let t = Row {
                name: &spec.label,
                value,
                range,
                step: (spec.max - spec.min) / 40.0,
                shown,
                auto: None,
                resets: true,
            }
            .show(ui, spec.key.as_str());
            if let Some(v) = t.value {
                piece.params.insert(spec.key.clone(), v);
            }
            if t.reset && piece.params.remove(&spec.key).is_some() {
                set_back = Some(spec.label.as_str());
            }
        }
        if let Some(own) = self.engine.default_text(id) {
            name_tag(ui, &mut piece, &own);
        }
        if let Some(hint) = info.as_ref().and_then(|e| e.hint) {
            heading(ui, &format!("To set it off, {hint}."));
        }
        ui.add_space(theme::GAP_L);
        let (mut remove, mut reset) = (false, false);
        ui.horizontal_wrapped(|ui| {
            remove = theme::chip(ui, "Remove").clicked();
            reset = theme::chip(ui, "Reset").clicked();
        });
        if reset {
            let before = self.settings.stack.clone();
            piece = Piece::new(&piece.effect);
            self.offer_undo("The effect was reset.", Undo::Stack(before));
        }
        if let Some(what) = set_back {
            let before = self.settings.stack.clone();
            self.offer_undo(format!("{what} was set back."), Undo::Stack(before));
        }
        self.settings.stack.0[at] = piece;
        if remove {
            self.remove_effect(at);
        }
    }
}
