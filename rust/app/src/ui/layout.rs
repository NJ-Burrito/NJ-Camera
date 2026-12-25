//! Where everything goes for a window size. No drawing, so it can be tested.

use eframe::egui::{Rect, pos2, vec2};

pub const TRAY: f32 = 112.0;
/// The window's own bar: its name, what it does now, and its buttons.
pub const BAR: f32 = 52.0;
pub const FRAME_PANEL: f32 = 372.0;
pub const PICTURE_PANEL: f32 = 360.0;
/// The picker never covers more of the picture than this.
pub const PICKER_SHARE: f32 = 0.605;

pub struct Layout {
    pub bar: Rect,
    pub area: Rect,
    pub tray: Rect,
    /// Narrow windows get smaller cards for the effects.
    pub compact: bool,
    /// The circle round the mark: amber while others see the person.
    pub mark: Rect,
    pub frame_card: Rect,
    pub picture_card: Rect,
    pub sources_card: Rect,
    pub divider: f32,
    pub strip: Rect,
    /// "Clear all", beside what is worn.
    pub clear: Rect,
    pub add: Rect,
    pub signature: Rect,
}

pub fn layout(screen: Rect) -> Layout {
    let bar = Rect::from_min_size(screen.min, vec2(screen.width(), BAR));
    let area = Rect::from_min_max(
        bar.left_bottom(),
        pos2(screen.right(), (screen.bottom() - TRAY).max(bar.bottom())),
    );
    let tray = Rect::from_min_max(pos2(screen.left(), area.bottom()), screen.max);
    let compact = screen.width() < 1200.0;
    let at =
        |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(pos2(x, tray.top() + y), vec2(w, h));
    let (mark_w, card_w, gap) = if compact {
        (66.0, 72.0, 6.0)
    } else {
        (88.0, 84.0, 8.0)
    };
    let left = screen.left() + if compact { 6.0 } else { 10.0 };
    let mark = at(left, 56.0 - mark_w / 2.0, mark_w, mark_w);
    let card = |i: f32| at(mark.right() + gap + i * (card_w + gap), 12.0, card_w, 88.0);
    let (frame_card, picture_card, sources_card) = (card(0.0), card(1.0), card(2.0));
    let divider = sources_card.right() + 10.0;
    let (sig_w, add_w) = if compact { (68.0, 92.0) } else { (92.0, 120.0) };
    let signature = at(
        screen.right() - sig_w - 10.0,
        36.0,
        sig_w,
        sig_w * 518.0 / 1340.0,
    );
    let add = at(signature.left() - 12.0 - add_w, 12.0, add_w, 88.0);
    let clear_w = if compact { 48.0 } else { 60.0 };
    let clear = at(add.left() - 10.0 - clear_w, 12.0, clear_w, 88.0);
    let strip = Rect::from_min_max(
        pos2(divider + 10.0, tray.top() + 4.0),
        pos2(clear.left() - 8.0, tray.bottom() - 4.0),
    );
    Layout {
        bar,
        area,
        tray,
        compact,
        mark,
        frame_card,
        picture_card,
        sources_card,
        divider,
        strip,
        clear,
        add,
        signature,
    }
}

pub fn picker(area: Rect) -> Rect {
    let width = (area.width() - 44.0).min(1076.0);
    let height = (area.height() * PICKER_SHARE).floor();
    Rect::from_min_size(
        pos2(area.center().x - width / 2.0, area.bottom() - height),
        vec2(width, height),
    )
}

pub fn left_panel(area: Rect) -> Rect {
    Rect::from_min_max(
        area.min + vec2(22.0, 12.0),
        pos2(area.left() + 22.0 + FRAME_PANEL, area.bottom() - 12.0),
    )
}

pub fn right_panel(area: Rect) -> Rect {
    Rect::from_min_max(
        pos2(area.right() - 22.0 - PICTURE_PANEL, area.top() + 12.0),
        area.max - vec2(22.0, 12.0),
    )
}

/// Where the picture goes. When its shape is within a twentieth of the space's it fills the
/// space and the thin overhang is cut; otherwise all of it is shown. Never stretched.
pub fn place(aspect: f32, space: Rect) -> Rect {
    let ratio = aspect / (space.width() / space.height());
    if (ratio - 1.0).abs() > 0.05 {
        return fit(aspect, space);
    }
    let size = if ratio > 1.0 {
        vec2(space.height() * aspect, space.height())
    } else {
        vec2(space.width(), space.width() / aspect)
    };
    Rect::from_center_size(space.center(), size)
}

/// The largest place of this shape in the space, centred: nothing is stretched or cut.
pub fn fit(aspect: f32, space: Rect) -> Rect {
    let size = if space.width() / space.height() > aspect {
        vec2(space.height() * aspect, space.height())
    } else {
        vec2(space.width(), space.width() / aspect)
    };
    Rect::from_center_size(space.center(), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps_from_the_minimum_window_up() {
        for (w, h) in [(960.0, 600.0), (1280.0, 800.0), (1920.0, 1080.0)] {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            let l = layout(screen);
            let row = [
                l.mark,
                l.frame_card,
                l.picture_card,
                l.sources_card,
                l.strip,
                l.clear,
                l.add,
                l.signature,
            ];
            for pair in row.windows(2) {
                assert!(pair[0].right() <= pair[1].left(), "{w}x{h} {pair:?}");
            }
            assert!(row.iter().all(|r| screen.contains_rect(*r)));
            assert!(l.strip.width() >= 3.0 * 112.0, "{w}: {}", l.strip.width());
            let p = picker(l.area);
            assert!(p.height() <= l.area.height() * PICKER_SHARE && l.area.contains_rect(p));
            assert!(l.area.contains_rect(left_panel(l.area)));
            assert!(l.area.contains_rect(right_panel(l.area)));
        }
    }

    #[test]
    fn fitting_never_stretches() {
        let space = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 688.0));
        let wide = place(16.0 / 9.0, space);
        assert!(wide.expand(0.01).contains_rect(space), "fills a near shape");
        assert!(space.contains_rect(place(9.0 / 16.0, space).shrink(0.01)));
        for aspect in [16.0 / 9.0, 9.0 / 16.0, 1.0, 21.0 / 9.0] {
            let r = place(aspect, space);
            assert!((r.width() / r.height() - aspect).abs() < 1e-3);
            let r = fit(aspect, space);
            assert!((r.width() / r.height() - aspect).abs() < 1e-3);
            assert!(space.expand(0.01).contains_rect(r));
        }
    }
}
