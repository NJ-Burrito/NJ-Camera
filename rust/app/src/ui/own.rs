//! Adding a person's own files: the "Add your own" button, files dropped on the window, the
//! question what a picture is for, and taking things away again.

use super::picker::{Imported, Picker, import};
use super::theme::{self, INK};
use super::undo::Doomed;
use super::{App, Undo};
use crate::own::{Own, Wear, choices};
use eframe::egui::{self, Align2, Sense, Ui, vec2};
use std::path::{Path, PathBuf};

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

impl App {
    pub(super) fn add_dialog(&mut self) {
        let Some(paths) = rfd::FileDialog::new()
            .add_filter(
                "Colour table, picture or effect pack",
                &["cube", "png", "jpg", "jpeg", "svg", "json"],
            )
            .pick_files()
        else {
            return;
        };
        self.add_paths(paths);
    }

    pub(super) fn take_drops(&mut self, ctx: &egui::Context) {
        let paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        if !paths.is_empty() {
            self.add_paths(paths);
        }
    }

    /// Adds what needs no question, and asks about the rest in the picker.
    pub(super) fn add_paths(&mut self, paths: Vec<PathBuf>) {
        if self.picker.is_none() {
            self.panel = None;
            self.picker = Some(Picker::default());
        }
        let mut words = Vec::new();
        for path in paths {
            match choices(&path) {
                Err(e) => words.push(format!("{} was not added: {e}.", file_name(&path))),
                Ok([]) => words.push(self.add_file(&path, None)),
                Ok([only]) => words.push(self.add_file(&path, Some(*only))),
                Ok(_) => {
                    if let Some(picker) = &mut self.picker {
                        picker.asking.push(path);
                    }
                }
            }
        }
        if !words.is_empty() {
            self.say(words.join(" "));
        }
    }

    /// Adds one file and returns what to tell the person.
    fn add_file(&mut self, path: &Path, wear: Option<Wear>) -> String {
        let (stack, looks) = (self.settings.stack.clone(), self.settings.looks.clone());
        // A shared look is not a file of effects: it goes to the looks.
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && std::fs::metadata(path).is_ok_and(|m| m.len() <= 256 * 1024)
            && let Ok(Imported::Look(look)) = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|text| import(&text))
        {
            let words = format!("Added the look {}. It is in the row of looks.", look.name);
            self.settings.looks.push(look);
            let back = Undo::Added {
                folder: None,
                stack,
                looks,
            };
            self.offer_undo(words.clone(), back);
            return words;
        }
        match self.engine.add_own(path, wear) {
            Ok(added) => {
                // One thing is put on at once; a pack of several waits to be chosen from.
                if let [id] = added.effects.as_slice()
                    && self.settings.stack.position(id).is_none()
                {
                    self.add_effect(id);
                }
                let words = format!("Added {}. It is under Mine.", added.name);
                let back = Undo::Added {
                    folder: Some(added.folder),
                    stack,
                    looks,
                };
                self.offer_undo(words.clone(), back);
                words
            }
            Err(e) => format!("{} was not added: {e}.", file_name(path)),
        }
    }

    pub(super) fn ask_what(&mut self, ui: &mut Ui) {
        let Some(path) = self.picker.as_ref().and_then(|p| p.asking.first()).cloned() else {
            return;
        };
        let Ok(wears) = choices(&path) else {
            return;
        };
        let mut chosen = None;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(format!("What is {}?", file_name(&path))).color(INK));
            for wear in wears {
                if theme::chip(ui, wear.name()).clicked() {
                    chosen = Some(*wear);
                }
            }
            cancel = theme::chip(ui, "Cancel").clicked();
        });
        ui.add_space(theme::GAP_S);
        if chosen.is_none() && !cancel {
            return;
        }
        if let Some(picker) = &mut self.picker {
            picker.asking.remove(0);
        }
        if let Some(wear) = chosen {
            let words = self.add_file(&path, Some(wear));
            self.say(words);
        }
    }

    /// Takes it off at once; the files go to the Recycle Bin when the undo offer ends.
    pub(super) fn remove_added(&mut self, own: Own) {
        // What an earlier offer holds goes first, so the list below is what is there.
        self.settle();
        let stack = self.settings.stack.clone();
        let favorites = self.settings.favorites.clone();
        for id in &own.effects {
            if let Some(at) = self.settings.stack.position(id) {
                self.take_off(at);
            }
            self.settings.favorites.retain(|f| f != id);
        }
        let words = format!("{} removed.", own.name);
        let back = Doomed::Own {
            own,
            stack,
            favorites,
        };
        self.offer_undo(words, Undo::Binned(back));
    }

    /// One row for each thing added, to take it away again.
    pub(super) fn own_rows(&mut self, ui: &mut Ui) {
        let mut remove = None;
        let doomed = self.doomed_own().map(|o| o.folder.clone());
        for own in self.engine.own() {
            if Some(&own.folder) == doomed.as_ref() {
                continue;
            }
            ui.push_id(("own", &own.folder), |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(260.0, 36.0), Sense::hover());
                    theme::text(
                        &ui.painter_at(rect),
                        rect.left_center(),
                        Align2::LEFT_CENTER,
                        &own.name,
                        theme::sans(theme::BODY),
                        INK,
                    );
                    let r = theme::chip(ui, "Remove");
                    theme::named(&r, &format!("Remove {}", own.name));
                    if r.clicked() {
                        remove = Some(own.clone());
                    }
                });
            });
        }
        let Some(own) = remove else {
            return;
        };
        self.remove_added(own);
    }
}
