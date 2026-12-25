//! The icon beside the clock: opens the window, starts the camera and quits.
//!
//! A hidden window on a thread of its own, because the program's window may be hidden too.

use crate::ui::theme;

/// What was chosen on the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Show,
    Air,
    /// Hide me, or Show me.
    Hide,
    Quit,
}

/// The small sign on the icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Badge {
    #[default]
    None,
    /// Others see the person.
    On,
    /// Others see the still.
    Still,
    Recording,
}

/// What the icon and its menu say about the camera.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub on_air: bool,
    pub hidden: bool,
    pub badge: Badge,
    pub tip: String,
}

/// The menu's rows, top to bottom.
fn rows(mark: &Mark) -> [(Ask, &'static str); 4] {
    let air = if mark.on_air {
        "Stop camera"
    } else {
        "Start camera"
    };
    let hide = if mark.hidden { "Show me" } else { "Hide me" };
    [
        (Ask::Show, "Show Open Camera"),
        (Ask::Air, air),
        (Ask::Hide, hide),
        (Ask::Quit, "Quit"),
    ]
}

/// Draws the sign on a square RGBA picture: an amber ring round it when on; in the lower right a
/// small ring when others see the still, a red dot when recording.
fn stamp(rgba: &mut [u8], side: usize, badge: Badge) {
    if badge == Badge::None {
        return;
    }
    if badge == Badge::On {
        // Others see the person: an amber ring round the whole icon.
        let half = side as f32 / 2.0;
        for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i % side) as f32 + 0.5, (i / side) as f32 + 0.5);
            let from = (x - half).hypot(y - half);
            if from <= half && from > half - (side as f32 * 0.12).max(2.0) {
                *pixel = [theme::AMBER.r(), theme::AMBER.g(), theme::AMBER.b(), 255];
            }
        }
        return;
    }
    let out = side as f32 * 0.3;
    let centre = side as f32 - out;
    for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % side) as f32 + 0.5, (i / side) as f32 + 0.5);
        let from = (x - centre).hypot(y - centre);
        if from > out {
            continue;
        }
        // A rim that stands apart from any taskbar, then the sign.
        let color = match badge {
            _ if from > out - 2.0 => theme::INK,
            Badge::Recording => theme::RECORDING,
            Badge::Still if from < out * 0.45 => theme::NIGHT,
            _ => theme::AMBER,
        };
        *pixel = [color.r(), color.g(), color.b(), 255];
    }
}

#[cfg(windows)]
pub use win::{Corner, show_running};

#[cfg(not(windows))]
pub struct Corner;
#[cfg(not(windows))]
impl Corner {
    pub fn start(_: bool, _: impl Fn(Ask) + 'static + Send) -> Option<Self> {
        None
    }
    pub fn set(&self, _: Mark) {}
    pub fn tell(&self) {}
}

#[cfg(windows)]
mod win {
    use super::{Ask, Badge, Mark, rows, stamp};
    use std::cell::RefCell;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// From Windows: the mouse on the icon. From a second start: show the window.
    const ICON: u32 = WM_APP + 1;
    const SHOW: u32 = WM_APP + 2;
    const TELL: u32 = WM_APP + 3;
    /// The camera's state changed.
    const MARK: u32 = WM_APP + 4;
    /// Drawn at this size; Windows makes it smaller where it needs to.
    const SIDE: usize = 32;

    struct State {
        asked: Box<dyn Fn(Ask)>,
        mark: Arc<Mutex<Mark>>,
        icon: HICON,
        /// The same with each sign.
        signed: [(Badge, HICON); 3],
        /// Explorer sends this when it starts again, having lost every icon.
        explorer_started: u32,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// The demo counts apart, so it never answers for the person's running program.
    fn class(demo: bool) -> Vec<u16> {
        wide(if demo {
            "OpenCameraCornerDemo"
        } else {
            "OpenCameraCorner"
        })
    }

    pub struct Corner {
        /// The window's handle, as a number so that it can be kept anywhere.
        window: isize,
        mark: Arc<Mutex<Mark>>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Corner {
        /// `asked` runs on the icon's thread. `None` when Windows gives no icon.
        pub fn start(demo: bool, asked: impl Fn(Ask) + Send + 'static) -> Option<Self> {
            let mark = Arc::new(Mutex::new(Mark::default()));
            let shared = mark.clone();
            let (ready, made) = mpsc::channel();
            let thread = thread::Builder::new()
                .name("corner".into())
                .spawn(move || run(demo, Box::new(asked), shared, &ready))
                .ok()?;
            let window = made.recv().ok()?;
            Some(Self {
                window,
                mark,
                thread: Some(thread),
            })
        }

        /// Called every pass; Windows is only told of a change.
        pub fn set(&self, mark: Mark) {
            let Ok(mut held) = self.mark.lock() else {
                return;
            };
            if *held != mark {
                *held = mark;
                drop(held);
                // SAFETY: a plain message to our own window.
                unsafe { PostMessageW(self.window as HWND, MARK, 0, 0) };
            }
        }

        /// Says that the program is still there, and how to quit it.
        pub fn tell(&self) {
            // SAFETY: a plain message to our own window.
            unsafe { PostMessageW(self.window as HWND, TELL, 0, 0) };
        }
    }

    impl Drop for Corner {
        fn drop(&mut self) {
            // SAFETY: as above.
            unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// Asks a program that is already running to show its window, hidden or not.
    pub fn show_running(demo: bool, quiet: bool) -> bool {
        // SAFETY: terminated strings and a plain message.
        unsafe {
            let window = FindWindowW(class(demo).as_ptr(), null());
            if window.is_null() {
                return false;
            }
            // Only the program just started by the person may give the front away.
            if !quiet {
                AllowSetForegroundWindow(ASFW_ANY);
            }
            PostMessageW(window, SHOW, 0, 0) != 0
        }
    }

    fn run(
        demo: bool,
        asked: Box<dyn Fn(Ask)>,
        mark: Arc<Mutex<Mark>>,
        ready: &mpsc::Sender<isize>,
    ) {
        let class = class(demo);
        // SAFETY: valid pointers throughout; the window belongs to this thread and goes with it.
        unsafe {
            let module = GetModuleHandleW(null());
            // The program's own icon is the first resource; tests have none.
            let mut icon = LoadIconW(module, std::ptr::without_provenance(1));
            if icon.is_null() {
                icon = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            STATE.set(Some(State {
                asked,
                mark,
                icon,
                signed: signed(module, icon),
                explorer_started: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            }));
            let mut about: WNDCLASSW = std::mem::zeroed();
            about.lpfnWndProc = Some(answer);
            about.hInstance = module;
            about.lpszClassName = class.as_ptr();
            RegisterClassW(&about);
            // Not a message-only window: those miss Explorer's restart and cannot be found.
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            if window.is_null() {
                return;
            }
            // Without an icon nothing could bring a hidden window back.
            if !show(window, NIM_ADD) {
                DestroyWindow(window);
                return;
            }
            // Run as administrator, this copy must still hear a normal second start.
            ChangeWindowMessageFilterEx(window, SHOW, MSGFLT_ALLOW, null_mut());
            let _ = ready.send(window as isize);
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        }
    }

    fn describe(window: HWND) -> NOTIFYICONDATAW {
        // SAFETY: a zeroed structure is valid.
        let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = window;
        n.uID = 1;
        n
    }

    fn put(into: &mut [u16], words: &str) {
        let room = into.len() - 1;
        for (to, from) in into[..room].iter_mut().zip(words.encode_utf16()) {
            *to = from;
        }
    }

    /// The program's icon with each sign drawn on it; the plain one where that fails.
    fn signed(module: HINSTANCE, plain: HICON) -> [(Badge, HICON); 3] {
        let picture = image::load_from_memory(include_bytes!("../assets/open-camera.ico"))
            .ok()
            .map(|i| {
                let side = SIDE as u32;
                image::imageops::resize(&i, side, side, image::imageops::FilterType::Triangle)
                    .into_raw()
            });
        // Nothing is see-through by the mask: the picture's own alpha says it.
        let mask = [0u8; SIDE * SIDE / 8];
        [Badge::On, Badge::Still, Badge::Recording].map(|badge| {
            let Some(mut rgba) = picture.clone() else {
                return (badge, plain);
            };
            stamp(&mut rgba, SIDE, badge);
            rgba.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|p| p.swap(0, 2));
            let side = SIDE as i32;
            // SAFETY: both arrays hold a full picture of that size.
            let icon =
                unsafe { CreateIcon(module, side, side, 1, 32, mask.as_ptr(), rgba.as_ptr()) };
            (badge, if icon.is_null() { plain } else { icon })
        })
    }

    /// Adds the icon, or changes its picture and words.
    fn show(window: HWND, how: NOTIFY_ICON_MESSAGE) -> bool {
        let mut n = describe(window);
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = ICON;
        STATE.with_borrow(|s| {
            let Some(s) = s else { return };
            let mark = s.mark.lock().map(|m| m.clone()).unwrap_or_default();
            n.hIcon = s
                .signed
                .iter()
                .find(|(badge, _)| *badge == mark.badge)
                .map_or(s.icon, |(_, icon)| *icon);
            let tip = if mark.tip.is_empty() {
                "Open Camera"
            } else {
                &mark.tip
            };
            put(&mut n.szTip, tip);
        });
        // SAFETY: the structure is complete and outlives the call.
        unsafe { Shell_NotifyIconW(how, &n) != 0 }
    }

    /// Runs what was chosen. The state is not held for long: a menu runs messages of its own.
    fn choose(what: Ask) {
        STATE.with_borrow(|s| {
            if let Some(s) = s {
                (s.asked)(what);
            }
        });
    }

    unsafe fn menu(window: HWND) {
        let rows = STATE.with_borrow(|s| {
            let mark = s
                .as_ref()
                .and_then(|s| s.mark.lock().ok().map(|m| m.clone()));
            rows(&mark.unwrap_or_default())
        });
        // SAFETY: the menu is made, shown and destroyed here, on the window's own thread.
        let chosen = unsafe {
            let menu = CreatePopupMenu();
            for (i, (what, words)) in rows.iter().enumerate() {
                if *what == Ask::Quit {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                // Ids from 1: 0 means that nothing was chosen.
                AppendMenuW(menu, MF_STRING, i + 1, wide(words).as_ptr());
            }
            SetMenuDefaultItem(menu, 1, 0);
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without the front, the menu would stay when the person clicks elsewhere.
            SetForegroundWindow(window);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let id = TrackPopupMenu(menu, flags, at.x, at.y, 0, window, null());
            DestroyMenu(menu);
            id as usize
        };
        if let Some((what, _)) = chosen.checked_sub(1).and_then(|i| rows.get(i)) {
            choose(*what);
        }
    }

    unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match message {
            ICON => match l as u32 {
                WM_LBUTTONUP => choose(Ask::Show),
                // SAFETY: on the window's own thread.
                WM_RBUTTONUP => unsafe { menu(window) },
                _ => {}
            },
            SHOW => choose(Ask::Show),
            MARK => {
                show(window, NIM_MODIFY);
            }
            TELL => {
                let mut n = describe(window);
                n.uFlags = NIF_INFO;
                n.dwInfoFlags = NIIF_INFO;
                put(&mut n.szInfoTitle, "Open Camera is still here");
                put(
                    &mut n.szInfo,
                    "Click this icon to open it again. To close it fully, right-click it and choose Quit.",
                );
                // SAFETY: as in `add`.
                unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
            }
            WM_DESTROY => {
                // SAFETY: as in `add`; ends this thread's loop.
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &describe(window));
                    PostQuitMessage(0);
                }
            }
            _ => {
                let started = STATE.with_borrow(|s| s.as_ref().map_or(0, |s| s.explorer_started));
                if started != 0 && message == started {
                    show(window, NIM_ADD);
                } else {
                    // SAFETY: what Windows gave, handed on. WM_CLOSE destroys the window.
                    return unsafe { DefWindowProcW(window, message, w, l) };
                }
            }
        }
        0
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn windows_makes_an_icon_for_each_sign() {
            let made = signed(null_mut(), null_mut());
            // A failure would fall back to the plain icon, which here is none.
            assert!(made.iter().all(|(_, icon)| !icon.is_null()));
            for (_, icon) in made {
                // SAFETY: made just above and not used again.
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_menu_offers_hide_me_or_show_me() {
        let words = |mark: &Mark| rows(mark).map(|r| r.1);
        let off = Mark::default();
        assert_eq!(
            words(&off),
            ["Show Open Camera", "Start camera", "Hide me", "Quit"]
        );
        let hidden = Mark {
            on_air: true,
            hidden: true,
            ..off
        };
        assert_eq!(words(&hidden)[1..3], ["Stop camera", "Show me"]);
    }

    #[test]
    fn each_state_draws_its_own_sign_in_the_corner() {
        let drawn = |badge| {
            let mut rgba = vec![0; 32 * 32 * 4];
            stamp(&mut rgba, 32, badge);
            rgba
        };
        let all = [Badge::None, Badge::On, Badge::Still, Badge::Recording].map(drawn);
        for (i, one) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|other| other != one));
            // The middle stays the program's own picture.
            assert_eq!(one[(16 * 32 + 12) * 4..][..12], [0; 12]);
        }
    }
}
