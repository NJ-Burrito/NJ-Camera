//! The Sources panel: where the picture comes from, where it goes, and who is taking it.

use super::App;
use super::panels::{heading, title};
use super::theme::{self, AMBER, INK, MUTED};
use crate::engine::{Command, PerApp, Status, User};
use crate::hotkeys::Action;
use crate::model::{Input, Source};
use crate::output::Format;
use crate::settings::INPUT_NAME;
use eframe::egui::{self, Align2, Id, Rect, Sense, Ui, pos2, vec2};
use std::path::PathBuf;
use std::time::Duration;

/// A row of two lines, and the small buttons at its end.
const ROW: f32 = 44.0;
const SMALL: f32 = 66.0;

/// The name an input has until the person gives it one.
fn usual_name(source: &Source, status: &Status) -> String {
    let name = match source {
        Source::Webcam(name) => name.clone(),
        Source::Picture(path) => path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        Source::Screen(device) => {
            let at = status.screens.iter().position(|s| s == device);
            format!("Screen {}", at.map_or(1, |n| n + 1))
        }
    };
    name.chars().take(INPUT_NAME).collect()
}

fn available(source: &Source, status: &Status) -> bool {
    match source {
        Source::Webcam(name) => status.cameras.contains(name),
        Source::Picture(path) => path.is_file(),
        Source::Screen(device) => status.screens.contains(device),
    }
}

fn since(time: Duration) -> String {
    match time.as_secs() / 60 {
        0 => "Just now".into(),
        m @ 1..60 => format!("For {m} min"),
        m => format!("For {} h {} min", m / 60, m % 60),
    }
}

/// Two lines of words in a place, cut off where it ends.
fn two_lines(ui: &Ui, rect: Rect, id: Id, first: &str, second: &str, color: egui::Color32) {
    theme::says(ui, rect, id, &format!("{first}. {second}"));
    let p = ui.painter_at(rect);
    let at = |dy: f32| pos2(rect.left() + 10.0, rect.center().y + dy);
    let font = theme::bold(theme::BODY);
    theme::text(&p, at(-8.0), Align2::LEFT_CENTER, first, font, INK);
    let font = theme::sans(theme::NOTE);
    theme::text(&p, at(9.0), Align2::LEFT_CENTER, second, font, color);
}

fn row(ui: &mut Ui) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover())
        .0
}

fn words(ui: &mut Ui, s: &str) {
    ui.label(
        egui::RichText::new(s)
            .font(theme::sans(theme::NOTE))
            .color(MUTED),
    );
}

fn small_button(ui: &mut Ui, rect: Rect, id: Id, words: &str, look: theme::Look) -> egui::Response {
    theme::button_at(ui, rect, id, words, theme::sans(theme::NOTE), look)
}

impl App {
    /// The live input, as the settings say or as the webcam that is running.
    fn live_source(&self) -> Option<Source> {
        let camera = self.engine.status().camera.clone();
        self.settings
            .other_input
            .clone()
            .or_else(|| camera.map(Source::Webcam))
    }

    fn switch_to(&mut self, source: &Source) {
        match source {
            Source::Webcam(name) => {
                self.settings.selected_camera = Some(name.clone());
                self.settings.other_input = None;
            }
            other => self.settings.other_input = Some(other.clone()),
        }
        self.engine.send(Command::Input(source.clone()));
    }

    pub(super) fn add_input(&mut self, source: Source) {
        if self.settings.inputs.iter().any(|i| i.source == source) {
            return;
        }
        let name = usual_name(&source, self.engine.status());
        self.settings.inputs.push(Input { name, source });
    }

    pub(super) fn sources_panel(&mut self, ui: &mut Ui) {
        let status = self.engine.status().clone();
        ui.spacing_mut().item_spacing.y = theme::GAP_XS;
        title(ui, "Sources");
        self.inputs(ui, &status);
        self.outputs(ui, &status);
        let top = ui.cursor().top();
        self.users(ui, &status);
        // Asked for by name, so brought into sight: a short window has it below the fold.
        // Waits for the list: it arrives a moment after the panel does.
        if !status.users.is_empty() && std::mem::take(&mut self.to_users) {
            let foot = ui.cursor().top();
            let part = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=foot);
            // At once: nothing is to be followed by the eye in a panel that just opened.
            let at_once = egui::style::ScrollAnimation::none();
            ui.scroll_to_rect_animation(part, Some(egui::Align::TOP), at_once);
        }
    }

    fn inputs(&mut self, ui: &mut Ui, status: &Status) {
        heading(ui, "Inputs");
        words(
            ui,
            "One is live at a time. To remove it, switch to another first.",
        );
        let live = self.live_source();
        // What is running is always in the list, so that it can be gone back to.
        if let Some(source) = live.clone() {
            self.add_input(source);
        }
        let mut chosen = None;
        let mut remove = None;
        for (i, input) in self.settings.inputs.clone().iter().enumerate() {
            if self.renaming_input.as_ref().is_some_and(|r| r.0 == i) {
                self.rename_row(ui, i);
                continue;
            }
            let is_live = live.as_ref() == Some(&input.source);
            let state = if is_live && status.lost.is_none() {
                "Live"
            } else if !is_live && available(&input.source, status) {
                "Ready"
            } else {
                "Not connected"
            };
            let rect = row(ui);
            let at = |right: f32| {
                Rect::from_min_size(
                    pos2(rect.right() - right, rect.top() + 4.0),
                    vec2(SMALL, 36.0),
                )
            };
            let (rename, gone) = (at(2.0 * SMALL + 4.0), at(SMALL));
            let main = rect.with_max_x(rename.left() - 6.0);
            let look = if is_live {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            };
            let font = theme::bold(theme::BODY);
            let r = theme::button_at(ui, main, Id::unique(("input", i)), "", font, look);
            theme::switched(&r, is_live, &format!("{}. {state}", input.name));
            if r.gained_focus() {
                r.scroll_to_me(None);
            }
            let color = if is_live { AMBER } else { MUTED };
            let p = ui.painter_at(main.shrink2(vec2(6.0, 0.0)));
            let at = |dy: f32| pos2(main.left() + 10.0, main.center().y + dy);
            let font = theme::bold(theme::BODY);
            theme::text(&p, at(-8.0), Align2::LEFT_CENTER, &input.name, font, INK);
            let font = theme::sans(theme::NOTE);
            theme::text(&p, at(9.0), Align2::LEFT_CENTER, state, font, color);
            if r.clicked() && (!is_live || status.lost.is_some()) {
                chosen = Some(input.source.clone());
            }
            let id = Id::unique(("rename-input", i));
            if small_button(ui, rename, id, "Rename", theme::Look::Plain).clicked() {
                self.renaming_input = Some((i, input.name.clone()));
            }
            // The live one stays: switch to another first.
            ui.add_enabled_ui(!is_live, |ui| {
                let id = Id::unique(("remove-input", i));
                if small_button(ui, gone, id, "Remove", theme::Look::Plain).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.settings.inputs.remove(i);
            self.renaming_input = None;
        }
        if let Some(source) = chosen {
            self.switch_to(&source);
        }
        if theme::toggle(ui, "Add", self.adding).clicked() {
            self.adding = !self.adding;
            if self.adding {
                self.engine.send(Command::ListSources);
            }
        }
        if self.adding {
            self.add_list(ui, status);
        }
    }

    fn rename_row(&mut self, ui: &mut Ui, i: usize) {
        let Some((_, mut typed)) = self.renaming_input.take() else {
            return;
        };
        let mut done = false;
        ui.horizontal(|ui| {
            let id = Id::unique(("input-name", i));
            let size = vec2(ui.available_width() - SMALL - 8.0, ROW);
            let fresh = ui.data_mut(|d| d.get_temp::<bool>(id).is_none());
            let r = theme::text_box(ui, size, id, "Name of this input", &mut typed, "Name");
            if fresh {
                r.request_focus();
                ui.data_mut(|d| d.insert_temp(id, true));
            }
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            done = theme::chip(ui, "Save").clicked() || entered;
            if done {
                ui.data_mut(|d| d.remove_temp::<bool>(id));
            }
        });
        if !done {
            self.renaming_input = Some((i, typed));
            return;
        }
        let typed: String = typed.trim().chars().take(INPUT_NAME).collect();
        if !typed.is_empty()
            && let Some(input) = self.settings.inputs.get_mut(i)
        {
            input.name = typed;
        }
    }

    fn add_list(&mut self, ui: &mut Ui, status: &Status) {
        let listed = |s: &Source| self.settings.inputs.iter().any(|i| &i.source == s);
        let found: Vec<Source> = status
            .cameras
            .iter()
            .cloned()
            .map(Source::Webcam)
            .chain(status.screens.iter().cloned().map(Source::Screen))
            .filter(|s| !listed(s))
            .collect();
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            for source in found {
                if theme::chip(ui, &usual_name(&source, status)).clicked() {
                    add = Some(source);
                }
            }
            if theme::chip(ui, "Picture file").clicked()
                && let Some(path) = pick_picture()
            {
                add = Some(Source::Picture(path));
            }
        });
        if let Some(source) = add {
            self.add_input(source);
            self.adding = false;
        }
    }

    fn outputs(&mut self, ui: &mut Ui, status: &Status) {
        heading(ui, "Outputs");
        let name = if status.obs {
            "OBS Virtual Camera"
        } else {
            "Open Camera"
        };
        let sending = match status.sent {
            _ if !status.on_air => "Off".to_string(),
            _ if status.hidden => "Hidden from everyone".into(),
            Some(m) => format!("{} × {}, {} fps", m.width, m.height, m.fps),
            None => {
                let f = self.settings.framing;
                let f = Format::fitted(f.size[0], f.size[1], f.fps);
                format!("{} × {}, {} fps", f.width, f.height, f.fps)
            }
        };
        let rect = row(ui);
        let button = Rect::from_min_size(
            pos2(rect.right() - 96.0, rect.top() + 4.0),
            vec2(96.0, 36.0),
        );
        let text = rect.with_max_x(button.left() - 6.0);
        two_lines(ui, text, Id::unique("output"), name, &sending, MUTED);
        let (words, look) = if status.on_air {
            ("Turn off", theme::Look::Chosen)
        } else {
            ("Turn on", theme::Look::Plain)
        };
        if small_button(ui, button, Id::unique("camera-switch"), words, look).clicked() {
            self.toggle_air();
        }
        if !status.needs_filter {
            let on = self.settings.windows_camera;
            let rect = row(ui);
            let button = Rect::from_min_size(
                pos2(rect.right() - 96.0, rect.top() + 4.0),
                vec2(96.0, 36.0),
            );
            let text = rect.with_max_x(button.left() - 6.0);
            let (state, words, look) = if on {
                ("On: it can pick you too", "Turn off", theme::Look::Chosen)
            } else {
                ("Off: it cannot see you", "Turn on", theme::Look::Plain)
            };
            let name = "Windows Camera app";
            two_lines(ui, text, Id::unique("windows-output"), name, state, MUTED);
            let r = small_button(ui, button, Id::unique("windows-switch"), words, look);
            theme::switched(&r, on, &format!("{words}, {name}"));
            if r.clicked() {
                self.settings.windows_camera = !on;
            }
        }
    }

    fn users(&mut self, ui: &mut Ui, status: &Status) {
        heading(ui, "Using your camera now");
        if status.users.is_empty() {
            // OBS cannot tell who reads it, so nothing is claimed about that.
            words(
                ui,
                if status.obs {
                    "OBS cannot say which app is using it. In your app, pick OBS Virtual Camera."
                } else {
                    "No app is using it. In your call or recording app, pick Open Camera."
                },
            );
            return;
        }
        for user in &status.users {
            self.user_row(ui, user);
        }
        if status.hidden && self.settings.hotkeys {
            let c = crate::hotkeys::combo(&self.settings.keys, Action::Hide);
            words(
                ui,
                &format!("Everyone sees the paused card. {} shows you.", c.text()),
            );
        }
    }

    fn user_row(&mut self, ui: &mut Ui, user: &User) {
        let rect = row(ui);
        let button = Rect::from_min_size(
            pos2(rect.right() - 96.0, rect.top() + 4.0),
            vec2(96.0, 36.0),
        );
        let can = user.control == PerApp::Yes;
        let end = if user.control == PerApp::Windows || user.control == PerApp::Unknown {
            rect.right()
        } else {
            button.left() - 6.0
        };
        let mut line = since(user.since.elapsed());
        if can && user.still {
            line += ", sees the paused card";
        }
        let id = Id::unique(("user", &user.name));
        let color = if can && user.still { AMBER } else { MUTED };
        two_lines(ui, rect.with_max_x(end), id, &user.name, &line, color);
        match user.control {
            PerApp::Yes | PerApp::Update => {
                let (words, look) = if can && user.still {
                    ("Show me", theme::Look::Amber)
                } else {
                    ("Hide me", theme::Look::Plain)
                };
                ui.add_enabled_ui(can, |ui| {
                    let id = Id::unique(("still", &user.name));
                    let r = small_button(ui, button, id, words, look);
                    theme::switched(&r, user.still, &format!("{words}, {}", user.name));
                    if r.clicked() {
                        self.engine
                            .send(Command::Still(user.name.clone(), !user.still));
                    }
                });
            }
            PerApp::Windows => words(
                ui,
                &format!(
                    "{} reads the Windows camera, which apps share, so you cannot hide from it alone.",
                    user.name
                ),
            ),
            PerApp::Unknown => words(
                ui,
                &format!(
                    "{} runs as administrator, so you cannot hide from it alone.",
                    user.name
                ),
            ),
        }
        if user.control == PerApp::Update {
            words(
                ui,
                &format!(
                    "To hide from {} alone, update the camera when you are not in a call.",
                    user.name
                ),
            );
            let id = Id::unique(("update-camera", &user.name));
            let width = theme::text_width(ui, "Update camera", theme::sans(theme::BODY)) + 27.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
            if small_button(ui, rect, id, "Update camera", theme::Look::Plain).clicked() {
                self.install_sheet = true;
            }
        }
    }
}

fn pick_picture() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Picture", &["png", "jpg", "jpeg"])
        .pick_file()
}
