//! Words drawn by Windows, which joins Arabic letters and runs them right to left by itself.

use open_camera_effect_core::pack2::Anchor;

/// Words ready to lay on a picture: premultiplied RGBA.
pub struct Words {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The bold of NJ Sans, built into the program (SIL Open Font License, `assets/fonts/OFL.txt`).
pub const BOLD: &[u8] = include_bytes!("../../../assets/fonts/NJSans-Bold.ttf");

/// The family name to ask Windows for. The font is given to this program alone.
#[cfg(windows)]
pub fn face() -> &'static str {
    use windows_sys::Win32::Graphics::Gdi::AddFontMemResourceEx;
    static FACE: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    FACE.get_or_init(|| {
        let mut count = 0_u32;
        // SAFETY: the bytes live as long as the program; Windows copies them and frees its copy
        // when the program ends.
        let added = unsafe {
            AddFontMemResourceEx(
                BOLD.as_ptr().cast(),
                BOLD.len() as u32,
                std::ptr::null(),
                // Written by Windows, whatever the binding says.
                (&raw mut count).cast_const(),
            )
        };
        if !added.is_null() && count > 0 {
            "NJ Sans"
        } else {
            "Segoe UI"
        }
    })
}

/// A line reads right to left when its first letter is Hebrew or Arabic.
fn right_to_left(line: &str) -> bool {
    line.chars().find(|c| c.is_alphabetic()).is_some_and(
        |c| matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'),
    )
}

/// How white each pixel of the words is, one byte a pixel: the lines `px` high, aligned as
/// `align` says (-1 left, 0 middle, 1 right) in a box as wide as the longest line.
#[cfg(windows)]
fn coverage(lines: &[&str], px: i32, align: i32) -> Option<(Vec<u8>, i32, i32)> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{RECT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::*;

    let face: Vec<u16> = face().encode_utf16().chain([0]).collect();
    let mut wide: Vec<Vec<u16>> = lines.iter().map(|l| l.encode_utf16().collect()).collect();
    // SAFETY: every object is made here, used while selected into our own memory DC and
    // deleted before returning; `bits` is `width * height` pixels of 4 bytes, as asked for.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let font = CreateFontW(
            -px,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            OUT_DEFAULT_PRECIS.into(),
            CLIP_DEFAULT_PRECIS.into(),
            ANTIALIASED_QUALITY.into(),
            0,
            face.as_ptr(),
        );
        let before = SelectObject(dc, font);
        let (mut width, mut line_height) = (0, 0);
        for line in &wide {
            let mut extent = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, line.as_ptr(), line.len() as i32, &mut extent);
            width = width.max(extent.cx);
            let mut metrics: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(dc, &mut metrics);
            line_height = metrics.tmHeight;
        }
        let height = line_height * wide.len() as i32;
        let mut result = None;
        if width > 0 && height > 0 && width < 16_384 {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bitmap.is_null() && !bits.is_null() {
                let old = SelectObject(dc, bitmap);
                SetTextColor(dc, 0x00FF_FFFF);
                SetBkMode(dc, TRANSPARENT as i32);
                for (row, (line, text)) in wide.iter_mut().zip(lines).enumerate() {
                    let top = row as i32 * line_height;
                    let mut rect = RECT {
                        left: 0,
                        top,
                        right: width,
                        bottom: top + line_height,
                    };
                    let side = match align {
                        -1 => DT_LEFT,
                        1 => DT_RIGHT,
                        _ => DT_CENTER,
                    };
                    let reading = if right_to_left(text) {
                        DT_RTLREADING
                    } else {
                        0
                    };
                    if !line.is_empty() {
                        DrawTextW(
                            dc,
                            line.as_ptr(),
                            line.len() as i32,
                            &mut rect,
                            side | reading | DT_NOPREFIX | DT_SINGLELINE | DT_NOCLIP,
                        );
                    }
                }
                GdiFlush();
                let drawn =
                    std::slice::from_raw_parts(bits.cast::<u8>(), (width * height * 4) as usize);
                let white = drawn.as_chunks::<4>().0.iter().map(|p| p[1]).collect();
                result = Some((white, width, height));
                SelectObject(dc, old);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
        }
        SelectObject(dc, before);
        DeleteObject(font);
        DeleteDC(dc);
        result
    }
}

#[cfg(not(windows))]
fn coverage(_: &[&str], _: i32, _: i32) -> Option<(Vec<u8>, i32, i32)> {
    None
}

/// The words with their plate, no wider than `most`. `px` is the height of one line.
/// `None` when there is nothing to show.
pub fn words(
    text: &str,
    px: u32,
    most: u32,
    anchor: Anchor,
    color: [f32; 3],
    plate: [f32; 4],
) -> Option<Words> {
    if text.trim().is_empty() {
        return None;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let align = match anchor {
        Anchor::Left | Anchor::TopLeft | Anchor::BottomLeft => -1,
        Anchor::Right | Anchor::TopRight | Anchor::BottomRight => 1,
        _ => 0,
    };
    let mut px = px.clamp(6, 512) as i32;
    let mut drawn = coverage(&lines, px, align)?;
    let pad = |px: i32| [(px * 2 / 5).max(2), (px / 6).max(1)];
    let room = most as i32 - 2 * pad(px)[0];
    // A narrow picture: smaller words rather than cut ones.
    if drawn.1 > room && room > 0 {
        px = (px * room / drawn.1).max(6);
        drawn = coverage(&lines, px, align)?;
    }
    let (white, w, h) = drawn;
    let [px_, py] = pad(px);
    let (width, height) = (w + 2 * px_, h + 2 * py);
    let radius = px as f32 * 0.25;
    let [pr, pg, pb, pa] = plate.map(|v| v / 255.0);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (tx, ty) = (x - px_, y - py);
            let ink = if (0..w).contains(&tx) && (0..h).contains(&ty) {
                f32::from(white[(ty * w + tx) as usize]) / 255.0
            } else {
                0.0
            };
            // Rounded corners: how far outside the corner's circle this pixel is.
            let dx = (radius - (x as f32 + 0.5)).max((x as f32 + 0.5) - (width as f32 - radius));
            let dy = (radius - (y as f32 + 0.5)).max((y as f32 + 0.5) - (height as f32 - radius));
            let out = dx.max(0.0).hypot(dy.max(0.0));
            let cover = pa * (radius + 0.5 - out).clamp(0.0, 1.0);
            let under = cover * (1.0 - ink);
            for (c, p) in color.into_iter().zip([pr, pg, pb]) {
                rgba.push(((c / 255.0 * ink + p * under) * 255.0 + 0.5) as u8);
            }
            rgba.push(((ink + under) * 255.0 + 0.5) as u8);
        }
    }
    Some(Words {
        rgba,
        width: width as u32,
        height: height as u32,
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// The words as one row of "has ink" per column.
    fn columns(text: &str) -> (i32, Vec<i32>) {
        let (white, w, h) = coverage(&[text], 64, -1).unwrap();
        let tall = (0..w)
            .map(|x| (0..h).filter(|y| white[(y * w + x) as usize] > 100).count() as i32)
            .collect();
        (w, tall)
    }

    #[test]
    fn arabic_letters_are_joined() {
        // Three behs written together take less room than three standing alone, which a
        // zero width non joiner between them forces.
        let joined = columns("ببب").0;
        let apart = columns("ب\u{200c}ب\u{200c}ب").0;
        assert!(joined < apart * 3 / 4, "{joined} against {apart}");
    }

    #[test]
    fn arabic_runs_right_to_left() {
        // An alef (tall) typed first, then low letters: it must end up on the right.
        let (w, tall) = columns("ا ـــــــ");
        let tallest =
            |range: std::ops::Range<i32>| range.map(|x| tall[x as usize]).max().unwrap_or(0);
        assert!(
            tallest(w / 2..w) > 2 * tallest(0..w / 2),
            "the first letter is on the right"
        );
    }

    #[test]
    fn a_plate_is_behind_and_nothing_shows_nothing() {
        assert!(words("  ", 40, 500, Anchor::Center, [255.0; 3], [0.0; 4]).is_none());
        let tag = words(
            "Back soon\nنرجع",
            40,
            600,
            Anchor::Center,
            [255.0; 3],
            [0.0, 0.0, 0.0, 128.0],
        )
        .unwrap();
        assert!(tag.height > 80 && tag.width <= 600);
        // The middle of the left edge is bare plate.
        let at = ((tag.height / 2 * tag.width + 3) * 4) as usize;
        assert_eq!(tag.rgba[at + 3], 128);
        // Squeezed into a narrow picture rather than cut.
        let narrow = words(
            &"w".repeat(40),
            60,
            300,
            Anchor::Center,
            [255.0; 3],
            [0.0; 4],
        );
        assert!(narrow.unwrap().width <= 310);
    }
}
