//! The calm picture others get while the person is hidden or the webcam stopped: the one the
//! camera itself shows when the program is not running, with words under the ring.

#[cfg(windows)]
use open_camera_render::text_face as face;
use vcam_source::convert;

const WORDS: &str = "Open Camera is paused";

/// `width` and `height` are even, as every camera format is.
pub fn rgba(width: u32, height: u32) -> Vec<u8> {
    let mut out = plain(width, height);
    #[cfg(windows)]
    words(&mut out, width, height);
    out
}

/// The same for this window.
pub fn image(width: u32, height: u32) -> eframe::egui::ColorImage {
    let size = [width as usize, height as usize];
    eframe::egui::ColorImage::from_rgba_unmultiplied(size, &rgba(width, height))
}

fn plain(width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut nv12 = vec![0; w * h * 3 / 2];
    convert::still(w, h, &mut nv12);
    let mut out = vec![0; w * h * 4];
    convert::nv12_to_bgra(&nv12, w, h, &mut out, w * 4);
    for p in out.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    out
}

/// Windows writes the words white on black; how white each pixel is mixes in the ink.
#[cfg(windows)]
fn words(out: &mut [u8], width: u32, height: u32) {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::*;

    // The ring's radius is a sixth; the words sit under it, centred, so that a program that
    // cuts the picture to its own shape keeps them.
    let short = width.min(height) as i32;
    let mut size = short / 16;
    if size < 10 {
        return;
    }
    let text: Vec<u16> = WORDS.encode_utf16().collect();
    let face: Vec<u16> = face().encode_utf16().chain([0]).collect();
    // SAFETY: every object is made here, used while selected into our own memory DC and
    // deleted before returning; `bits` is `width * height` pixels of 4 bytes, as asked for.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return;
        }
        let font = |size: i32| {
            CreateFontW(
                -size,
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
            )
        };
        let mut chosen = font(size);
        let before = SelectObject(dc, chosen);
        let mut extent = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut extent);
        // A narrow picture: smaller words rather than cut ones.
        let room = short - 16;
        if extent.cx > room {
            size = size * room / extent.cx;
            let smaller = font(size);
            SelectObject(dc, smaller);
            DeleteObject(chosen);
            chosen = smaller;
            GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut extent);
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = extent.cx;
        info.bmiHeader.biHeight = -extent.cy;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let left = (width as i32 - extent.cx) / 2;
        let top = height as i32 / 2 + short / 6 + size;
        if !bitmap.is_null() && !bits.is_null() && left >= 0 && top + extent.cy <= height as i32 {
            let old = SelectObject(dc, bitmap);
            SetTextColor(dc, 0x00FF_FFFF);
            SetBkMode(dc, TRANSPARENT as i32);
            TextOutW(dc, 0, 0, text.as_ptr(), text.len() as i32);
            GdiFlush();
            let drawn =
                std::slice::from_raw_parts(bits.cast::<u8>(), (extent.cx * extent.cy * 4) as usize);
            for (i, px) in drawn.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as i32 % extent.cx, i as i32 / extent.cx);
                let at = ((top + y) * width as i32 + left + x) as usize * 4;
                let white = u32::from(px[1]);
                for (c, ink) in [0xF3, 0xEE, 0xE7].into_iter().enumerate() {
                    let under = u32::from(out[at + c]);
                    out[at + c] = ((under * (255 - white) + ink * white) / 255) as u8;
                }
            }
            SelectObject(dc, old);
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        SelectObject(dc, before);
        DeleteObject(chosen);
        DeleteDC(dc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_still_says_it_is_paused_in_words_under_the_ring() {
        for (w, h) in [(1280, 720), (720, 1280), (640, 480), (2560, 1440)] {
            let (with, without) = (rgba(w, h), plain(w, h));
            let rows: Vec<usize> = with
                .chunks_exact(w as usize * 4)
                .zip(without.chunks_exact(w as usize * 4))
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(y, _)| y)
                .collect();
            assert!(rows.len() >= 10, "{w}x{h}: {}", rows.len());
            let ring = h as usize / 2 + w.min(h) as usize / 6;
            assert!(rows[0] > ring, "{w}x{h}: under the ring");
            // Inside the square middle that every crop keeps.
            assert!(rows[rows.len() - 1] < (h + w.min(h)) as usize / 2);
        }
        assert_eq!(rgba(64, 64), plain(64, 64), "too small to read");
    }
}
