//! Keys that work while another program is in front. One thread registers them, gets their
//! messages and gives them back, as Windows asks of `RegisterHotKey`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Hide,
    Record,
    /// Start or stop the camera.
    Air,
    /// The saved look at this place, from 0.
    Look(u8),
}

impl Action {
    pub fn all() -> impl Iterator<Item = Self> {
        [Self::Hide, Self::Record, Self::Air]
            .into_iter()
            .chain((0..9).map(Self::Look))
    }
    /// The name it is saved under.
    pub fn key(self) -> String {
        match self {
            Self::Hide => "hide".into(),
            Self::Record => "record".into(),
            Self::Air => "air".into(),
            Self::Look(i) => format!("look{}", i + 1),
        }
    }
    pub fn name(self) -> String {
        match self {
            Self::Hide => "Hide me".into(),
            Self::Record => "Record".into(),
            Self::Air => "Start or stop camera".into(),
            Self::Look(i) => format!("Look {}", i + 1),
        }
    }
    fn default_combo(self) -> Combo {
        let key = match self {
            Self::Hide => '0',
            Self::Record => 'R',
            Self::Air => 'A',
            Self::Look(i) => char::from(b'1' + i.min(8)),
        };
        Combo {
            ctrl: true,
            alt: true,
            // Ctrl+Alt alone is AltGr on many keyboards, and types signs there.
            shift: true,
            key: key as u16,
        }
    }
}

/// A key with what is held with it. `key` is a Windows virtual key: a digit, a letter or F1-F24.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: u16,
}

const F1: u16 = 0x70;

impl Combo {
    pub fn text(self) -> String {
        let mut s = String::new();
        for (on, word) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                s.push_str(word);
            }
        }
        match self.key {
            F1..=0x87 => s.push_str(&format!("F{}", self.key - F1 + 1)),
            k => s.push(char::from(k as u8)),
        }
        s
    }

    /// `None` for anything that could swallow ordinary typing: Ctrl or Alt must be held.
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let last = parts.pop()?.to_ascii_uppercase();
        let key = match last.as_bytes() {
            [c] if c.is_ascii_uppercase() || c.is_ascii_digit() => u16::from(*c),
            _ => {
                let n: u16 = last.strip_prefix('F')?.parse().ok()?;
                (1..=24).contains(&n).then(|| F1 + n - 1)?
            }
        };
        let has = |w: &str| parts.iter().any(|p| p.eq_ignore_ascii_case(w));
        let c = Self {
            ctrl: has("Ctrl"),
            alt: has("Alt"),
            shift: has("Shift"),
            key,
        };
        (c.ctrl || c.alt).then_some(c)
    }
}

/// The person's choice for an action, or the usual one.
pub fn combo(chosen: &BTreeMap<String, String>, action: Action) -> Combo {
    chosen
        .get(&action.key())
        .and_then(|s| Combo::parse(s))
        .unwrap_or_else(|| action.default_combo())
}

/// What to register: Hide me, Record and the camera always, a look key only where there is a look.
pub fn wanted(chosen: &BTreeMap<String, String>, looks: usize) -> Vec<(Action, Combo)> {
    Action::all()
        .filter(|a| !matches!(a, Action::Look(i) if usize::from(*i) >= looks))
        .map(|a| (a, combo(chosen, a)))
        .collect()
}

/// The words for keys Windows would not give.
pub fn refused(taken: &[(Action, Combo)]) -> Option<String> {
    let list: Vec<String> = taken
        .iter()
        .map(|(a, c)| format!("{} ({})", c.text(), a.name()))
        .collect();
    (!list.is_empty()).then(|| {
        format!(
            "Already taken by another program: {}. Choose others in Shortcuts.",
            list.join(", ")
        )
    })
}

type List = Vec<(Action, Combo)>;

pub struct Hotkeys {
    lists: mpsc::Sender<List>,
    thread_id: u32,
    taken: Arc<Mutex<List>>,
    asked: List,
}

impl Hotkeys {
    /// `pressed` runs on the hotkey thread, the moment the keys go down.
    pub fn start(
        pressed: impl Fn(Action) + Send + 'static,
        changed: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (lists, inbox) = mpsc::channel::<List>();
        let (ready, id) = mpsc::channel();
        let taken: Arc<Mutex<List>> = Arc::default();
        let shared = taken.clone();
        thread::spawn(move || listen(&inbox, &ready, &shared, &pressed, &changed));
        Some(Self {
            lists,
            thread_id: id.recv().ok()?,
            taken,
            asked: Vec::new(),
        })
    }

    pub fn set(&mut self, list: List) {
        if list != self.asked && self.lists.send(list.clone()).is_ok() {
            self.asked = list;
            win::wake(self.thread_id);
        }
    }

    pub fn taken(&self) -> List {
        self.taken.lock().unwrap().clone()
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        win::quit(self.thread_id);
    }
}

#[cfg(windows)]
use win::listen;

#[cfg(windows)]
mod win {
    use super::{Action, List};
    use std::sync::{Mutex, mpsc};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
    };

    pub fn wake(thread: u32) {
        // SAFETY: a plain message to our own thread.
        unsafe { PostThreadMessageW(thread, WM_APP, 0, 0) };
    }
    pub fn quit(thread: u32) {
        // SAFETY: as above.
        unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) };
    }

    pub fn listen(
        inbox: &mpsc::Receiver<List>,
        ready: &mpsc::Sender<u32>,
        taken: &Mutex<List>,
        pressed: &dyn Fn(Action),
        changed: &dyn Fn(),
    ) {
        // SAFETY: calls with valid pointers; hotkeys belong to this thread and go with it.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            // Makes the message queue, so that a post made right away is not lost.
            PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            if ready.send(GetCurrentThreadId()).is_err() {
                return;
            }
            let mut held: List = Vec::new();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                if message.message == WM_HOTKEY {
                    if let Some(&(action, _)) = held.get(message.wParam) {
                        pressed(action);
                    }
                } else if message.message == WM_APP
                    && let Some(list) = inbox.try_iter().last()
                {
                    for id in 0..held.len() {
                        UnregisterHotKey(std::ptr::null_mut(), id as i32);
                    }
                    let mut refused = Vec::new();
                    for (id, &(action, c)) in list.iter().enumerate() {
                        let held_with = MOD_NOREPEAT
                            | if c.ctrl { MOD_CONTROL } else { 0 }
                            | if c.alt { MOD_ALT } else { 0 }
                            | if c.shift { MOD_SHIFT } else { 0 };
                        if RegisterHotKey(
                            std::ptr::null_mut(),
                            id as i32,
                            held_with,
                            u32::from(c.key),
                        ) == 0
                        {
                            refused.push((action, c));
                        }
                    }
                    held = list;
                    *taken.lock().unwrap() = refused;
                    changed();
                }
            }
            for id in 0..held.len() {
                UnregisterHotKey(std::ptr::null_mut(), id as i32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_read_back_as_written_and_typing_is_never_taken() {
        for a in Action::all() {
            let c = a.default_combo();
            assert_eq!(Combo::parse(&c.text()), Some(c), "{}", c.text());
        }
        assert_eq!(Action::Hide.default_combo().text(), "Ctrl+Alt+Shift+0");
        assert_eq!(Action::Air.default_combo().text(), "Ctrl+Alt+Shift+A");
        assert_eq!(Action::Record.default_combo().text(), "Ctrl+Alt+Shift+R");
        assert_eq!(Action::Look(8).default_combo().text(), "Ctrl+Alt+Shift+9");
        assert_eq!(
            Combo::parse("ctrl+shift+f12").unwrap().text(),
            "Ctrl+Shift+F12"
        );
        for bad in ["A", "Shift+A", "Ctrl+", "Ctrl+Alt+F25", "Ctrl+AB"] {
            assert_eq!(Combo::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn chosen_keys_win_and_look_keys_wait_for_looks() {
        let mut chosen = BTreeMap::new();
        chosen.insert("hide".to_string(), "Ctrl+F9".to_string());
        chosen.insert("record".to_string(), "nonsense".to_string());
        let list = wanted(&chosen, 2);
        let texts: Vec<String> = list.iter().map(|(_, c)| c.text()).collect();
        // A key the person changed stays, also one that was a usual key before.
        assert_eq!(
            texts,
            [
                "Ctrl+F9",
                "Ctrl+Alt+Shift+R",
                "Ctrl+Alt+Shift+A",
                "Ctrl+Alt+Shift+1",
                "Ctrl+Alt+Shift+2"
            ]
        );
        chosen.insert("hide".to_string(), "Ctrl+Alt+0".to_string());
        assert_eq!(combo(&chosen, Action::Hide).text(), "Ctrl+Alt+0");
        assert_eq!(refused(&[]), None);
        let words = refused(&list[..1]).unwrap();
        assert!(words.contains("Ctrl+F9 (Hide me)"), "{words}");
    }
}
