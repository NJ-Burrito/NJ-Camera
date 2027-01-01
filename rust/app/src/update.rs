//! Updates, only when asked. `check` reads the latest release from GitHub; `install` downloads
//! its program and puts it in place of the running one when the bytes match the SHA-256 GitHub
//! publishes for it; `restart` starts it once this one has closed.
//! This is the program's only use of the internet, and nothing here runs before a press.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};

const LATEST: &str = "https://api.github.com/repos/NJ-Burrito/NJ-Camera/releases/latest";
const RELEASES: &str = "https://github.com/NJ-Burrito/NJ-Camera/releases/download";
const ASSET: &str = "NJ-Camera.exe";
/// A download smaller than this is an error page, never the program.
const LEAST: usize = 1_000_000;

const OFFLINE: &str = "GitHub did not answer. Check your internet, then try again.";
const ODD: &str = "GitHub's answer had no update this program can use.";
const DAMAGED: &str = "The download was damaged, so nothing was changed.";
const REFUSED: &str = "Windows did not allow the change. Your version still works.";

pub type Version = [u32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    sha: [u8; 32],
}

/// "v0.9.0" or "0.9.0"; anything else is not a version.
fn version(tag: &str) -> Option<Version> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut next = || {
        let part = parts.next()?;
        let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| part.parse().ok())?
    };
    let v = [next()?, next()?, next()?];
    parts.next().is_none().then_some(v)
}

pub fn dotted([a, b, c]: Version) -> String {
    format!("{a}.{b}.{c}")
}

fn sha_of(digest: &str) -> Option<[u8; 32]> {
    let hex = digest.strip_prefix("sha256:")?;
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The release in GitHub's answer when it is newer than `now`. One without our program or its
/// SHA-256 is refused.
fn newer(answer: &[u8], now: &str) -> Result<Option<Release>, String> {
    let answer: Value = serde_json::from_slice(answer).map_err(|_| ODD)?;
    let latest = answer["tag_name"].as_str().and_then(version).ok_or(ODD)?;
    if Some(latest) <= version(now) {
        return Ok(None);
    }
    let sha = answer["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"] == ASSET)
        .and_then(|a| a["digest"].as_str())
        .and_then(sha_of)
        .ok_or(ODD)?;
    Ok(Some(Release {
        version: latest,
        sha,
    }))
}

/// SHA-256 by Windows itself.
fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0; 32];
    // SAFETY: both buffers outlive the call.
    let done = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    done.is_ok().then_some(out)
}

/// By Windows' own downloader, with the person's proxy and certificates.
fn download(url: &str) -> Result<Vec<u8>, String> {
    use windows::Win32::Networking::WinInet::DeleteUrlCacheEntryW;
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    use windows::core::HSTRING;
    let file = std::env::temp_dir().join(format!("nj-camera-update-{}", std::process::id()));
    let (from, to) = (HSTRING::from(url), HSTRING::from(file.as_os_str()));
    // SAFETY: terminated strings that outlive the calls.
    let done = unsafe {
        // A kept answer would hide a new release.
        let _ = DeleteUrlCacheEntryW(&from);
        URLDownloadToFileW(None, &from, &to, 0, None)
    };
    let bytes = done.ok().and_then(|()| std::fs::read(&file).ok());
    let _ = std::fs::remove_file(&file);
    bytes.ok_or_else(|| OFFLINE.into())
}

pub fn check() -> Result<Option<Release>, String> {
    newer(&download(LATEST)?, env!("CARGO_PKG_VERSION"))
}

/// Writes the program beside `exe`, then changes places with it: Windows lets a running program
/// be renamed, not overwritten. When the second step fails the first is taken back.
fn put_in_place(program: &[u8], sha: &[u8; 32], exe: &Path) -> Result<(), String> {
    if !program.starts_with(b"MZ") || program.len() < LEAST || sha256(program) != Some(*sha) {
        return Err(DAMAGED.into());
    }
    let (new, old) = (exe.with_extension("new"), exe.with_extension("old"));
    let _ = std::fs::remove_file(&old);
    let done = std::fs::write(&new, program)
        .and_then(|()| std::fs::rename(exe, &old))
        .and_then(|()| {
            std::fs::rename(&new, exe).inspect_err(|_| {
                let _ = std::fs::rename(&old, exe);
            })
        });
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done.map_err(|_| REFUSED.into())
}

fn install(release: Release) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|_| REFUSED)?;
    let url = format!("{RELEASES}/v{}/{ASSET}", dotted(release.version));
    put_in_place(&download(&url)?, &release.sha, &exe)?;
    *NEXT.lock().unwrap() = Some((exe, false));
    Ok(())
}

/// The program an update put in place, and whether to start it when this one ends.
static NEXT: Mutex<Option<(PathBuf, bool)>> = Mutex::new(None);

/// Ask for the new program to be started by `restart`.
pub fn restart_after_quit() {
    if let Some((_, start)) = &mut *NEXT.lock().unwrap() {
        *start = true;
    }
}

/// The last thing this program does: a new one started earlier would find it still running.
pub fn restart() {
    if let Some((exe, true)) = NEXT.lock().unwrap().take() {
        let _ = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .spawn();
    }
}

/// The program an update replaced. It could not go while it was running.
pub fn clear_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old"));
    }
}

/// What the About card shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Rest,
    Checking,
    Latest,
    Found(Release),
    Installing(Release),
    Ready(Release),
    Failed(String),
}

type Work = Box<dyn FnOnce() -> State + Send>;

/// The work runs on its own thread; `poll` takes the answer.
#[derive(Default)]
pub struct Updater {
    pub state: State,
    answer: Option<mpsc::Receiver<State>>,
}

impl Updater {
    fn start(&mut self, state: State, ctx: &eframe::egui::Context, work: Work) {
        let (tell, answer) = mpsc::channel();
        (self.state, self.answer) = (state, Some(answer));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tell.send(work());
            ctx.request_repaint();
        });
    }

    pub fn check(&mut self, ctx: &eframe::egui::Context) {
        // Not while it works, and not once the new program is in place.
        if self.answer.is_some() || matches!(self.state, State::Ready(_)) {
            return;
        }
        let work = || match check() {
            Ok(None) => State::Latest,
            Ok(Some(release)) => State::Found(release),
            Err(why) => State::Failed(why),
        };
        // The tests never go to the internet.
        if cfg!(test) {
            self.state = State::Checking;
        } else {
            self.start(State::Checking, ctx, Box::new(work));
        }
    }

    pub fn install(&mut self, ctx: &eframe::egui::Context, release: Release) {
        let work = move || match install(release) {
            Ok(()) => State::Ready(release),
            Err(why) => State::Failed(why),
        };
        if cfg!(test) {
            self.state = State::Installing(release);
        } else {
            self.start(State::Installing(release), ctx, Box::new(work));
        }
    }

    pub fn poll(&mut self) {
        let Some(answer) = &self.answer else { return };
        match answer.try_recv() {
            Ok(state) => (self.state, self.answer) = (state, None),
            Err(mpsc::TryRecvError::Empty) => {}
            // The thread ended without an answer.
            Err(mpsc::TryRecvError::Disconnected) => {
                (self.state, self.answer) = (State::Failed(REFUSED.into()), None);
            }
        }
    }
}

#[cfg(test)]
pub fn sample(version: Version) -> Release {
    Release {
        version,
        sha: [0; 32],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, name: &str, digest: Option<&str>) -> Vec<u8> {
        // Another file first, with a SHA-256 of its own that must never be taken for ours.
        serde_json::json!({"tag_name": tag, "assets": [
            {"name": "NJ-Camera-0.9.0-Windows-x64.zip", "digest": format!("sha256:{}", "ff".repeat(32))},
            {"name": name, "digest": digest},
        ]})
        .to_string()
        .into_bytes()
    }

    #[test]
    fn only_a_newer_release_with_our_program_and_its_sha_is_offered() {
        let ours = format!("sha256:{}", "0a".repeat(32));
        let good = |tag: &str| newer(&answer(tag, ASSET, Some(&ours)), "0.9.0");
        assert_eq!(good("v0.9.0"), Ok(None));
        assert_eq!(good("v0.8.9"), Ok(None));
        let found = Release {
            version: [0, 10, 0],
            sha: [10; 32],
        };
        assert_eq!(good("v0.10.0"), Ok(Some(found)), "numbers, not text");
        assert!(good("latest").is_err());
        assert!(good("v1.2").is_err());
        assert!(newer(&answer("v1.0.0", "Other.exe", Some(&ours)), "0.9.0").is_err());
        assert!(newer(&answer("v1.0.0", ASSET, None), "0.9.0").is_err());
        assert!(newer(&answer("v1.0.0", ASSET, Some("sha256:0a")), "0.9.0").is_err());
        assert!(newer(b"<html>", "0.9.0").is_err());
    }

    #[test]
    fn a_program_changes_places_only_when_its_sha_matches() {
        let dir = std::env::temp_dir().join(format!("nj-camera-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("NJ-Camera.exe");
        std::fs::write(&exe, "the old one").unwrap();
        let mut program = vec![7; LEAST];
        program[..2].copy_from_slice(b"MZ");
        let sha = sha256(&program).unwrap();
        for (bytes, sha) in [
            (&program[..], [0; 32]),
            (&program[1..], sha),
            (b"MZ", sha256(b"MZ").unwrap()),
        ] {
            assert_eq!(put_in_place(bytes, &sha, &exe), Err(DAMAGED.into()));
            assert_eq!(std::fs::read(&exe).unwrap(), b"the old one");
        }
        put_in_place(&program, &sha, &exe).unwrap();
        assert!(std::fs::read(&exe).unwrap() == program);
        assert_eq!(
            std::fs::read(dir.join("NJ-Camera.old")).unwrap(),
            b"the old one"
        );
        assert!(!dir.join("NJ-Camera.new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_sha_is_the_one_everybody_computes() {
        let abc = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc"), sha_of(abc));
    }
}
