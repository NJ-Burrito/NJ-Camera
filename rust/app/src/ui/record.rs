//! The record bar under "On air": start, pause, stop, what goes into the take and where it went.

use super::theme::{self, AMBER, CONTROL, INK, LINE, MUTED, TRACK};
use super::undo::Doomed;
use super::{App, Panel, Undo};
use crate::engine::record::{MicState, Sound};
use crate::engine::{Command, Status, Take};
use crate::shell;
use eframe::egui::{self, Align2, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 420.0;
/// How many takes the bar lists.
const RECENT: usize = 5;

/// "0:07", "12:30", "1:02:05".
pub fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.2} GB", mb / 1000.0)
    } else {
        format!("{mb:.1} MB")
    }
}

/// An earlier take: its file, and how long it is.
pub struct Past {
    pub path: PathBuf,
    name: String,
    about: String,
}

/// The newest takes in the folder, newest first. What cannot be read is left out.
pub fn past(folder: &Path, most: usize) -> Vec<Past> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let name = crate::engine::record::short(&file)?.strip_suffix(".mp4")?;
            let data = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((data.modified().ok()?, name.to_owned(), data.len(), e.path()))
        })
        .collect();
    found.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
    found
        .into_iter()
        .take(most)
        .map(|(_, name, bytes, path)| Past {
            // A file that does not say how long it is says how large it is.
            about: length(&path).map_or_else(|| size(bytes), clock),
            name,
            path,
        })
        .collect()
}

/// How long an MP4 says it is, from its movie header.
fn length(path: &Path) -> Option<Duration> {
    let mut file = std::fs::File::open(path).ok()?;
    let all = 0..file.metadata().ok()?.len();
    let movie = find(&mut file, all, *b"moov")?;
    let header = find(&mut file, movie, *b"mvhd")?;
    file.seek(SeekFrom::Start(header.start)).ok()?;
    let mut b = [0; 32];
    file.read_exact(&mut b).ok()?;
    let word = |at: usize| Some(u32::from_be_bytes(b[at..at + 4].try_into().ok()?));
    // The later version has wider times before and after the scale.
    let (scale, ticks) = if b[0] == 1 {
        let long = u64::from_be_bytes(b[24..32].try_into().ok()?);
        (word(20)?, long)
    } else {
        (word(12)?, u64::from(word(16)?))
    };
    (ticks > 0).then_some(())?;
    Some(Duration::from_secs(ticks.checked_div(u64::from(scale))?))
}

/// Where the inside of the box of this kind lies, among the boxes in `within`.
fn find(file: &mut std::fs::File, within: Range<u64>, kind: [u8; 4]) -> Option<Range<u64>> {
    let mut at = within.start;
    while at + 8 <= within.end {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0; 8];
        file.read_exact(&mut head).ok()?;
        let (mut inside, mut length) =
            (8, u64::from(u32::from_be_bytes(head[..4].try_into().ok()?)));
        if length == 1 {
            let mut long = [0; 8];
            file.read_exact(&mut long).ok()?;
            (inside, length) = (16, u64::from_be_bytes(long));
        } else if length == 0 {
            length = within.end - at;
        }
        // A length that does not fit is a damaged or unfinished file.
        if length < inside || length > within.end - at {
            return None;
        }
        if head[4..] == kind {
            return Some(at + inside..at + length);
        }
        at += length;
    }
    None
}

impl App {
    /// The right side holds one thing at a time.
    pub(super) fn record_bar_shown(&self) -> bool {
        self.record_open
            && !self.small
            && self.picker.is_none()
            && self.panel != Some(Panel::Picture)
            // In a narrow window two panels would leave no picture.
            && !(self.narrow && self.panel.is_some())
    }

    pub fn videos_folder(&self) -> PathBuf {
        self.settings
            .record_folder
            .as_ref()
            .map_or_else(|| self.videos.clone(), PathBuf::from)
    }

    /// Seconds left before a take starts.
    pub fn counting(&self) -> Option<u64> {
        let left = f64::from(self.settings.countdown) - self.countdown?.elapsed().as_secs_f64();
        Some(left.ceil().max(1.0) as u64)
    }

    /// What the Record key does: starts, or stops what is starting or running.
    pub(super) fn record_or_stop(&mut self) {
        let status = self.engine.status();
        let running = status.take.is_some() || status.starting || self.countdown.is_some();
        if running {
            self.countdown = None;
            self.engine.send(Command::Record(None));
            return;
        }
        // The recorder opens while the seconds are counted down.
        let wait = Duration::from_secs(u64::from(self.settings.countdown));
        let now = Instant::now();
        if !wait.is_zero() {
            self.countdown = Some(now);
        }
        let take = Take {
            folder: self.videos_folder(),
            sound: self.settings.record_sound,
            plain: self.settings.record_plain,
            at: now + wait,
        };
        self.engine.send(Command::Record(Some(take)));
    }

    pub(super) fn count_down(&mut self) {
        let wait = Duration::from_secs(u64::from(self.settings.countdown));
        if self.countdown.is_some_and(|c| c.elapsed() >= wait) {
            self.countdown = None;
        }
    }

    pub(super) fn record_bar(&mut self, ui: &mut Ui, area: Rect) {
        if let Some(n) = self.counting() {
            // Large enough to be read from a chair away.
            let center = area.center();
            ui.painter()
                .circle_filled(center, 68.0, theme::panel_fill());
            theme::text(
                ui.painter(),
                center,
                Align2::CENTER_CENTER,
                n,
                theme::display(theme::COUNT),
                INK,
            );
        }
        if !self.record_bar_shown() {
            // Read afresh when the bar comes back.
            self.past = None;
            return;
        }
        let status = self.engine.status().clone();
        let rect = Rect::from_min_size(
            pos2(area.right() - 22.0 - WIDTH, area.top() + 12.0),
            vec2(WIDTH, self.record_height.min(area.height() - 24.0)),
        );
        ui.interact(rect, Id::unique("record-bar"), Sense::CLICK | Sense::DRAG);
        theme::fill(ui.painter(), rect, theme::R_PANEL, theme::panel_fill());
        theme::outline(ui.painter(), rect, theme::R_PANEL, 1.0, LINE);
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(18.0, 14.0))));
        let out = egui::ScrollArea::vertical()
            .id_salt("record-scroll")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                egui::Frame::NONE
                    .inner_margin(theme::scroll_margin())
                    .show(ui, |ui| {
                        // Close rows: the last recordings stay in sight in a small window.
                        ui.spacing_mut().item_spacing = vec2(theme::GAP_S, theme::GAP_XS);
                        self.take_rows(ui, &status);
                        self.choice_rows(ui, &status);
                        self.saved_rows(ui, &status);
                    });
                ui.min_rect().bottom()
            });
        theme::more_below(ui.painter(), out.inner_rect, out.inner);
        let used = out.content_size.y;
        if (used + 28.0 - self.record_height).abs() > 0.5 {
            self.record_height = used + 28.0;
            ui.ctx().request_repaint();
        }
    }

    fn take_rows(&mut self, ui: &mut Ui, status: &Status) {
        let free = status.take.is_none() && !status.starting && self.countdown.is_none();
        ui.horizontal(|ui| {
            if let Some((take, paused)) = &status.take {
                let words = if *paused { "Resume" } else { "Pause" };
                if theme::toggle(ui, words, *paused).clicked() {
                    self.engine.send(Command::Pause(!paused));
                }
                if primary(ui, "Stop").clicked() {
                    self.engine.send(Command::Record(None));
                }
                let words = format!("{}    {}", clock(take.recorded), size(take.bytes));
                let (r, _) = ui.allocate_exact_size(vec2(170.0, 36.0), Sense::hover());
                if !*paused {
                    ui.painter()
                        .circle_filled(r.left_center() + vec2(8.0, 0.0), 5.0, AMBER);
                }
                theme::text(
                    ui.painter(),
                    r.left_center() + vec2(22.0, 0.0),
                    Align2::LEFT_CENTER,
                    words,
                    theme::bold(theme::HEAD),
                    INK,
                );
            } else if self.countdown.is_some() || status.starting {
                if primary(ui, "Cancel").clicked() {
                    self.record_or_stop();
                }
                line(ui, "Starting…", MUTED);
            } else if primary(ui, "Start recording").clicked() {
                self.record_or_stop();
            }
            if free {
                line(ui, "Timer", MUTED);
                for (seconds, words) in [(0, "Off"), (3, "3 s"), (5, "5 s")] {
                    let on = self.settings.countdown == seconds;
                    if theme::toggle(ui, words, on).clicked() {
                        self.settings.countdown = seconds;
                    }
                }
            }
        });
        if let Some((take, _)) = &status.take
            && take.dropped > 0
        {
            line(
                ui,
                &format!("{} pictures were dropped: the PC is busy.", take.dropped),
                AMBER,
            );
        }
        if status
            .take
            .as_ref()
            .is_some_and(|t| t.0.sound == Sound::Lost)
        {
            line(
                ui,
                "The microphone is gone, so sound stopped. The picture goes on.",
                AMBER,
            );
        }
    }

    fn choice_rows(&mut self, ui: &mut Ui, status: &Status) {
        let free = status.take.is_none() && !status.starting && self.countdown.is_none();
        let (name, reason) = match &status.microphone {
            MicState::Available(m) => (Some(m.name.clone()), None),
            MicState::None => (None, Some("This webcam has no microphone.")),
            MicState::Blocked => (None, Some("Windows blocks the microphone: open settings.")),
        };
        let on = self.settings.record_sound && name.is_some();
        ui.horizontal(|ui| {
            if free {
                let plain = self.settings.record_plain;
                if theme::toggle(ui, "With effects", !plain).clicked() {
                    self.settings.record_plain = false;
                }
                if theme::toggle(ui, "Without effects", plain).clicked() {
                    self.settings.record_plain = true;
                }
            }
            // Shown when it cannot be used too, so that nobody wonders where it went.
            ui.add_enabled_ui(free && name.is_some(), |ui| {
                if theme::toggle(ui, "Record sound", on).clicked() {
                    self.settings.record_sound = !on;
                }
            });
        });
        if let Some(name) = &name {
            // The microphone's name, and how loud it hears, on one line.
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            theme::says(ui, r, Id::unique("microphone"), name);
            let left = Rect::from_min_size(r.min, vec2(r.width() * 0.55, r.height()));
            theme::text(
                &ui.painter_at(left),
                left.left_center(),
                Align2::LEFT_CENTER,
                name,
                theme::sans(theme::NOTE),
                if on { INK } else { MUTED },
            );
            if on {
                let bar = Rect::from_min_max(
                    pos2(left.right() + 8.0, r.center().y - 4.0),
                    pos2(r.right(), r.center().y + 4.0),
                );
                theme::fill(ui.painter(), bar, theme::R_TICK, TRACK);
                let mut level = bar;
                level.set_width(bar.width() * status.level.clamp(0.0, 1.0));
                theme::fill(ui.painter(), level, theme::R_TICK, AMBER);
                ui.interact(bar, Id::unique("level"), Sense::hover())
                    .widget_info(|| {
                        WidgetInfo::slider(true, f64::from(status.level), "Microphone level")
                    });
            }
        }
        if let Some(reason) = reason {
            // As low as the microphone's line, so the last recordings stay in sight.
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            theme::says(ui, r, Id::unique("microphone"), reason);
            theme::text(
                ui.painter(),
                r.left_center(),
                Align2::LEFT_CENTER,
                reason,
                theme::sans(theme::NOTE),
                MUTED,
            );
            if status.microphone == MicState::Blocked
                && theme::chip(ui, "Open settings").clicked()
                && let Err(e) = shell::open("ms-settings:privacy-microphone".as_ref())
            {
                self.say(format!("Settings did not open: {e}."));
            }
        }
    }

    fn saved_rows(&mut self, ui: &mut Ui, status: &Status) {
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top() + 2.0,
            egui::Stroke::new(1.0, CONTROL),
        );
        ui.add_space(theme::GAP_S);
        let folder = self.videos_folder();
        ui.horizontal(|ui| {
            if theme::chip(ui, "Open folder").clicked() {
                let opened = std::fs::create_dir_all(&folder)
                    .map_err(|e| e.to_string())
                    .and_then(|()| shell::open(&folder));
                if let Err(e) = opened {
                    self.say(format!("The folder did not open: {e}."));
                }
            }
            if theme::chip(ui, "Change").clicked()
                && let Some(chosen) = rfd::FileDialog::new().set_directory(&folder).pick_folder()
            {
                self.settings.record_folder = Some(chosen.display().to_string());
            }
            // The end of a long path says more than its start.
            let full = folder.display().to_string();
            let count = full.chars().count();
            let shown = if count > 24 {
                format!("…{}", full.chars().skip(count - 22).collect::<String>())
            } else {
                full.clone()
            };
            line(ui, &shown, MUTED).on_hover_text(full);
        });
        // During a take the newest file is the one being written.
        if status.take.is_some() || status.starting {
            self.past = None;
            return;
        }
        self.past_rows(ui, &folder, status.saved.as_deref());
    }

    /// The last five takes, the one just made first: it can also be removed.
    fn past_rows(&mut self, ui: &mut Ui, folder: &Path, saved: Option<&Path>) {
        let gone = self.doomed_take().map(Path::to_path_buf);
        let saved = saved.filter(|p| Some(*p) != gone.as_deref());
        let fresh = self.past.as_ref().is_some_and(|(read, of, last, _)| {
            read.elapsed() < Duration::from_secs(2) && of == folder && last.as_deref() == saved
        });
        if !fresh {
            let mut takes = past(folder, RECENT + 2);
            takes.retain(|t| {
                Some(t.path.as_path()) != saved && Some(t.path.as_path()) != gone.as_deref()
            });
            takes.truncate(RECENT - usize::from(saved.is_some()));
            let saved = saved.map(Path::to_path_buf);
            self.past = Some((Instant::now(), folder.to_path_buf(), saved, takes));
        }
        let Some((.., takes)) = &self.past else {
            return;
        };
        if takes.is_empty() && saved.is_none() {
            return;
        }
        line(ui, "Recent recordings", MUTED);
        let mut said = Ok(());
        let mut delete = None;
        if let Some(path) = saved {
            let name = path
                .file_stem()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let name = crate::engine::record::short(&name).unwrap_or(&name);
            let row = take_row(ui, name, "", 176.0);
            if row_button(ui, row, 176.0, 52.0, "Play", ("Play", 0), name) {
                said = shell::open(path);
            }
            if row_button(ui, row, 120.0, 56.0, "Show", ("Show saved", 0), name) {
                said = shell::show(path);
            }
            if row_button(ui, row, 60.0, 60.0, "Delete", ("Delete", 0), name) {
                delete = Some(path.to_path_buf());
            }
        }
        for (i, take) in takes.iter().enumerate() {
            let row = take_row(ui, &take.name, &take.about, 122.0);
            // A file that has gone since the list was read does nothing.
            if row_button(ui, row, 122.0, 56.0, "Open", ("Open", i), &take.name)
                && take.path.exists()
            {
                said = shell::open(&take.path);
            }
            if row_button(ui, row, 60.0, 60.0, "Show", ("Show", i), &take.name)
                && take.path.exists()
            {
                said = shell::show(&take.path);
            }
        }
        if let Some(path) = delete {
            self.delete_take(&path);
        }
        if let Err(e) = said {
            self.say(format!("That did not work: {e}."));
        }
    }

    /// Out of the list at once; the file goes to the Recycle Bin when the undo offer ends.
    pub fn delete_take(&mut self, path: &std::path::Path) {
        self.engine.send(Command::Forget);
        self.past = None;
        let back = Undo::Binned(Doomed::Take(path.to_path_buf()));
        self.offer_undo("Recording removed.", back);
    }
}

/// A recording's name and length, with room for buttons at the right.
fn take_row(ui: &mut Ui, name: &str, about: &str, buttons: f32) -> Rect {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    theme::says(
        ui,
        row.with_max_x(row.right() - buttons),
        Id::unique(("take", name)),
        name,
    );
    theme::text(
        ui.painter(),
        row.left_center(),
        Align2::LEFT_CENTER,
        name,
        theme::sans(theme::NOTE),
        INK,
    );
    theme::text(
        ui.painter(),
        pos2(row.right() - buttons - 12.0, row.center().y),
        Align2::RIGHT_CENTER,
        about,
        theme::sans(theme::SMALL),
        MUTED,
    );
    row
}

/// A button `right` from the row's right edge. A screen reader hears which recording it is for.
fn row_button(
    ui: &mut Ui,
    row: Rect,
    right: f32,
    width: f32,
    words: &str,
    key: (&str, usize),
    name: &str,
) -> bool {
    let rect = Rect::from_min_size(
        pos2(row.right() - right, row.top() + 1.0),
        vec2(width, 32.0),
    );
    let id = Id::unique(("past", key.0, key.1));
    let font = theme::sans(theme::NOTE);
    let r = theme::button_at(ui, rect, id, words, font, theme::Look::Plain);
    theme::named(&r, &format!("{words} {name}"));
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    r.clicked()
}

/// The one button the panel is about: larger than the rest, and amber.
fn primary(ui: &mut Ui, words: &str) -> egui::Response {
    let font = theme::bold(theme::LEAD);
    let width = theme::text_width(ui, words, font.clone()) + 28.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, theme::HIT_BIG), Sense::hover());
    let id = ui.scope_id().with(("primary", words));
    theme::button_at(ui, rect, id, words, font, theme::Look::Amber)
}

/// One line of words, level with the buttons beside it.
fn line(ui: &mut Ui, words: &str, color: egui::Color32) -> egui::Response {
    let galley = ui.painter().layout(
        words.to_owned(),
        theme::sans(theme::BODY),
        color,
        ui.available_width().max(120.0),
    );
    let size = vec2(galley.size().x, galley.size().y.max(30.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, color);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8], inside: &[u8]) -> Vec<u8> {
        let mut b = (inside.len() as u32 + 8).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(inside);
        b
    }

    /// The shape of a real file: what was recorded, then the movie header.
    fn movie(seconds: u32) -> Vec<u8> {
        let mut header = [0; 100];
        header[12..16].copy_from_slice(&1000u32.to_be_bytes());
        header[16..20].copy_from_slice(&(seconds * 1000).to_be_bytes());
        let mut file = boxed(b"mdat", &[7; 64]);
        file.extend(boxed(b"moov", &boxed(b"mvhd", &header)));
        file
    }

    #[test]
    fn the_last_takes_are_listed_newest_first_with_their_length() {
        let dir = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("past-test");
        std::fs::create_dir_all(dir.join("NJ-Camera folder.mp4")).unwrap();
        let start = std::time::SystemTime::UNIX_EPOCH;
        for minute in 0..7u32 {
            let path = dir.join(format!("NJ-Camera 2026-12-24 10.0{minute}.mp4"));
            std::fs::write(&path, movie(60 + minute)).unwrap();
            let file = std::fs::File::options().write(true).open(path).unwrap();
            let at = start + Duration::from_secs(u64::from(minute) * 60);
            file.set_modified(at).unwrap();
        }
        std::fs::write(dir.join("holiday.mp4"), movie(5)).unwrap();
        let takes = past(&dir, 5);
        let names: Vec<_> = takes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), 5);
        assert_eq!(names[0], "2026-12-24 10.06");
        assert_eq!(names[4], "2026-12-24 10.02");
        assert_eq!(takes[0].about, "1:06");
        assert!(past(&dir.join("not there"), 5).is_empty());
        // Cut off in the middle, or not a video at all: no length, and no endless reading.
        for broken in [&movie(9)[..40], b"a note".as_slice(), &[0; 32]] {
            let path = dir.join("broken.bin");
            std::fs::write(&path, broken).unwrap();
            assert_eq!(length(&path), None);
        }
    }

    #[test]
    fn time_and_size_read_like_a_recorder() {
        assert_eq!(clock(Duration::from_secs(7)), "0:07");
        assert_eq!(clock(Duration::from_secs(750)), "12:30");
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(size(3_400_000), "3.4 MB");
        assert_eq!(size(1_250_000_000), "1.25 GB");
    }
}
