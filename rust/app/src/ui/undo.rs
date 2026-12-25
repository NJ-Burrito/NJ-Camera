//! "Undo", for 8 seconds after anything that took something away or wrote over it.

use super::App;
use super::theme::{self, INK, LINE};
use crate::model::{Framing, Look, Picture, Stack};
use crate::own::Own;
use eframe::egui::{self, Align2, Id, Order, Pos2, Sense, vec2};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How long the offer stays, in seconds.
const FOR: f64 = 8.0;

/// What to put back.
pub(super) enum Undo {
    Stack(Stack),
    Looks(Vec<Look>),
    /// The controls, and Enhance with what it had set aside.
    Picture(Picture, bool, Option<Picture>),
    Framing(Framing),
    /// What a look changed: effects, zoom and light, in one.
    Wore {
        stack: Stack,
        framing: Framing,
        picture: Picture,
        enhanced: Option<Picture>,
    },
    /// How strong Enhance is.
    Enhance(f32),
    /// A setting of the webcam itself.
    Device {
        id: u32,
        value: i32,
        auto: bool,
    },
    /// Something on its way to the Recycle Bin. It goes only when the offer ends.
    Binned(Doomed),
    Keys(BTreeMap<String, String>),
    /// An added file goes to the Recycle Bin again, with what it put on.
    Added {
        folder: Option<String>,
        stack: Stack,
        looks: Vec<Look>,
    },
}

/// What waits for its offer to end. Nothing has been touched on disk yet.
pub(super) enum Doomed {
    Take(PathBuf),
    Own {
        own: Own,
        stack: Stack,
        favorites: Vec<String>,
    },
}

pub(super) struct Offer {
    words: String,
    what: Undo,
    until: Option<f64>,
}

impl App {
    pub(super) fn offer_undo(&mut self, words: impl Into<String>, what: Undo) {
        // Only one offer is open: what the last one held goes now.
        self.settle();
        self.offer = Some(Offer {
            words: words.into(),
            what,
            until: None,
        });
    }

    /// Ends the offer: what waited for it goes to the Recycle Bin.
    pub(crate) fn settle(&mut self) {
        match self.offer.take().map(|o| o.what) {
            Some(Undo::Binned(Doomed::Take(path))) => {
                if let Err(e) = (self.bin)(&path) {
                    self.say(format!("The recording was not removed: {e}."));
                }
                self.past = None;
            }
            Some(Undo::Binned(Doomed::Own { own, .. })) => {
                if let Err(e) = self.engine.remove_own(&own.folder) {
                    self.say(format!(
                        "{} was not removed: {e}. Close what uses it and try again.",
                        own.name
                    ));
                }
            }
            _ => {}
        }
    }

    /// Ends an offer whose time has passed, also while nothing is drawn.
    pub(super) fn expire(&mut self, now: f64) {
        if self
            .offer
            .as_ref()
            .is_some_and(|o| o.until.is_some_and(|t| now >= t))
        {
            self.settle();
        }
    }

    pub(super) fn doomed_take(&self) -> Option<&Path> {
        match &self.offer.as_ref()?.what {
            Undo::Binned(Doomed::Take(path)) => Some(path),
            _ => None,
        }
    }

    pub(super) fn doomed_own(&self) -> Option<&Own> {
        match &self.offer.as_ref()?.what {
            Undo::Binned(Doomed::Own { own, .. }) => Some(own),
            _ => None,
        }
    }

    /// Takes a worn effect off, with the way back.
    pub(crate) fn remove_effect(&mut self, at: usize) {
        let Some(piece) = self.settings.stack.0.get(at) else {
            return;
        };
        let name = self
            .engine
            .info(&piece.effect)
            .map_or_else(|| "The effect".into(), |e| e.name.clone());
        let before = self.settings.stack.clone();
        self.take_off(at);
        self.offer_undo(format!("{name} removed."), Undo::Stack(before));
    }

    /// Every picture control back to Auto.
    pub(super) fn reset_adjust(&mut self) {
        let s = &mut self.settings;
        let before = Undo::Picture(s.picture, s.enhance, s.before_enhance);
        s.picture.all_auto();
        self.offer_undo("Adjust was reset to Auto.", before);
    }

    fn undo(&mut self, what: Undo) {
        let s = &mut self.settings;
        match what {
            Undo::Stack(stack) => s.stack = stack,
            Undo::Looks(looks) => s.looks = looks,
            Undo::Picture(picture, enhance, before) => {
                (s.picture, s.enhance, s.before_enhance) = (picture, enhance, before);
            }
            Undo::Framing(framing) => s.framing = framing,
            Undo::Wore {
                stack,
                framing,
                picture,
                enhanced,
            } => {
                (s.stack, s.framing) = (stack, framing);
                (s.picture, s.before_enhance) = (picture, enhanced);
            }
            Undo::Enhance(strength) => s.enhance_strength = strength,
            Undo::Device { id, value, auto } => {
                self.engine
                    .send(crate::engine::Command::Control { id, value, auto });
            }
            // The file never left; the list is read again.
            Undo::Binned(Doomed::Take(_)) => self.past = None,
            Undo::Binned(Doomed::Own {
                stack, favorites, ..
            }) => (s.stack, s.favorites) = (stack, favorites),
            Undo::Keys(keys) => s.keys = keys,
            Undo::Added {
                folder,
                stack,
                looks,
            } => {
                s.stack = stack;
                s.looks = looks;
                if let Some(folder) = folder
                    && let Err(e) = self.engine.remove_own(&folder)
                {
                    self.say(format!("It was not taken away: {e}."));
                }
            }
        }
    }

    /// The offer, its foot's middle at `at`.
    pub(super) fn undo_bar(&mut self, ui: &mut egui::Ui, at: Pos2) {
        let now = ui.input(|i| i.time);
        self.expire(now);
        let Some(offer) = &mut self.offer else { return };
        let until = *offer.until.get_or_insert(now + FOR);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        let words = offer.words.clone();
        let text = theme::text_width(ui, &words, theme::sans(theme::BODY));
        let mut pressed = false;
        egui::Area::new(Id::unique("undo-bar"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(text + 122.0, 48.0), Sense::CLICK);
                theme::says(ui, rect, Id::unique("undo-words"), &words);
                theme::fill(ui.painter(), rect, theme::R_CARD, theme::panel_fill());
                theme::outline(ui.painter(), rect, theme::R_CARD, 1.0, LINE);
                theme::text(
                    ui.painter(),
                    rect.left_center() + vec2(16.0, 0.0),
                    Align2::LEFT_CENTER,
                    &words,
                    theme::sans(theme::BODY),
                    INK,
                );
                let button = egui::Rect::from_min_size(
                    rect.right_top() + vec2(-90.0, 6.0),
                    vec2(84.0, 36.0),
                );
                let id = Id::unique("undo");
                let font = theme::bold(theme::BODY);
                pressed =
                    theme::button_at(ui, button, id, "Undo", font, theme::Look::Chosen).clicked();
            });
        if pressed && let Some(offer) = self.offer.take() {
            self.undo(offer.what);
        }
    }
}
