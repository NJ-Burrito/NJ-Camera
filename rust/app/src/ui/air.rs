//! "Am I seen?": the one main control, the install sheet, the camera-off strip and the lost
//! webcam.

use super::theme::{self, AMBER, INK, LINE, MUTED, NIGHT};
use super::{App, Panel, record, start};
use crate::corner::{Badge, Mark};
use crate::engine::{Command, Lost, Status};
use eframe::egui::{self, Align2, Id, Rect, Sense, Ui, pos2, vec2};

/// What the control says: its words, the line under them, and whether it is on.
pub fn seen(s: &Status) -> (&'static str, String, bool) {
    // OBS stands in only where no "Open Camera" is installed, and only when chosen. An earlier
    // Open Camera waiting for its update is not OBS.
    let words = if s.obs {
        "Camera on, through OBS"
    } else {
        "Camera on"
    };
    match (s.on_air, s.lost) {
        (true, Some(_)) => ("Webcam stopped", "Others see a paused card".into(), true),
        (true, None) if s.hidden => (words, "Hidden from everyone".into(), true),
        (true, None) if !s.readers.is_empty() => {
            let line = match s.readers.len() {
                1 | 2 => s.readers.join(", "),
                n => format!("{} and {} more", s.readers[0], n - 1),
            };
            (words, format!("Seen by {line}"), true)
        }
        // OBS cannot tell who reads it.
        (true, None) if s.obs => (words, "Pick OBS Virtual Camera".into(), true),
        (true, None) => (words, "No app is watching yet".into(), true),
        (false, Some(_)) => ("Start camera", "Webcam stopped".into(), false),
        (false, None) => ("Start camera", "Camera off".into(), false),
    }
}

/// The state in few words, for the mini window and the icon beside the clock.
pub fn state(s: &Status) -> String {
    let mut words = match (s.on_air, s.lost) {
        (true, Some(_)) => "Webcam stopped",
        (true, None) if s.hidden => "Hidden",
        (true, None) => "Camera on",
        (false, _) => "Camera off",
    }
    .to_owned();
    if let Some((take, paused)) = &s.take {
        let doing = if *paused {
            "recording paused"
        } else {
            "recording"
        };
        words += &format!(", {doing} {}", record::clock(take.recorded));
    }
    words
}

/// What the icon beside the clock shows: a take first, then whether others see the person.
pub fn mark(s: &Status) -> Mark {
    let badge = match (s.take.is_some(), s.on_air) {
        (true, _) => Badge::Recording,
        (false, true) if s.hidden || s.lost.is_some() => Badge::Still,
        (false, true) => Badge::On,
        (false, false) => Badge::None,
    };
    Mark {
        on_air: s.on_air,
        hidden: s.hidden,
        badge,
        tip: format!("Open Camera: {}", state(s)),
    }
}

impl App {
    /// The control, its right edge at `right`.
    pub(super) fn air_control(&mut self, ui: &mut Ui, right: f32, top: f32) -> Rect {
        let status = self.engine.status();
        let lost = status.lost.is_some();
        let (words, line, on) = seen(status);
        let width = theme::text_width(ui, words, theme::bold(theme::BODY)).max(theme::text_width(
            ui,
            &line,
            theme::sans(theme::SMALL),
        )) + 46.0;
        let pill = Rect::from_min_size(pos2(right - width, top), vec2(width, 44.0));
        let r = ui.interact(pill, Id::unique("air"), Sense::click());
        let label = format!("{words}. {line}");
        theme::switched(&r, on, &label);
        let watched = line.starts_with("Seen by");
        let p = ui.painter();
        let ink = theme::surface(p, pill, theme::R, theme::face(theme::state(&r), !on, NIGHT));
        let soft = if on { MUTED } else { NIGHT };
        let dot = pill.left_center() + vec2(18.0, 0.0);
        if on && !lost {
            p.circle_filled(dot, 5.0, AMBER);
        } else {
            let color = if on { AMBER } else { NIGHT };
            p.circle_stroke(dot, 4.5, egui::Stroke::new(1.6, color));
        }
        let at = |y: f32| pos2(pill.left() + 32.0, pill.top() + y);
        theme::text(
            p,
            at(14.0),
            Align2::LEFT_CENTER,
            words,
            theme::bold(theme::BODY),
            ink,
        );
        theme::text(
            p,
            at(31.0),
            Align2::LEFT_CENTER,
            line,
            theme::sans(theme::SMALL),
            soft,
        );
        theme::focus_ring(p, &r, theme::R);
        // "Seen by ..." has its own place on the button: it opens the list of who.
        let seen_by = watched.then(|| {
            let area = Rect::from_min_max(at(23.0) - vec2(4.0, 0.0), pill.max);
            let r = ui.interact(area, Id::unique("seen-by"), Sense::click());
            theme::named(&r, "Show who is using your camera");
            theme::focus_ring(ui.painter(), &r, theme::R);
            r
        });
        if seen_by.is_some_and(|r| r.clicked()) {
            if self.panel != Some(Panel::Sources) {
                self.open(Some(Panel::Sources));
            }
            self.to_users = true;
        } else if r.clicked() {
            self.toggle_air();
        }
        pill
    }

    /// Start, or stop. Without a camera that programs can find, it asks first.
    pub(super) fn toggle_air(&mut self) {
        let status = self.engine.status();
        let (on, needs) = (status.on_air, status.needs_filter);
        // The person has had their say: nothing starts later by itself.
        self.launch = false;
        self.strip = false;
        if on {
            self.settings.was_on = false;
            self.engine.send(Command::OnAir(false));
        } else if needs {
            self.menu = false;
            self.install_sheet = true;
        } else {
            self.engine.send(Command::OnAir(true));
        }
    }

    /// After a start of the program: the camera opens by itself only when that was chosen,
    /// and once it is known that programs can find it.
    pub(super) fn after_launch(&mut self) {
        let status = self.engine.status();
        let (arrived, needs, on) = (status.frame > 0, status.needs_filter, status.on_air);
        if self.launch && arrived {
            self.launch = false;
            if !needs && !on {
                self.engine.send(Command::OnAir(true));
            }
        }
        if on {
            self.settings.was_on = true;
            self.strip = false;
        }
    }

    /// "Camera off. Nobody sees you.", over the picture. Returns its foot.
    pub(super) fn off_strip(&mut self, ui: &mut Ui, area: Rect, top: f32) -> f32 {
        if !self.strip || self.launch {
            return top;
        }
        let words = "Camera off. Nobody sees you.";
        let text = theme::text_width(ui, words, theme::bold(theme::LEAD));
        let rect = Rect::from_min_size(
            pos2(area.center().x - (text + 182.0) / 2.0, top),
            vec2(text + 182.0, 56.0),
        );
        ui.interact(rect, Id::unique("strip"), Sense::CLICK | Sense::DRAG);
        theme::says(ui, rect, Id::unique("strip-words"), words);
        theme::fill(ui.painter(), rect, theme::R_CARD, theme::panel_fill());
        theme::outline(ui.painter(), rect, theme::R_CARD, 1.0, LINE);
        theme::text(
            ui.painter(),
            rect.left_center() + vec2(18.0, 0.0),
            Align2::LEFT_CENTER,
            words,
            theme::bold(theme::LEAD),
            INK,
        );
        let button = Rect::from_min_size(rect.right_top() + vec2(-148.0, 6.0), vec2(142.0, 44.0));
        let id = Id::unique("strip-start");
        let font = theme::bold(theme::BODY);
        if theme::button_at(ui, button, id, "Start camera", font, theme::Look::Amber).clicked() {
            self.toggle_air();
        }
        rect.bottom() + 8.0
    }

    /// In place of the picture: the webcam that was running is gone.
    pub(super) fn lost_webcam(&mut self, ui: &mut Ui, area: Rect, why: Lost) {
        let line = match why {
            Lost::Unplugged => "It was unplugged. Plug it in again.",
            Lost::Busy => "Another app is using it. Close that app.",
            Lost::Gone => "It is no longer there. Pick another in Sources.",
        };
        let centre = area.center();
        let heading = Rect::from_center_size(centre - vec2(0.0, 38.0), vec2(420.0, 64.0));
        let title = if why == Lost::Gone {
            "Your input stopped"
        } else {
            "Your webcam stopped"
        };
        let words = format!("{title}. {line}");
        theme::says(ui, heading, Id::unique("lost-words"), &words);
        let p = ui.painter();
        theme::text(
            p,
            centre - vec2(0.0, 56.0),
            Align2::CENTER_CENTER,
            title,
            theme::display(theme::SHEET),
            INK,
        );
        theme::text(
            p,
            centre - vec2(0.0, 20.0),
            Align2::CENTER_CENTER,
            line,
            theme::sans(theme::LEAD),
            MUTED,
        );
        let at = |dx: f32| Rect::from_min_size(centre + vec2(dx, 8.0), vec2(170.0, 44.0));
        let font = theme::bold(theme::LEAD);
        let id = Id::unique("try-again");
        if theme::button_at(
            ui,
            at(-176.0),
            id,
            "Try again",
            font.clone(),
            theme::Look::Amber,
        )
        .clicked()
        {
            self.engine.send(Command::Retry);
        }
        let id = Id::unique("choose-webcam");
        let choose = if why == Lost::Gone {
            "Sources"
        } else {
            "Choose webcam"
        };
        if theme::button_at(ui, at(6.0), id, choose, font, theme::Look::Plain).clicked() {
            if self.small {
                self.set_small(ui.ctx(), false);
            }
            self.picker = None;
            self.panel = Some(if why == Lost::Gone {
                Panel::Sources
            } else {
                Panel::Frame
            });
            self.camera_list = why != Lost::Gone;
        }
    }

    pub(super) fn install_question(&mut self, ui: &mut Ui) {
        let status = self.engine.status();
        // An installed camera that only needs a newer version: nothing is started by it, and
        // there is no other way to offer.
        let update = status.old_camera;
        let newer = update && !status.needs_filter;
        // Without OBS standing in, the second choice is the camera that is there already.
        let (other, note) = if status.obs {
            ("Send through OBS instead", "If you have OBS.")
        } else {
            ("Use the old camera for now", "Not all apps see it.")
        };
        let title = if update {
            "Update the camera"
        } else {
            "Install the camera"
        };
        let button = if update {
            "Update camera"
        } else {
            "Install camera"
        };
        let what = if update {
            "An earlier \"Open Camera\" is on this PC. Updating it lets all your apps see you \
             at once."
        } else {
            "Other programs can only see you once \"Open Camera\" is added to this PC."
        };
        // What has to be done first stands on its own.
        let body = if newer {
            let names: Vec<&str> = status.users.iter().map(|u| u.name.as_str()).collect();
            let using = if names.is_empty() {
                String::new()
            } else {
                format!(": {}", names.join(", "))
            };
            format!(
                "Updating the camera lets you hide from one app while the others still see you.\n\n\
             Close every app that is using the camera first{using}. Windows will ask for \
             administrator permission: choose Yes.\n\nNothing else is changed."
            )
        } else {
            format!(
                "{what}\n\nClose browsers and Discord first. Windows will ask for administrator \
             permission: choose Yes.\n\nThen your camera starts by itself. Nothing else is \
             changed."
            )
        };
        let spoken = format!("{title}. {body}");
        // The sheet is as tall as its words need.
        let galley = ui.painter().layout(
            body,
            theme::sans(theme::LEAD),
            INK,
            theme::INSTALL_WIDTH - 2.0 * theme::SHEET_PAD,
        );
        let below = theme::SHEET_BODY + galley.size().y + theme::SHEET_NUMBERS;
        start::sheet(
            ui,
            vec2(
                theme::INSTALL_WIDTH,
                below
                    + if newer {
                        theme::SHEET_FOOT
                    } else {
                        theme::INSTALL_FOOT
                    },
            ),
            title,
            |ui, rect| {
                let words = Rect::from_min_max(
                    rect.min,
                    pos2(rect.right(), rect.top() + below - theme::GAP_L),
                );
                theme::says(ui, words, Id::unique("install-words"), &spoken);
                let p = ui.painter();
                theme::text(
                    p,
                    rect.left_top() + vec2(theme::SHEET_PAD, theme::SHEET_HEAD_LOW),
                    Align2::LEFT_CENTER,
                    title,
                    theme::display(theme::SHEET),
                    INK,
                );
                let body_at = rect.left_top() + vec2(theme::SHEET_PAD, theme::SHEET_BODY);
                p.galley(body_at, galley, INK);
                let row = rect.top() + below;
                let at = |x: f32, y: f32, w: f32| {
                    Rect::from_min_size(pos2(rect.left() + x, y), vec2(w, theme::HIT_BIG))
                };
                let press = |ui: &mut Ui, r: Rect, words: &str, look| {
                    let id = Id::unique(("sheet", words));
                    theme::button_at(ui, r, id, words, theme::bold(theme::LEAD), look).clicked()
                };
                let first = at(theme::SHEET_PAD, row, theme::INSTALL_BUTTON);
                if press(ui, first, button, theme::Look::Amber) {
                    self.install_sheet = false;
                    self.engine.send(Command::Install);
                }
                let not_now = at(
                    theme::SHEET_PAD + theme::INSTALL_BUTTON + theme::GAP_L,
                    row,
                    theme::NOT_NOW_BUTTON,
                );
                if press(ui, not_now, "Not now", theme::Look::Plain) {
                    self.install_sheet = false;
                }
                if newer {
                    return;
                }
                ui.painter().hline(
                    rect.shrink(theme::SHEET_PAD).x_range(),
                    row + theme::INSTALL_RULE,
                    egui::Stroke::new(1.0, LINE),
                );
                let under = row + theme::INSTALL_OTHER;
                if press(
                    ui,
                    at(theme::SHEET_PAD, under, theme::OTHER_BUTTON),
                    other,
                    theme::Look::Plain,
                ) {
                    self.install_sheet = false;
                    self.engine.send(Command::OnAir(true));
                }
                theme::text(
                    ui.painter(),
                    pos2(
                        rect.left() + theme::SHEET_PAD + theme::OTHER_BUTTON + theme::NOTE_BESIDE,
                        under + theme::HIT_BIG / 2.0,
                    ),
                    Align2::LEFT_CENTER,
                    note,
                    theme::sans(theme::NOTE),
                    MUTED,
                );
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_control_says_what_others_see() {
        let mut s = Status::default();
        assert_eq!(seen(&s), ("Start camera", "Camera off".into(), false));
        s.hidden = true;
        assert_eq!(
            seen(&s).1,
            "Camera off",
            "paused is only for a camera that is on"
        );
        s.on_air = true;
        assert_eq!(seen(&s).1, "Hidden from everyone");
        s.hidden = false;
        assert_eq!(
            seen(&s),
            ("Camera on", "No app is watching yet".into(), true)
        );
        s.readers = vec!["Discord".into()];
        assert_eq!(seen(&s).1, "Seen by Discord");
        s.readers = ["Discord", "chrome", "zoom"].map(String::from).into();
        assert_eq!(seen(&s).1, "Seen by Discord and 2 more");
        s.readers.clear();
        s.needs_filter = true;
        assert_eq!(
            seen(&s).0,
            "Camera on",
            "the earlier camera, not yet updated"
        );
        s.obs = true;
        assert_eq!(seen(&s).0, "Camera on, through OBS");
        s.lost = Some(Lost::Unplugged);
        assert_eq!(
            seen(&s),
            ("Webcam stopped", "Others see a paused card".into(), true)
        );
        s.on_air = false;
        assert_eq!(seen(&s), ("Start camera", "Webcam stopped".into(), false));
    }
}
