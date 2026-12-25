//! A whole screen as an input, copied with GDI: it needs nothing the program does not already
//! carry. What a program draws past the desktop (protected video) stays black, and the mouse
//! pointer is not in it.

#[cfg(windows)]
pub use windows_impl::{grab, list};

/// The largest side sent on: a 4K screen is made smaller, or each picture is 25 MB.
const LONGEST: i32 = 1920;

/// The size a screen is copied at, with even sides.
fn fitted(width: i32, height: i32) -> (i32, i32) {
    let longest = width.max(height).max(1);
    let side = |v: i32| (v * LONGEST.min(longest) / longest).max(2) & !1;
    (side(width), side(height))
}

#[cfg(windows)]
mod windows_impl {
    use open_camera_effect_core::RgbFrame;
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::core::BOOL;

    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the vector `monitors` passes in; the structure says its size.
        unsafe {
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0 {
                let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&info.szDevice[..end]);
                (*(found as *mut Vec<(String, RECT)>)).push((name, info.monitorInfo.rcMonitor));
            }
        }
        1
    }

    fn monitors() -> Vec<(String, RECT)> {
        let mut found: Vec<(String, RECT)> = Vec::new();
        // SAFETY: the callback only runs during this call, while `found` lives.
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(each),
                (&raw mut found) as LPARAM,
            );
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }

    /// The screens' device names.
    pub fn list() -> Vec<String> {
        monitors().into_iter().map(|m| m.0).collect()
    }

    /// One picture of the screen `name`.
    pub fn grab(name: &str) -> Result<RgbFrame, String> {
        let gone = || "that screen is not connected".to_string();
        let (_, at) = monitors()
            .into_iter()
            .find(|m| m.0 == name)
            .ok_or_else(gone)?;
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        let (w, h) = super::fitted(width, height);
        // SAFETY: every object made here is released here; the bitmap's bytes are read
        // within `w * h * 4`, before it is deleted.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Upside down in GDI's terms: the first row is the top one.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..std::mem::zeroed()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                memory,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            let mut pixels = Vec::new();
            if !bitmap.is_null() && !bits.is_null() {
                let before = SelectObject(memory, bitmap);
                SetStretchBltMode(memory, HALFTONE);
                if StretchBlt(
                    memory, 0, 0, w, h, screen, at.left, at.top, width, height, SRCCOPY,
                ) != 0
                {
                    GdiFlush();
                    let bgra = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize);
                    pixels = bgra
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| [p[2], p[1], p[0]])
                        .collect();
                }
                SelectObject(memory, before);
            }
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            RgbFrame::new(w as u32, h as u32, pixels)
                .map_err(|_| "the screen could not be copied".into())
        }
    }
}

#[cfg(not(windows))]
pub fn list() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn grab(_: &str) -> Result<open_camera_effect_core::RgbFrame, String> {
    Err("screens need Windows".into())
}

#[cfg(test)]
mod tests {
    use super::fitted;

    #[test]
    fn a_large_screen_is_made_smaller_with_its_shape_and_even_sides() {
        assert_eq!(fitted(3840, 2160), (1920, 1080));
        assert_eq!(fitted(1920, 1080), (1920, 1080));
        assert_eq!(fitted(1080, 2560), (810, 1920));
        assert_eq!(fitted(1367, 769), (1366, 768));
    }

    /// Looks at this PC's screen, so it runs only when asked: it keeps nothing.
    #[cfg(windows)]
    #[test]
    #[ignore = "copies the screen of the PC it runs on"]
    fn the_first_screen_can_be_copied_and_is_not_black() {
        let name = super::list().into_iter().next().expect("a screen");
        let frame = super::grab(&name).unwrap();
        let lit = frame.pixels.iter().filter(|&&b| b > 8).count();
        println!(
            "{}x{}, lit bytes {lit} of {}",
            frame.width,
            frame.height,
            frame.pixels.len()
        );
        assert!(lit > frame.pixels.len() / 100);
    }
}
