//! "Try it on": a still of each effect on top of what is worn, and the saved looks.

use super::theme::{self, AMBER, CONTROL, INK, LINE, MUTED};
use super::{App, layout};
use crate::engine::{EffectInfo, Group};
use crate::model::{Look, Piece, Thumb};
use eframe::egui::{
    self, Align2, Id, Key, Modifiers, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use open_camera_effect_core::EffectPack;
use serde::{Deserialize, Serialize};

/// The strip of effects used last.
const RECENT: usize = 8;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    All,
    Group(Group),
    Mine,
}

pub struct Picker {
    pub search: String,
    pub tab: Tab,
    /// The thumbnail chosen with the arrow keys.
    pub cursor: Option<usize>,
    /// The chosen thumbnail is brought into sight once, not held there against the wheel.
    pub(super) reveal: bool,
    pub columns: usize,
    pub(super) fresh: bool,
    /// The effect whose tags are under its name, and where they were drawn.
    pub(super) tags: Option<(String, Rect)>,
    /// Pictures added that wait to be told what they are.
    pub(super) asking: Vec<std::path::PathBuf>,
}

impl Default for Picker {
    fn default() -> Self {
        Self {
            search: String::new(),
            tab: Tab::All,
            cursor: None,
            reveal: false,
            columns: 6,
            fresh: true,
            tags: None,
            asking: Vec::new(),
        }
    }
}

/// A look as a file to give to someone.
#[derive(Deserialize, Serialize)]
struct Shared {
    open_camera_look: u32,
    #[serde(flatten)]
    look: Look,
}

pub fn look_to_json(look: &Look) -> String {
    let shared = Shared {
        open_camera_look: 1,
        look: look.clone(),
    };
    serde_json::to_string_pretty(&shared).unwrap_or_default()
}

pub enum Imported {
    Look(Look),
    Pack,
}

/// A shared look, or an effect pack of the kind version 0.5 read.
pub fn import(text: &str) -> Result<Imported, String> {
    if text.len() > 256 * 1024 {
        return Err("it is larger than 256 KiB".into());
    }
    if let Ok(mut s) = serde_json::from_str::<Shared>(text)
        && s.open_camera_look == 1
        && !s.look.name.trim().is_empty()
    {
        s.look.picture.as_mut().map(crate::settings::clean_picture);
        return Ok(Imported::Look(s.look));
    }
    EffectPack::parse(text)
        .map(|_| Imported::Pack)
        .map_err(|_| "it is neither a shared look nor an effect pack".into())
}

/// How well an effect answers what was typed, lower is better; `None` when a word is not there.
/// Each typed word counts where it is found first: name, tags, description, group.
fn rank(effect: &EffectInfo, query: &str) -> Option<usize> {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let fields = [
        words(&effect.name),
        words(&effect.tags.join(" ")),
        words(&effect.description),
        words(effect.group.name()),
    ];
    words(query)
        .iter()
        .map(|typed| {
            fields
                .iter()
                .position(|f| f.iter().any(|w| w.starts_with(typed)))
        })
        .sum()
}

impl App {
    /// The effects the picker lists now, in order.
    pub(super) fn listed(&self) -> Vec<String> {
        let Some(picker) = &self.picker else {
            return Vec::new();
        };
        // What is being removed is already gone from the list.
        let doomed = self
            .doomed_own()
            .map(|o| o.effects.clone())
            .unwrap_or_default();
        let mut found: Vec<(usize, &EffectInfo)> = self
            .engine
            .catalog()
            .iter()
            .filter(|e| !doomed.contains(&e.id))
            .filter(|e| match picker.tab {
                Tab::All => true,
                Tab::Group(g) => e.group == g,
                Tab::Mine => {
                    self.settings.favorites.contains(&e.id)
                        || self.engine.own().iter().any(|o| o.effects.contains(&e.id))
                }
            })
            .filter_map(|e| rank(e, &picker.search).map(|r| (r, e)))
            .collect();
        // Stable: equal matches keep the catalogue's order.
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, e)| e.id.clone()).collect()
    }

    pub(super) fn add_effect(&mut self, id: &str) {
        // One background at a time.
        if self.engine.info(id).is_some_and(|e| e.group == Group::Room) {
            for old in self.backgrounds_worn(id) {
                if let Some(at) = self.settings.stack.position(&old) {
                    let name = |id: &str| self.engine.info(id).map_or(id, |e| &e.name).to_owned();
                    let words = format!(
                        "One background at a time: {} replaced {}.",
                        name(id),
                        name(&old)
                    );
                    self.take_off(at);
                    self.say(words);
                }
            }
        }
        self.settings.stack.add(Piece::new(id));
        self.settings.history.retain(|h| h != id);
        self.settings.history.insert(0, id.into());
        self.settings.history.truncate(10);
    }

    /// What a click or Enter on an effect of the list does: a worn one comes off.
    fn pick(&mut self, id: &str) {
        match self.settings.stack.position(id) {
            Some(at) => self.remove_effect(at),
            None => self.add_effect(id),
        }
    }

    /// The three tags nearest to what was typed.
    fn nearest_tags(&self, query: &str) -> Vec<String> {
        let typed = query.to_lowercase();
        let mut tags: Vec<&String> = self.engine.catalog().iter().flat_map(|e| &e.tags).collect();
        tags.sort();
        tags.dedup();
        tags.sort_by_key(|t| distance(&typed, &t.to_lowercase()));
        tags.into_iter().take(3).cloned().collect()
    }

    /// Backgrounds worn now, other than `id`.
    pub(super) fn backgrounds_worn(&self, id: &str) -> Vec<String> {
        self.settings
            .stack
            .0
            .iter()
            .filter(|p| p.effect != id)
            .filter(|p| {
                self.engine
                    .info(&p.effect)
                    .is_some_and(|e| e.group == Group::Room)
            })
            .map(|p| p.effect.clone())
            .collect()
    }

    fn toggle_favorite(&mut self, id: &str) {
        let list = &mut self.settings.favorites;
        match list.iter().position(|f| f == id) {
            Some(i) => {
                list.remove(i);
            }
            None => list.push(id.into()),
        }
    }

    /// Arrows and Enter, read before any widget can take them.
    pub(super) fn picker_keys(&mut self, ui: &mut Ui) {
        let listed = self.listed();
        let focused = ui.memory(|m| m.focused());
        let free = focused.is_none() || focused == Some(Id::unique("search"));
        let Some(picker) = &mut self.picker else {
            return;
        };
        if !free || listed.is_empty() {
            return;
        }
        let columns = picker.columns.max(1) as isize;
        for (key, step) in [
            (Key::ArrowLeft, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowUp, -columns),
            (Key::ArrowDown, columns),
        ] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                let next = picker.cursor.map_or(0, |c| {
                    (c as isize + step).clamp(0, listed.len() as isize - 1) as usize
                });
                picker.cursor = Some(next);
                picker.reveal = true;
            }
        }
        if let Some(id) = picker.cursor.and_then(|c| listed.get(c))
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        {
            let id = id.clone();
            self.pick(&id);
        }
    }

    pub(super) fn picker(&mut self, ui: &mut Ui, area: Rect) {
        self.preview = None;
        if self.picker.is_none() {
            // A handful not kept goes with the list.
            self.surprise.clear();
            return;
        }
        let rect = layout::picker(area);
        ui.interact(rect, Id::unique("picker"), Sense::CLICK | Sense::DRAG);
        theme::fill(ui.painter(), rect, theme::R_PANEL, theme::panel_fill());
        theme::outline(ui.painter(), rect, theme::R_PANEL, 1.0, LINE);
        let inner = rect.shrink2(vec2(24.0, 0.0));

        let compact = rect.width() < 1000.0;
        // One header row: search, groups, the privacy switch, Done.
        let top = rect.top() + 13.0;
        let done = Rect::from_min_size(pos2(inner.right() - 62.0, top), vec2(62.0, 36.0));
        let id = Id::unique("done");
        let font = theme::bold(theme::BODY);
        if theme::button_at(ui, done, id, "Done", font, theme::Look::Plain).clicked() {
            self.picker = None;
            return;
        }
        let share = self.settings.share_preview;
        let label = "Others see it while I try";
        let (words, size) = if compact {
            ("Others see it\nwhile I try", 12.0)
        } else {
            (label, 13.0)
        };
        let galley = ui
            .painter()
            .layout_no_wrap(words.to_owned(), theme::sans(size), INK);
        let width = galley.size().x + 34.0;
        let toggle = Rect::from_min_size(pos2(done.left() - 8.0 - width, top), vec2(width, 36.0));
        let r = ui.interact(toggle, Id::unique("share"), Sense::click());
        r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, share, label));
        let p = ui.painter();
        if r.hovered() {
            let face = theme::face(theme::state(&r), false, theme::panel_fill());
            theme::fill(p, toggle, theme::R, face.fill);
        }
        let dot = Rect::from_min_size(toggle.left_center() + vec2(6.0, -7.0), vec2(14.0, 14.0));
        if share {
            theme::fill(p, dot, theme::R_TICK, AMBER);
        } else {
            theme::outline(p, dot, theme::R_TICK, 1.5, CONTROL);
        }
        let ink = if share || r.hovered() { INK } else { MUTED };
        p.galley_with_override_text_color(
            pos2(dot.right() + 8.0, toggle.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        theme::focus_ring(p, &r, theme::R_SMALL);
        if r.clicked() {
            self.settings.share_preview = !share;
        }

        // The groups from the right, then the search box in what is left.
        let tabs: Vec<(Tab, &str)> = std::iter::once((Tab::All, "All"))
            .chain(Group::ALL.map(|g| (Tab::Group(g), g.name())))
            .chain([(Tab::Mine, "Mine")])
            .collect();
        let (pad, gap) = if compact { (14.0, 3.0) } else { (26.0, 6.0) };
        let mut right = toggle.left() - 8.0 + gap;
        for (tab, name) in tabs.iter().rev() {
            let on = self.picker.as_ref().is_some_and(|p| p.tab == *tab);
            let width = theme::text_width(ui, name, theme::bold(theme::NOTE)) + pad;
            let chip = Rect::from_min_size(pos2(right - gap - width, top), vec2(width, 36.0));
            let look = if on {
                theme::Look::Chosen
            } else {
                theme::Look::Plain
            };
            let font = if on {
                theme::bold(theme::NOTE)
            } else {
                theme::sans(theme::NOTE)
            };
            let r = theme::button_at(ui, chip, Id::unique(("tab", name)), name, font, look);
            theme::switched(&r, on, name);
            if r.clicked()
                && let Some(p) = &mut self.picker
            {
                p.tab = *tab;
                p.cursor = None;
            }
            right = chip.left();
        }
        let surprise = "Surprise me";
        let width = theme::text_width(ui, surprise, theme::bold(theme::NOTE)) + pad;
        let chip = Rect::from_min_size(pos2(right - 2.0 * gap - width, top), vec2(width, 36.0));
        let id = Id::unique("surprise-me");
        let font = theme::bold(theme::NOTE);
        if theme::button_at(ui, chip, id, surprise, font, theme::Look::Plain).clicked() {
            self.surprise_me();
        }
        let right = chip.left();
        let search_left = rect.left() + if compact { 14.0 } else { 24.0 };
        let search = Rect::from_min_max(
            pos2(search_left, top - 2.0),
            // Never narrower than nothing: a window below its least size must not end the program.
            pos2(
                (search_left + 250.0)
                    .min(right - 8.0)
                    .max(search_left + 60.0),
                top + 38.0,
            ),
        );
        if let Some(p) = &mut self.picker {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(search));
            let before = p.search.clone();
            let r = theme::text_box(
                &mut child,
                search.size(),
                Id::unique("search"),
                "Search",
                &mut p.search,
                "Search",
            );
            if r.has_focus() {
                // The arrows walk the thumbnails, not the widgets around the box.
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        r.id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    );
                });
            }
            if std::mem::take(&mut p.fresh) {
                r.request_focus();
            }
            if before != p.search {
                p.cursor = (!p.search.is_empty()).then_some(0);
                p.reveal = true;
            }
        }

        let grid = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.top() + 62.0),
            pos2(rect.right() - 8.0, rect.bottom() - 4.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(grid));
        child.set_clip_rect(grid);
        // A bar that is always there and wide enough to take hold of.
        child.spacing_mut().scroll = theme::list_scroll();
        // The tags lie over the list and would take the wheel from it.
        if ui.input(|i| i.smooth_scroll_delta != egui::Vec2::ZERO)
            && let Some(p) = &mut self.picker
        {
            p.tags = None;
        }
        let tab = self.picker.as_ref().map(|p| p.tab);
        egui::ScrollArea::vertical()
            .id_salt("grid")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                self.ask_what(ui);
                if tab == Some(Tab::Mine) {
                    self.own_rows(ui);
                }
                self.recent(ui);
                self.grid(ui, compact);
            });
        self.tag_links(ui, rect);
        // One thing is tried at a time: a handful is not mixed with what the mouse passes over.
        if !self.surprise.is_empty() {
            self.preview = None;
        }
    }

    /// The effects used last, small, above the rest.
    fn recent(&mut self, ui: &mut Ui) {
        let all = self
            .picker
            .as_ref()
            .is_some_and(|p| p.tab == Tab::All && p.search.is_empty());
        let doomed = self
            .doomed_own()
            .map(|o| o.effects.clone())
            .unwrap_or_default();
        let used: Vec<String> = self
            .settings
            .history
            .iter()
            .filter(|id| !doomed.contains(*id))
            .filter(|id| self.engine.info(id).is_some())
            .take(RECENT)
            .cloned()
            .collect();
        if !all || used.is_empty() {
            return;
        }
        let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
        theme::text(
            ui.painter(),
            strip.left_center() + vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            "Recent",
            theme::sans(theme::SMALL),
            MUTED,
        );
        for (i, id) in used.iter().enumerate() {
            let cell = Rect::from_min_size(
                pos2(strip.left() + 62.0 + 70.0 * i as f32, strip.top() + 3.0),
                vec2(62.0, 44.0),
            );
            let name = self
                .engine
                .info(id)
                .map_or_else(String::new, |e| e.name.clone());
            let r = ui.interact(cell, Id::unique(("recent", id)), Sense::click());
            let worn = self.settings.stack.position(id).is_some();
            theme::switched(&r, worn, &format!("Recent: {name}"));
            if !ui.is_rect_visible(cell) {
                continue;
            }
            if (r.hovered() || r.has_focus()) && !worn {
                self.preview = Some(Piece::new(id));
            }
            self.thumbnail(ui, id, cell, theme::R);
            let p = ui.painter();
            if worn {
                theme::outline(p, cell, theme::R, 2.0, AMBER);
            } else if r.hovered() || r.has_focus() {
                let ring = theme::cell_ring(theme::state(&r));
                p.rect_stroke(cell, theme::R, ring, StrokeKind::Outside);
            }
            let clicked = r.clicked();
            r.on_hover_text(if worn {
                format!("{name}: click to remove")
            } else {
                name
            });
            if clicked {
                self.pick(id);
            }
        }
    }

    /// The still of an effect, cut to the cell, keeping the head.
    fn thumbnail(&mut self, ui: &mut Ui, id: &str, place: Rect, radius: u8) {
        let thumb = Thumb::Try(id.to_owned());
        if !self.thumbs.contains(&thumb) {
            self.thumbs.push(thumb.clone());
        }
        theme::fill(ui.painter(), place, radius, theme::TEAL_DARK);
        if let Some(t) = self.engine.thumb(&thumb) {
            // The thumbnail is square.
            let cut = (1.0 - place.height() / place.width()).max(0.0);
            egui::Image::new((t.id, place.size()))
                .uv(Rect::from_min_max(
                    t.uv.lerp_inside(vec2(0.0, cut * 0.3)),
                    t.uv.lerp_inside(vec2(1.0, 1.0 - cut * 0.7)),
                ))
                .corner_radius(radius)
                .paint_at(ui, place);
        }
    }

    fn grid(&mut self, ui: &mut Ui, compact: bool) {
        let listed = self.listed();
        let (tab, search) = self
            .picker
            .as_ref()
            .map_or((Tab::All, String::new()), |p| (p.tab, p.search.clone()));
        if listed.is_empty() && !search.is_empty() {
            self.nothing_found(ui, &search);
            return;
        }
        // "Add your own" is a cell of its own: first where own things belong.
        let first = matches!(
            tab,
            Tab::Mine | Tab::Group(Group::Room) | Tab::Group(Group::Colour)
        ) && search.is_empty();
        let last = tab == Tab::All && search.is_empty();
        let extra = usize::from(first) + usize::from(last);
        let width = ui.available_width() - 12.0;
        let smallest = if compact { 96.0 } else { 128.0 };
        let columns = (((width + 8.0) / (smallest + 8.0)) as usize).max(3);
        let cell = if compact {
            smallest
        } else {
            (width - 8.0 * (columns - 1) as f32) / columns as f32
        };
        let across = (width - cell) / (columns - 1) as f32;
        // Two rows in sight.
        let height = if compact {
            68.0
        } else {
            ((ui.clip_rect().height() - 8.0) / 2.0 - 30.0).clamp(68.0, cell)
        };
        let step = vec2(across, height + 28.0);
        let count = listed.len() + extra;
        let rows = count.div_ceil(columns);
        let (all, _) =
            ui.allocate_exact_size(vec2(width + 12.0, rows as f32 * step.y), Sense::hover());
        let place = |i: usize| {
            all.min
                + vec2(
                    6.0 + (i % columns) as f32 * step.x,
                    3.0 + (i / columns) as f32 * step.y,
                )
        };
        if extra > 0 {
            let at = place(if first { 0 } else { listed.len() });
            let tile = Rect::from_min_size(at, vec2(cell, height));
            let id = Id::unique("add-own");
            let font = theme::sans(theme::NOTE);
            let words = "Add your own";
            if theme::button_at(ui, tile, id, words, font, theme::Look::Plain).clicked() {
                self.add_dialog();
            }
        }
        if listed.is_empty() {
            let words = "Press the star on any effect to keep it here.";
            ui.label(egui::RichText::new(words).color(MUTED));
            return;
        }
        let cursor = self.picker.as_mut().and_then(|p| {
            p.columns = columns;
            // The tags stay only while the mouse is on them, or their effect is pointed at.
            let mouse = ui.input(|i| i.pointer.hover_pos());
            p.tags = p
                .tags
                .take()
                .filter(|t| mouse.is_some_and(|m| t.1.contains(m)));
            p.cursor.map(|c| (c, std::mem::take(&mut p.reveal)))
        });
        let (cursor, reveal) = cursor.map_or((None, false), |(c, r)| (Some(c), r));
        let scrolling = ui.input(|i| i.smooth_scroll_delta != egui::Vec2::ZERO);
        let mut chosen = None;
        for (i, id) in listed.iter().enumerate() {
            let at = place(i + usize::from(first));
            let thumb = Rect::from_min_size(at, vec2(cell, height));
            let whole = Rect::from_min_size(at, vec2(cell, height + 24.0));
            let name = self
                .engine
                .info(id)
                .map_or_else(String::new, |e| e.name.clone());
            let widget = Id::unique(("try", id));
            let response = ui.interact(whole, widget, Sense::click());
            let worn = self.settings.stack.position(id).is_some();
            theme::switched(&response, worn, &name);
            if reveal && cursor == Some(i) {
                ui.scroll_to_rect(whole, None);
            }
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
            if !ui.is_rect_visible(whole) {
                continue;
            }
            let favorite = self.settings.favorites.contains(id);
            let pointed = response.contains_pointer() || response.has_focus() || cursor == Some(i);
            if pointed && !worn && (response.hovered() || self.preview.is_none()) {
                self.preview = Some(Piece::new(id));
            }
            // The tags stay while the mouse travels from the cell to them.
            if pointed
                && !scrolling
                && let Some(p) = &mut self.picker
                && p.tags.is_none()
            {
                p.tags = Some((
                    id.clone(),
                    Rect::from_min_size(whole.left_bottom(), vec2(cell, 0.0)),
                ));
            }
            self.thumbnail(ui, id, thumb, theme::R_CARD);
            let p = ui.painter();
            if pointed {
                let ring = theme::cell_ring(theme::state(&response));
                p.rect_stroke(thumb, theme::R_CARD, ring, StrokeKind::Outside);
            }
            let hint = self.engine.info(id).and_then(|e| e.hint);
            let tried = self.surprise.iter().any(|p| &p.effect == id);
            let note = if tried && !worn {
                "Trying"
            } else if worn && pointed {
                "Remove"
            } else if worn {
                "On"
            } else if let Some(hint) = hint.filter(|_| pointed) {
                hint
            } else if pointed && !compact {
                "+ add"
            } else {
                ""
            };
            if !note.is_empty() {
                let w =
                    theme::text_width(ui, note, theme::sans(theme::SMALL)).min(cell - 16.0) + 12.0;
                let tag =
                    Rect::from_min_size(thumb.right_bottom() - vec2(w + 4.0, 22.0), vec2(w, 18.0));
                let p = ui.painter();
                theme::fill(p, tag, theme::R_SMALL, theme::panel_fill());
                theme::text(
                    &p.with_clip_rect(tag.intersect(p.clip_rect())),
                    tag.center(),
                    Align2::CENTER_CENTER,
                    note,
                    theme::sans(theme::SMALL),
                    AMBER,
                );
            }
            // The name on one line, cut with dots when the cell is too narrow for it.
            let mut job = egui::text::LayoutJob::simple_singleline(
                name.clone(),
                theme::bold(theme::SMALL),
                INK,
            );
            job.wrap.max_width = cell;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            let galley = ui.painter().layout_job(job);
            ui.painter()
                .galley(pos2(thumb.left(), thumb.bottom() + 5.0), galley, INK);
            if response.clicked() {
                chosen = Some(id.clone());
            }
            let mut keep = response.secondary_clicked()
                || (response.has_focus() && ui.input(|i| i.key_pressed(Key::F)));
            // On every effect, so that keeping one is seen without pointing at it. The Tab key
            // stops only at the star of the effect it is on.
            let sense = if pointed {
                Sense::click()
            } else {
                Sense::CLICK
            };
            {
                let spot = Rect::from_min_size(
                    pos2(thumb.right() - 30.0, thumb.top() + 2.0),
                    vec2(28.0, 28.0),
                );
                let r = ui.interact(spot, Id::unique(("star", id)), sense);
                let words = if favorite {
                    "Take out of Mine"
                } else {
                    "Keep in Mine"
                };
                theme::named(&r, &format!("{words}: {name}"));
                let p = ui.painter();
                let state = theme::state(&r);
                let face = theme::face(state, false, theme::panel_fill());
                p.circle(spot.center(), 12.0, face.fill, Stroke::new(1.0, face.line));
                star(p, spot.center(), favorite, theme::sign(state));
                theme::focus_ring(p, &r, theme::R_PANEL);
                keep |= r.clicked();
            }
            if keep {
                self.toggle_favorite(id);
            }
        }
        if let Some(id) = chosen {
            self.pick(&id);
        }
    }

    fn nothing_found(&mut self, ui: &mut Ui, search: &str) {
        let near = self.nearest_tags(search);
        ui.add_space(theme::GAP_L);
        ui.label(egui::RichText::new(format!("Nothing found for {search}")).color(INK));
        ui.horizontal_wrapped(|ui| {
            super::panels::beside(ui, "Try");
            for tag in near {
                if theme::chip(ui, &tag).clicked()
                    && let Some(p) = &mut self.picker
                {
                    p.search.clone_from(&tag);
                    p.tab = Tab::All;
                    p.cursor = None;
                }
            }
        });
    }

    /// The tags of the pointed effect, under its name, each one a search.
    fn tag_links(&mut self, ui: &mut Ui, picker: Rect) {
        let Some((id, place)) = self.picker.as_ref().and_then(|p| p.tags.clone()) else {
            return;
        };
        let tags: Vec<String> = self
            .engine
            .info(&id)
            .map_or_else(Vec::new, |e| e.tags.iter().take(3).cloned().collect());
        if tags.is_empty() {
            return;
        }
        let corner = pos2(
            place.min.x,
            place
                .min
                .y
                .min(picker.bottom() - 30.0)
                .max(picker.top() + 62.0),
        );
        let mut chosen = None;
        let shown = egui::Area::new(Id::unique("tag-links"))
            .order(egui::Order::Foreground)
            .fixed_pos(corner)
            .constrain(true)
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(theme::NIGHT)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(theme::R)
                    .inner_margin(theme::tag_margin())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for tag in &tags {
                                let words = egui::RichText::new(tag)
                                    .font(theme::sans(theme::SMALL))
                                    .color(AMBER)
                                    .underline();
                                if ui.link(words).clicked() {
                                    chosen = Some(tag.clone());
                                }
                            }
                        });
                    });
            });
        let area = shown.response.rect;
        if let Some(p) = &mut self.picker {
            p.tags = Some((id, area));
            if let Some(tag) = chosen {
                p.search = tag;
                p.tab = Tab::All;
                p.cursor = None;
                p.tags = None;
            }
        }
    }

    pub(super) fn share_look(&mut self, look: &Look) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Open Camera look", &["json"])
            .set_file_name(format!("{}.json", look.name))
            .save_file()
        else {
            return;
        };
        self.say(match std::fs::write(&path, look_to_json(look)) {
            Ok(()) => format!("Look saved to {}", path.display()),
            Err(e) => format!("The look was not saved: {e}. Try another folder."),
        });
    }
}

/// A five-pointed star, filled when the effect is kept.
fn star(p: &egui::Painter, at: egui::Pos2, filled: bool, ink: egui::Color32) {
    let points: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let angle = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
            let r = if i % 2 == 0 { 8.0 } else { 3.6 };
            at + vec2(angle.cos(), angle.sin()) * r
        })
        .collect();
    if filled {
        // A star is not convex: a fan from its middle.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(at, AMBER);
        for &point in &points {
            mesh.colored_vertex(point, AMBER);
        }
        for i in 0..10 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
        }
        p.add(mesh);
    } else {
        p.add(egui::Shape::closed_line(points, Stroke::new(1.4, ink)));
    }
}

/// How many letters must change to make one word the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut left_above = std::mem::replace(&mut row[0], i + 1);
        for (j, &y) in b.iter().enumerate() {
            let change = left_above + usize::from(x != y);
            left_above = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(left_above + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_words_are_near() {
        assert_eq!(distance("hat", "hat"), 0);
        assert_eq!(distance("glases", "glasses"), 1);
        assert_eq!(distance("", "cat"), 3);
        assert_eq!(distance("cat", "dog"), 3);
    }

    #[test]
    fn every_typed_word_must_match_and_names_come_first() {
        let effect = |name: &str, tags: &[&str], description: &str| EffectInfo {
            id: name.into(),
            name: name.into(),
            group: Group::Head,
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            description: description.into(),
            params: Vec::new(),
            hint: None,
        };
        let hat = effect("Top hat", &["headwear", "black and white"], "A red band.");
        // Prefixes of words, in any order and any case; not the middle of a word.
        assert_eq!(rank(&hat, "HA to"), Some(0));
        assert_eq!(rank(&hat, "wear"), None);
        assert_eq!(rank(&hat, "hat blue"), None);
        assert_eq!(rank(&hat, "  -  "), Some(0));
        // Name before tag before description before group.
        let by = |q| rank(&hat, q).unwrap();
        assert!(by("top") < by("headwear") && by("headwear") < by("band"));
        assert!(by("band") < by("head hea") + by("band"));
        assert_eq!(rank(&effect("Halo", &[], "A ring."), "head"), Some(3));
        assert_eq!(by("black white"), 2);
    }

    #[test]
    fn a_shared_look_and_an_old_pack_both_come_back() {
        let mut look = Look {
            name: "Evening".into(),
            ..Default::default()
        };
        look.pieces.add(Piece::new("hat"));
        look.pieces.add(Piece::new("warm"));
        match import(&look_to_json(&look)) {
            Ok(Imported::Look(back)) => assert_eq!(back, look),
            _ => panic!("not a look"),
        }
        let pack = include_str!("../../assets/starter-pack.json");
        assert!(matches!(import(pack), Ok(Imported::Pack)));
        assert!(import("{}").is_err());
    }
}
