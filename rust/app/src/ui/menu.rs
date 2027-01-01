//! A small list of actions under a button: the "..." of the top row and the one of a look.

use super::theme::{self, AMBER, INK, LINE, MUTED, NIGHT};
use super::{App, Panel};
use eframe::egui::{self, Align2, Id, Order, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

const ROW: f32 = 40.0;

/// Rows of words, a tick beside those that are switched on. Returns the row chosen, and
/// whether the list should close: a row or a click elsewhere (Escape is the window's).
pub(super) fn list(
    ui: &mut Ui,
    name: &str,
    corner: Pos2,
    pivot: Align2,
    width: f32,
    heading: Option<&str>,
    rows: &[(&str, Option<bool>)],
) -> (Option<usize>, bool) {
    let mut chosen = None;
    let head = if heading.is_some() { 28.0 } else { 0.0 };
    let height = ROW * rows.len() as f32 + head + 12.0;
    let area = egui::Area::new(Id::unique(("menu", name)))
        .order(Order::Foreground)
        .pivot(pivot)
        .fixed_pos(corner)
        .constrain(true)
        .show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::CLICK);
            theme::fill(ui.painter(), rect, theme::R_CARD, NIGHT);
            theme::outline(ui.painter(), rect, theme::R_CARD, 1.0, LINE);
            if let Some(words) = heading {
                let line =
                    Rect::from_min_size(rect.min + vec2(20.0, 6.0), vec2(width - 40.0, head));
                theme::says(ui, line, Id::unique(("menu-head", name)), words);
                theme::text(
                    &ui.painter_at(line),
                    line.left_center(),
                    Align2::LEFT_CENTER,
                    words,
                    theme::sans(theme::NOTE),
                    MUTED,
                );
            }
            for (i, (words, on)) in rows.iter().enumerate() {
                let row = Rect::from_min_size(
                    pos2(rect.left() + 6.0, rect.top() + 6.0 + head + ROW * i as f32),
                    vec2(width - 12.0, ROW),
                );
                let r = ui.interact(row, Id::unique(("item", *words)), Sense::click());
                r.widget_info(|| match on {
                    Some(on) => WidgetInfo::selected(Role::CheckBox, true, *on, *words),
                    None => WidgetInfo::labeled(Role::Button, true, *words),
                });
                let mut state = theme::state(&r);
                if r.has_focus() && state == theme::State::Rest {
                    state = theme::State::Hover;
                }
                if state != theme::State::Rest {
                    let face = theme::face(state, false, NIGHT);
                    theme::fill(ui.painter(), row, theme::R, face.fill);
                }
                theme::text(
                    ui.painter(),
                    row.left_center() + vec2(14.0, 0.0),
                    Align2::LEFT_CENTER,
                    words,
                    theme::sans(theme::BODY),
                    INK,
                );
                if let Some(on) = on {
                    let tick = Rect::from_center_size(
                        row.right_center() - vec2(18.0, 0.0),
                        vec2(14.0, 14.0),
                    );
                    if *on {
                        theme::fill(ui.painter(), tick, theme::R_TICK, AMBER);
                    } else {
                        theme::outline(ui.painter(), tick, theme::R_TICK, 1.5, MUTED);
                    }
                }
                theme::focus_ring(ui.painter(), &r, theme::R);
                if r.clicked() {
                    chosen = Some(i);
                }
            }
        });
    let outside = area.response.clicked_elsewhere();
    (chosen, chosen.is_some() || outside)
}

impl App {
    /// The list under "...", its right edge under the button.
    pub(super) fn top_menu(&mut self, ui: &mut Ui, button: &egui::Response) {
        if button.clicked() {
            self.menu = !self.menu;
            return;
        }
        if !self.menu {
            return;
        }
        let rows = [
            ("Use in other apps", None),
            ("Not working?", None),
            ("Shortcuts", None),
            ("Status", None),
            ("Mini window", None),
            (
                "Start camera when NJ-Camera opens",
                Some(self.settings.start_on_launch),
            ),
            ("Setup question", None),
            ("Check for updates", None),
            ("About NJ-Camera", None),
        ];
        let corner = button.rect.right_bottom() + vec2(0.0, 6.0);
        let (chosen, close) = list(ui, "top", corner, Align2::RIGHT_TOP, 320.0, None, &rows);
        if close {
            self.menu = false;
        }
        match chosen {
            Some(0) => (self.help, self.trouble) = (true, false),
            Some(1) => (self.help, self.trouble) = (true, true),
            Some(2) => {
                if self.panel != Some(Panel::Keys) {
                    self.open(Some(Panel::Keys));
                }
            }
            Some(3) => (self.status_open, self.status_copied) = (true, false),
            Some(4) => self.set_small(ui.ctx(), true),
            Some(5) => self.settings.start_on_launch ^= true,
            Some(6) => {
                self.picked = [false; 4];
                self.ask = true;
            }
            Some(7) => {
                self.about = Some(ui.input(|i| i.time));
                self.updater.check(ui.ctx());
            }
            Some(8) => self.about = Some(ui.input(|i| i.time)),
            _ => {}
        }
    }
}
