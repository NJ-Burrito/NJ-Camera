//! Colours, type and the few widgets, all painted here: nothing keeps egui's own look.

use eframe::egui::accesskit::{Action, ActionData};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id, Key,
    Painter, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2,
    vec2,
};
use std::path::PathBuf;

pub const NIGHT: Color32 = Color32::from_rgb(0x13, 0x10, 0x0E);
pub const SURFACE: Color32 = Color32::from_rgb(0x1D, 0x19, 0x16);
pub const LINE: Color32 = Color32::from_rgb(0x33, 0x2C, 0x26);
pub const CONTROL: Color32 = Color32::from_rgb(0x4A, 0x40, 0x38);
pub const TRACK: Color32 = Color32::from_rgb(0x3A, 0x32, 0x2B);
pub const INK: Color32 = Color32::from_rgb(0xF3, 0xEE, 0xE7);
pub const MUTED: Color32 = Color32::from_rgb(0xD0, 0xC7, 0xBC);
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xA9, 0x3B);
pub const TEAL: Color32 = Color32::from_rgb(0x2C, 0x5F, 0x5A);
pub const TEAL_DARK: Color32 = Color32::from_rgb(0x1D, 0x42, 0x3E);
/// Amber under the pointer, held down, and switched off.
pub const AMBER_HOVER: Color32 = Color32::from_rgb(0xFF, 0xB9, 0x52);
pub const AMBER_PRESSED: Color32 = Color32::from_rgb(0xD9, 0x94, 0x2C);
pub const AMBER_OFF: Color32 = Color32::from_rgb(0xA8, 0x86, 0x50);
/// Pictures drawn as they are, and an effect's while it is off.
pub const TINT_ON: Color32 = Color32::WHITE;
pub const TINT_OFF: Color32 = Color32::from_gray(80);
/// The shade beside the line of Before and after; what a crop leaves out, and its thirds.
pub const SHADE_EDGE: Color32 = Color32::from_black_alpha(64);
pub const SHADE_OUT: Color32 = Color32::from_black_alpha(136);
pub const SHADE_SHEET: Color32 = Color32::from_black_alpha(170);
pub const THIRDS: Color32 = Color32::from_rgba_premultiplied(150, 150, 150, 150);
/// The clock icon's sign while recording.
pub const RECORDING: Color32 = Color32::from_rgb(0xE0, 0x35, 0x2B);
/// The window's Close under the pointer.
pub const DANGER: Color32 = Color32::from_rgb(0xB0, 0x2E, 0x26);
/// Behind the signs that have no box: white words stay 4.5:1 over a white picture.
pub const BACKING: Color32 = Color32::from_black_alpha(175);

// The one table of sizes: type, then the space between things, then corner radii.
pub const SMALL: f32 = 13.0;
pub const NOTE: f32 = 14.0;
pub const BODY: f32 = 14.0;
pub const LEAD: f32 = 15.0;
pub const HEAD: f32 = 16.0;
/// The first letter standing in for a missing picture.
pub const LETTER: f32 = 24.0;
/// A panel's title, a sheet's, the countdown.
pub const TITLE: f32 = 26.0;
pub const SHEET: f32 = 28.0;
pub const COUNT: f32 = 84.0;

pub const GAP_XS: f32 = 4.0;
pub const GAP_S: f32 = 6.0;
pub const GAP_M: f32 = 8.0;
pub const GAP_L: f32 = 12.0;

// Inside a sheet: its sides (and those of a sheet of cards), the middle of its title, where
// what is under the title starts, the foot's buttons from the bottom, and lines of small print.
pub const SHEET_PAD: f32 = 28.0;
pub const SHEET_EDGE: f32 = 24.0;
pub const SHEET_HEAD: f32 = 40.0;
pub const SHEET_BODY: f32 = 76.0;
pub const SHEET_FOOT: f32 = 60.0;
pub const SHEET_LINE: f32 = 20.0;
pub const SHEET_BUTTON: Vec2 = vec2(100.0, 40.0);
pub const SHEET_WIDE_BUTTON: Vec2 = vec2(140.0, 40.0);
/// How large each sheet is; a height that is missing comes from its words.
pub const HELP_WIDTH: f32 = 860.0;
pub const INSTALL_WIDTH: f32 = 520.0;
pub const STEPS_SHEET: Vec2 = vec2(520.0, 376.0);
pub const QUESTION_SHEET: Vec2 = vec2(760.0, 396.0);
pub const STATUS_SHEET: Vec2 = vec2(560.0, 440.0);
pub const ABOUT_SHEET: Vec2 = vec2(520.0, 412.0);
pub const UPDATE_BUTTON: Vec2 = vec2(180.0, 40.0);
/// The title's middle on the sheets that open the program.
pub const SHEET_HEAD_LOW: f32 = 42.0;
/// In the help: the columns' first line, the causes', a cause's step under its name, and the
/// last note from the bottom.
pub const STEPS_TOP: f32 = SHEET_BODY + 34.0;
pub const CAUSES_TOP: f32 = SHEET_BODY + GAP_S;
pub const CAUSE_STEP: f32 = 19.0;
pub const NOTES_FOOT: f32 = 32.0;
/// The steps in one app, under its chips; and a chip's room beside its name.
pub const APP_STEPS_TOP: f32 = SHEET_BODY + 60.0;
pub const CHIP_PAD: f32 = 28.0;
/// Status: the numbers under the plain words, and the line above the foot.
pub const SHEET_NUMBERS: f32 = 22.0;
pub const SHEET_RULE: f32 = 34.0;
/// The install question: under its words, its three buttons, the line between the two
/// choices, the second row, the note beside it.
pub const INSTALL_FOOT: f32 = 130.0;
pub const INSTALL_BUTTON: f32 = 180.0;
pub const NOT_NOW_BUTTON: f32 = 110.0;
pub const OTHER_BUTTON: f32 = 230.0;
pub const INSTALL_RULE: f32 = 62.0;
pub const INSTALL_OTHER: f32 = 72.0;
pub const NOTE_BESIDE: f32 = 14.0;
/// The first question's two buttons at the right.
pub const ANSWER_BUTTON: f32 = 130.0;
/// Rows of causes, of status, and the status names' column.
pub const SHEET_CAUSE: f32 = 46.0;
pub const SHEET_ROW: f32 = 54.0;
pub const SHEET_NAMES: f32 = 140.0;
/// The help's columns: from one to the next, and how wide their words are.
pub const SHEET_COLUMN: f32 = 206.0;
pub const SHEET_WORDS: f32 = 188.0;
/// A card of the first question, its picture, and its two lines of words.
pub const CARD: Vec2 = vec2(172.0, 184.0);
pub const CARD_ART: Vec2 = vec2(148.0, 100.0);
pub const CARD_NAME: f32 = 134.0;
pub const CARD_ABOUT: f32 = 160.0;

// Corner radii: a bar, a tick box, a tag, a control, a card, a panel.
pub const R_BAR: u8 = 2;
pub const R_TICK: u8 = 4;
pub const R_SMALL: u8 = 6;
pub const R: u8 = 9;
pub const R_CARD: u8 = 12;
pub const R_PANEL: u8 = 16;
// Heights of things to press.
pub const HIT: f32 = 36.0;
pub const HIT_BIG: f32 = 44.0;

/// What a control is going through. Every control takes its colours from [`face`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Rest,
    Hover,
    Pressed,
    Disabled,
}

pub fn state(r: &Response) -> State {
    if !r.enabled() {
        State::Disabled
    } else if r.is_pointer_button_down_on() {
        State::Pressed
    } else if r.hovered() {
        State::Hover
    } else {
        State::Rest
    }
}

/// Fill, edge and words.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub fill: Color32,
    pub line: Color32,
    pub ink: Color32,
}

/// The one table of state colours. `rest` is what a plain control lies on.
pub fn face(state: State, amber: bool, rest: Color32) -> Face {
    let f = |fill, line, ink| Face { fill, line, ink };
    match (amber, state) {
        (true, State::Rest) => f(AMBER, AMBER, NIGHT),
        (true, State::Hover) => f(AMBER_HOVER, AMBER_HOVER, NIGHT),
        (true, State::Pressed) => f(AMBER_PRESSED, INK, NIGHT),
        (true, State::Disabled) => f(AMBER_OFF, AMBER_OFF, NIGHT),
        (false, State::Rest) => f(rest, CONTROL, INK),
        (false, State::Hover) => f(TRACK, MUTED, INK),
        (false, State::Pressed) => f(CONTROL, INK, INK),
        // A faint edge and quieter words. A sign on the picture keeps a solid backing.
        (false, State::Disabled) if rest == BACKING => f(NIGHT, LINE, MUTED),
        (false, State::Disabled) => f(rest, LINE, MUTED),
    }
}

/// The same table by what a button is. Chosen is an amber edge and light words: a filled
/// amber is kept for the one main action of a view and for the camera's state.
pub fn look_face(state: State, look: Look, rest: Color32) -> Face {
    let mut f = face(state, look == Look::Amber, rest);
    if look == Look::Chosen {
        if state == State::Rest {
            f.fill = TRACK;
        }
        f.line = if state == State::Disabled {
            AMBER_OFF
        } else {
            AMBER
        };
    }
    f
}

/// A bare sign with no box of its own: an eye, a star.
pub fn sign(state: State) -> Color32 {
    match state {
        State::Rest => MUTED,
        State::Hover => INK,
        State::Pressed => AMBER,
        State::Disabled => CONTROL,
    }
}

/// A slider's knob.
pub fn knob(state: State) -> Color32 {
    match state {
        State::Rest => INK,
        State::Hover => AMBER_HOVER,
        State::Pressed => AMBER,
        State::Disabled => CONTROL,
    }
}

/// The edge of a picture in a list while it is pointed at or held down.
pub fn cell_ring(state: State) -> Stroke {
    match state {
        State::Pressed => Stroke::new(3.0, INK),
        State::Disabled => Stroke::new(1.0, LINE),
        State::Rest | State::Hover => Stroke::new(3.0, AMBER),
    }
}

/// The box of a control. Returns the colour of its words.
pub fn surface(p: &Painter, rect: Rect, radius: u8, face: Face) -> Color32 {
    fill(p, rect, radius, face.fill);
    outline(p, rect, radius, 1.0, face.line);
    face.ink
}

pub fn panel_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(0x13, 0x10, 0x0E, 0xF3)
}

/// Room for focus rings at the edges of a list that scrolls.
pub fn scroll_margin() -> egui::Margin {
    egui::Margin::symmetric(GAP_XS as i8, 2)
}

/// The bar beside a long list: always in sight, ten points wide.
pub fn list_scroll() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        bar_width: 10.0,
        handle_min_length: 36.0,
        foreground_color: true,
        ..egui::style::ScrollStyle::solid()
    }
}

/// Inside a row of small links.
pub fn tag_margin() -> egui::Margin {
    egui::Margin::symmetric(GAP_M as i8, 3)
}

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// Windows' own face, for signs ours does not have.
fn segoe() -> Option<Vec<u8>> {
    let fonts = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    std::fs::read(fonts.join("segoeui.ttf")).ok()
}

/// NJ-Font (SIL Open Font License, `assets/fonts/OFL.txt`), built into the program: NJ Sans for
/// the interface, NJ Serif Display for titles.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    let mut last = Vec::new();
    if let Some(bytes) = segoe() {
        let data = FontData::from_owned(bytes);
        fonts.font_data.insert("Segoe UI".into(), data.into());
        last.push("Segoe UI".to_owned());
    }
    for (family, name, bytes) in [
        (
            FontFamily::Proportional,
            "NJ Sans",
            &include_bytes!("../../../assets/fonts/NJSans-Regular.ttf")[..],
        ),
        (
            FontFamily::Name("bold".into()),
            "NJ Sans Bold",
            nj_camera_render::FONT_BOLD,
        ),
        (
            FontFamily::Name("display".into()),
            "NJ Serif Display Bold",
            &include_bytes!("../../../assets/fonts/NJSerifDisplay-Bold.ttf")[..],
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        let chain: Vec<String> = [name.to_owned()].into_iter().chain(last.clone()).collect();
        if family == FontFamily::Proportional {
            fonts.families.insert(FontFamily::Monospace, chain.clone());
        }
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);
}

/// Dresses the parts egui draws itself: text fields, selection and scroll bars.
pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(GAP_M, GAP_M);
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        // A panel with more below says so without the pointer on it.
        style.spacing.scroll.dormant_handle_opacity = 0.6;
        let v = &mut style.visuals;
        v.override_text_color = Some(INK);
        v.extreme_bg_color = SURFACE;
        v.selection.bg_fill = TEAL;
        v.selection.stroke = Stroke::new(2.0, AMBER);
        v.text_cursor.stroke = Stroke::new(2.0, AMBER);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.bg_fill = CONTROL;
            w.weak_bg_fill = SURFACE;
            w.bg_stroke = Stroke::new(1.0, CONTROL);
            w.fg_stroke = Stroke::new(1.0, MUTED);
            w.corner_radius = CornerRadius::same(R);
        }
        style.interaction.selectable_labels = false;
    });
}

pub fn text(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    s: impl ToString,
    font: FontId,
    color: Color32,
) -> Rect {
    let s = s.to_string();
    // Two lines on a button are centred one by one.
    if align == Align2::CENTER_CENTER
        && let Some((first, second)) = s.split_once('\n')
    {
        let half = vec2(0.0, font.size * 0.6);
        return painter
            .text(pos - half, align, first, font.clone(), color)
            .union(painter.text(pos + half, align, second, font, color));
    }
    painter.text(pos, align, s, font, color)
}

pub fn text_width(ui: &Ui, s: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(s.to_owned(), font, INK)
        .size()
        .x
}

pub fn fill(painter: &Painter, rect: Rect, radius: u8, fill: Color32) {
    painter.rect_filled(rect, radius, fill);
}

/// A card: the tray's, and the first question's.
pub fn card(p: &Painter, rect: Rect, r: &Response, chosen: bool) {
    let state = state(r);
    let mut face = face(state, false, SURFACE);
    if state == State::Rest {
        face.line = LINE;
    }
    surface(p, rect, R_CARD, face);
    if chosen {
        outline(p, rect, R_CARD, 2.0, AMBER);
    }
}

/// What a control holds besides its name: "Strength 100, on".
pub fn detail(ui: &Ui, id: Id, words: &str) {
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_value(words.to_owned()));
}

pub fn outline(painter: &Painter, rect: Rect, radius: u8, width: f32, color: Color32) {
    painter.rect_stroke(rect, radius, Stroke::new(width, color), StrokeKind::Inside);
}

pub fn focus_ring(painter: &Painter, response: &Response, radius: u8) {
    if response.has_focus() {
        painter.rect_stroke(
            response.rect.expand(3.0),
            radius + 3,
            Stroke::new(2.0, AMBER),
            StrokeKind::Outside,
        );
    }
}

/// Tells a screen reader that this is a button, what it is called and whether it works.
pub fn named(response: &Response, name: &str) {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
}

/// The same for a button that stays down: whether it is on.
pub fn switched(response: &Response, on: bool, name: &str) {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
}

/// Words painted on the window that a screen reader should be able to read.
pub fn says(ui: &Ui, rect: Rect, id: Id, words: &str) {
    ui.interact(rect, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Plain,
    /// The one main action of a view, or the camera's state.
    Amber,
    /// Chosen or on.
    Chosen,
}

/// A button in a given place.
pub fn button_at(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    font: FontId,
    look: Look,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    named(&response, name);
    let p = ui.painter();
    let face = look_face(state(&response), look, panel_fill());
    let ink = surface(p, rect, R, face);
    if look == Look::Chosen {
        outline(p, rect, R, 2.0, face.line);
    }
    text(p, rect.center(), Align2::CENTER_CENTER, name, font, ink);
    focus_ring(p, &response, R);
    response
}

fn flowing(ui: &mut Ui, name: &str, on: bool) -> Response {
    let font = if on { bold(BODY) } else { sans(BODY) };
    let width = text_width(ui, name, font.clone()) + 27.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, HIT), Sense::hover());
    let id = ui.scope_id().with(("chip", name));
    let look = if on { Look::Chosen } else { Look::Plain };
    let response = button_at(ui, rect, id, name, font, look);
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response
}

/// A button that sizes itself to its words, for use in a flowing row.
pub fn chip(ui: &mut Ui, name: &str) -> Response {
    flowing(ui, name, false)
}

/// A chip that is on or off, or the chosen one of its row.
pub fn toggle(ui: &mut Ui, name: &str, on: bool) -> Response {
    let response = flowing(ui, name, on);
    switched(&response, on, name);
    response
}

/// Makes `r` a slider to a screen reader: its name, value and range, and takes what it asks.
pub fn range(
    ui: &Ui,
    r: &Response,
    name: &str,
    value: &mut f64,
    (min, max): (f32, f32),
    step: f32,
) {
    let (min, max, step) = (f64::from(min), f64::from(max), f64::from(step));
    let id = r.id;
    ui.input(|i| {
        for request in i.accesskit_action_requests(id, Action::Increment) {
            let _ = request;
            *value = (*value + step).min(max);
        }
        for request in i.accesskit_action_requests(id, Action::Decrement) {
            let _ = request;
            *value = (*value - step).max(min);
        }
        for request in i.accesskit_action_requests(id, Action::SetValue) {
            if let Some(ActionData::NumericValue(v)) = request.data {
                *value = v.clamp(min, max);
            }
        }
    });
    let (now, enabled) = (*value, r.enabled());
    r.widget_info(|| WidgetInfo::slider(enabled, now, name));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_min_numeric_value(min);
        node.set_max_numeric_value(max);
        node.set_numeric_value_step(step);
        for action in [Action::SetValue, Action::Increment, Action::Decrement] {
            node.add_action(action);
        }
    });
}

/// Drag, click, or use the arrow keys. Returns true when the value changed.
pub fn slider(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    name: &str,
    value: &mut f32,
    (min, max): (f32, f32),
    step: f32,
) -> bool {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let before = *value;
    let mut asked = f64::from(*value);
    range(ui, &response, name, &mut asked, (min, max), step);
    if asked != f64::from(*value) {
        *value = asked as f32;
    }
    let track = rect.shrink2(vec2(8.0, 0.0));
    if (response.dragged() || response.clicked())
        && let Some(p) = response.interact_pointer_pos()
    {
        let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
        *value = min + t * (max - min);
        response.request_focus();
    }
    if response.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        let presses = ui.input(|i| {
            i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32
        });
        *value = (*value + presses * step).clamp(min, max);
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let p = ui.painter();
    let line = Rect::from_center_size(rect.center(), vec2(track.width(), 4.0));
    fill(p, line, 2, TRACK);
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let at = pos2(track.left() + t * track.width(), rect.center().y);
    let state = state(&response);
    p.circle_filled(at, 8.0, knob(state));
    if response.has_focus() {
        p.circle_stroke(at, 11.0, Stroke::new(2.0, AMBER));
    }
    // Told again after what the mouse and keys changed.
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::slider(enabled, f64::from(*value), name));
    *value != before
}

/// A boxed number that is taken over when the field is left or Enter is pressed.
pub fn number_field(ui: &mut Ui, id: Id, name: &str, current: u32, width: f32) -> Option<u32> {
    let focused = ui.memory(|m| m.has_focus(id));
    let mut buffer = ui
        .data(|d| d.get_temp::<String>(id))
        .filter(|_| focused)
        .unwrap_or_else(|| current.to_string());
    let response = text_box(ui, vec2(width, 36.0), id, name, &mut buffer, "");
    let done = response.lost_focus();
    ui.data_mut(|d| d.insert_temp(id, buffer.clone()));
    buffer
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|v| done && *v != current && *v > 0)
}

/// A list that goes on below fades at its foot, so that a row is not just cut through.
pub fn more_below(p: &Painter, area: Rect, content_foot: f32) {
    if content_foot <= area.bottom() + 1.0 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    let top = area.bottom() - 32.0;
    for (at, color) in [
        (pos2(area.left(), top), Color32::TRANSPARENT),
        (pos2(area.right(), top), Color32::TRANSPARENT),
        (area.right_bottom(), panel_fill()),
        (area.left_bottom(), panel_fill()),
    ] {
        mesh.colored_vertex(at, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(mesh);
}

/// Whether the first letter that has a direction is Arabic or Hebrew.
fn right_to_left(words: &str) -> bool {
    words
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FEFF}'))
}

pub fn text_box(
    ui: &mut Ui,
    size: Vec2,
    id: Id,
    name: &str,
    buffer: &mut String,
    hint: &str,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    // The box is painted once the field has said what it is going through.
    let back = ui.painter().add(egui::Shape::Noop);
    let inner = Rect::from_center_size(rect.center(), vec2(rect.width() - 24.0, 20.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    // Words that read from the right start at the right.
    let side = if right_to_left(buffer) {
        egui::Align::Max
    } else {
        egui::Align::Min
    };
    let response = child.add_sized(
        inner.size(),
        egui::TextEdit::singleline(buffer)
            .id(id)
            .align(egui::Align2([side, egui::Align::Center]))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(sans(BODY))
            .hint_text(egui::RichText::new(hint).color(MUTED).font(sans(BODY))),
    );
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, enabled, name));
    let face = face(state(&response), false, SURFACE);
    // A field being typed in keeps its quiet fill.
    let filled = if response.has_focus() {
        SURFACE
    } else {
        face.fill
    };
    ui.painter().set(
        back,
        egui::epaint::RectShape::new(
            rect,
            R,
            filled,
            Stroke::new(1.0, face.line),
            StrokeKind::Inside,
        ),
    );
    if response.has_focus() {
        outline(ui.painter(), rect, R, 2.0, AMBER);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(top: Color32, under: Color32) -> Color32 {
        // Colours are kept already multiplied by how solid they are.
        let rest = 1.0 - f32::from(top.a()) / 255.0;
        let mix = |t: u8, u: u8| (f32::from(t) + f32::from(u) * rest).round() as u8;
        Color32::from_rgb(
            mix(top.r(), under.r()),
            mix(top.g(), under.g()),
            mix(top.b(), under.b()),
        )
    }

    fn light(c: Color32) -> f32 {
        let part = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (light(a) + 0.05, light(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn words_can_be_read_in_every_state_on_any_picture() {
        let states = [State::Rest, State::Hover, State::Pressed, State::Disabled];
        for rest in [panel_fill(), SURFACE, NIGHT, BACKING] {
            for state in states {
                for look in [Look::Plain, Look::Amber, Look::Chosen] {
                    let face = look_face(state, look, rest);
                    for picture in [Color32::BLACK, Color32::WHITE] {
                        // A see-through box lies on what the window is made of, or, for the
                        // signs of the top row, on the picture itself.
                        let below = if rest == BACKING {
                            over(BACKING, picture)
                        } else {
                            over(panel_fill(), picture)
                        };
                        let got = contrast(face.ink, over(face.fill, below));
                        assert!(got >= 4.5, "{state:?} {look:?}: {got}");
                    }
                }
            }
        }
        assert!(contrast(INK, DANGER) >= 4.5);
        for words in [INK, MUTED] {
            for back in [NIGHT, SURFACE, TRACK] {
                assert!(contrast(words, back) >= 4.5);
            }
        }
    }

    #[test]
    fn sheets_take_their_positions_from_the_table() {
        let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
        for (file, names) in [
            (
                "start.rs",
                &[
                    "trouble(",
                    "question(",
                    "question_in(",
                    "help_sheet(",
                    "help_in(",
                    "steps_sheet(",
                    "steps_in(",
                ][..],
            ),
            ("status.rs", &["status_sheet(", "status_in("]),
            ("air.rs", &["install_question("]),
        ] {
            let text = std::fs::read_to_string(ui.join(file)).unwrap();
            for name in names {
                let from = text.find(&format!("fn {name}")).expect(name);
                let (mut depth, mut body) = (0, String::new());
                for c in text[from..].chars() {
                    body.push(c);
                    match c {
                        '{' => depth += 1,
                        '}' if depth == 1 => break,
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                let numbers = body.split(|c: char| !(c.is_ascii_digit() || c == '.'));
                // A leading point is a tuple's field, not a number.
                for n in numbers.filter(|n| n.contains('.') && !n.starts_with('.')) {
                    let Ok(v) = n.parse::<f32>() else { continue };
                    // A half, a middle, a hairline.
                    assert!([0.0, 0.5, 1.0, 2.0].contains(&v), "{n} in {name} of {file}");
                }
            }
        }
    }

    #[test]
    fn no_file_of_the_interface_makes_its_own_colours_or_type_sizes() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files: Vec<PathBuf> = std::fs::read_dir(src.join("ui"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| !p.ends_with("theme.rs") && !p.ends_with("tests.rs"))
            .collect();
        files.push(src.join("corner.rs"));
        assert!(files.len() > 12);
        for path in files {
            let text = std::fs::read_to_string(&path).unwrap();
            for made in [
                "from_rgb",
                "from_black",
                "from_white",
                "from_gray",
                "from_hex",
                "hex_color",
                "Color32::WHITE",
                "Color32::BLACK",
            ] {
                assert!(!text.contains(made), "{made} in {}", path.display());
            }
            for sized in ["sans(", "bold(", "display("] {
                for (at, _) in text.match_indices(sized) {
                    let next = text[at + sized.len()..].chars().next();
                    assert!(
                        !next.is_some_and(|c| c.is_ascii_digit()),
                        "a type size written in place in {}",
                        path.display()
                    );
                }
            }
        }
    }
}
