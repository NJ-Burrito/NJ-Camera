//! Installing the DirectShow filter (`vcam-dshow`, 64 and 32 bit).

use crate::{NAME, folder, program};
use std::path::{Path, PathBuf};
use vcam_source::{FILTER_CLSID_STRING, shared};
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::RestartManager::*;
use windows::Win32::System::Threading::{
    GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
};
use windows_core::{HSTRING, PCWSTR, PWSTR};
use windows_registry::LOCAL_MACHINE;

pub(crate) const FILES: [&str; 2] = ["vcam_dshow64.dll", "vcam_dshow32.dll"];
/// Where a trial registration lives, beside an installed one.
const TRIAL: &str = "dshow-trial";

fn keys() -> [String; 2] {
    ["", r"WOW6432Node\"]
        .map(|view| format!(r"SOFTWARE\Classes\{view}CLSID\{FILTER_CLSID_STRING}\InprocServer32"))
}

/// The registered DLLs, whether installed or on trial.
fn registered() -> Vec<PathBuf> {
    keys()
        .iter()
        .filter_map(|key| LOCAL_MACHINE.open(key).ok()?.get_string("").ok())
        .map(PathBuf::from)
        .collect()
}

pub(crate) fn is_installed() -> bool {
    registered().iter().any(|dll| dll.is_file())
}

/// Programs that have one of the filter DLLs loaded, from the Restart Manager.
pub(crate) fn holders() -> Result<Vec<String>, String> {
    holding(&registered())
}

/// Those of the holders that are taking pictures now. A browser keeps the DLL after it
/// closes the camera, so loaded alone does not mean that anybody sees the picture.
pub(crate) fn readers() -> Result<Vec<String>, String> {
    let pids = loaded(&registered())?;
    Ok(pids
        .into_iter()
        .filter(|&pid| streaming(pid))
        .map(|pid| format!("{} (pid {pid}) reading {NAME}", program(pid)))
        .collect())
}

/// What the delivery thread of a filter without the list of blocked programs is called. It,
/// like [`shared::DELIVERY_THREAD`], lives only while a graph is paused or running.
const DELIVERY: &str = "open-camera-dshow";

/// What a process is doing with the filter.
#[derive(Debug, PartialEq)]
enum Reading {
    No,
    /// With a filter installed before programs could be given the still one by one.
    Old,
    Stills,
    /// Its threads cannot be looked at (run as administrator): better to say it is reading.
    Unknown,
}

fn streaming(pid: u32) -> bool {
    reading(pid) != Reading::No
}

/// Whether this reading program can be given the still picture on its own; `None` when that
/// cannot be checked.
pub(crate) fn takes_stills(pid: u32) -> Option<bool> {
    match reading(pid) {
        Reading::Stills => Some(true),
        Reading::Old => Some(false),
        Reading::No | Reading::Unknown => None,
    }
}

fn reading(pid: u32) -> Reading {
    let (mut found, mut looked, mut old) = (0u32, 0u32, false);
    // SAFETY: the snapshot and every thread handle are closed; the name Windows
    // allocates is freed.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else {
            return Reading::Unknown;
        };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(snapshot, &mut entry).is_ok();
        while more {
            if entry.th32OwnerProcessID == pid {
                found += 1;
                if let Ok(thread) =
                    OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, entry.th32ThreadID)
                {
                    if let Ok(name) = GetThreadDescription(thread) {
                        looked += 1;
                        let text = name.to_string().unwrap_or_default();
                        let _ = LocalFree(Some(HLOCAL(name.0.cast())));
                        if text == shared::DELIVERY_THREAD {
                            let _ = CloseHandle(thread);
                            let _ = CloseHandle(snapshot);
                            return Reading::Stills;
                        }
                        old |= text == DELIVERY;
                    }
                    let _ = CloseHandle(thread);
                }
            }
            more = Thread32Next(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    match (old, found > 0 && looked == 0) {
        (true, _) => Reading::Old,
        (false, true) => Reading::Unknown,
        (false, false) => Reading::No,
    }
}

fn holding(paths: &[PathBuf]) -> Result<Vec<String>, String> {
    Ok(loaded(paths)?
        .into_iter()
        .map(|pid| format!("{} (pid {pid}) with {NAME} loaded", program(pid)))
        .collect())
}

/// The processes that have one of `paths` loaded.
fn loaded(paths: &[PathBuf]) -> Result<Vec<u32>, String> {
    let files: Vec<HSTRING> = paths
        .iter()
        .filter(|p| p.is_file())
        .map(|p| p.as_os_str().into())
        .collect();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let names: Vec<PCWSTR> = files.iter().map(|f| PCWSTR(f.as_ptr())).collect();
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let fail = |code: u32| format!("could not list the programs using the filter ({code})");
    // SAFETY: a session that is ended below; `files` outlives the calls.
    unsafe {
        let started = RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr()));
        if started != ERROR_SUCCESS {
            return Err(fail(started.0));
        }
        let mut list = vec![RM_PROCESS_INFO::default(); 64];
        let (mut needed, mut count, mut reasons) = (0, list.len() as u32, 0);
        let mut result = RmRegisterResources(session, Some(&names), None, None);
        if result == ERROR_SUCCESS {
            result = RmGetList(
                session,
                &mut needed,
                &mut count,
                Some(list.as_mut_ptr()),
                &mut reasons,
            );
        }
        let _ = RmEndSession(session);
        if result != ERROR_SUCCESS && result != ERROR_MORE_DATA {
            return Err(fail(result.0));
        }
        Ok(list
            .iter()
            .take(count as usize)
            .map(|p| p.Process.dwProcessId)
            .collect())
    }
}

fn regsvr32(dll: &Path, arguments: &[String]) -> Result<(), String> {
    let windows = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let system = if dll.ends_with(FILES[1]) {
        "SysWOW64"
    } else {
        "System32"
    };
    let program = PathBuf::from(windows).join(system).join("regsvr32.exe");
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new(program);
    command.arg("/s");
    for argument in arguments {
        command.raw_arg(argument);
    }
    let status = command
        .raw_arg(format!("\"{}\"", dll.display()))
        .status()
        .map_err(|e| format!("regsvr32: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("registering {} failed: {status}", dll.display()))
    }
}

/// Registering restarts nothing, so only programs holding the very files to be
/// replaced or removed stand in the way; other cameras in use do not.
fn refuse_if_held(folder: &Path) -> Result<(), String> {
    let busy = holding(&FILES.map(|f| folder.join(f)))?;
    if busy.is_empty() {
        return Ok(());
    }
    Err(format!(
        "in use: {}; close it and run this again",
        busy.join(", ")
    ))
}

/// Copies both DLLs into `folder` and registers them as `name`.
fn install_into(folder: &Path, sources: [&Path; 2], name: &str) -> Result<(), String> {
    refuse_if_held(folder)?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for (source, file) in sources.into_iter().zip(FILES) {
        let target = folder.join(file);
        std::fs::copy(source, &target).map_err(|e| format!("copying to {file}: {e}"))?;
        regsvr32(&target, &["/n".into(), format!("/i:\"{name}\"")])?;
    }
    Ok(())
}

/// Installs the filter as "NJ-Camera". Needs administrator.
pub fn install_filter(dll64: &Path, dll32: &Path) -> Result<(), String> {
    install_into(&folder()?, [dll64, dll32], NAME)
}

/// The same beside the installed camera, under the name "NJ-Camera TEST".
pub fn install_filter_trial(dll64: &Path, dll32: &Path) -> Result<(), String> {
    install_into(
        &folder()?.join(TRIAL),
        [dll64, dll32],
        &format!("{NAME} TEST"),
    )
}

/// Unregisters and deletes the filter from `folder`; refuses while loaded.
fn remove_from(folder: &Path) -> Result<(), String> {
    for file in FILES {
        let target = folder.join(file);
        if target.is_file() {
            regsvr32(&target, &["/u".into(), "/n".into(), "/i".into()])?;
        }
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("vcam_dshow")
        {
            std::fs::remove_file(entry.path())
                .map_err(|e| format!("removing {}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

pub(crate) fn uninstall() -> Result<(), String> {
    let folder = folder()?;
    let trial = folder.join(TRIAL);
    remove_from(&trial)?;
    if trial.exists() {
        std::fs::remove_dir(&trial).map_err(context_io(&trial))?;
    }
    remove_from(&folder)
}

fn context_io(path: &Path) -> impl FnOnce(std::io::Error) -> String + '_ {
    move |e| format!("removing {}: {e}", path.display())
}

/// Removes the trial registration and nothing else.
pub fn uninstall_filter_trial() -> Result<(), String> {
    let trial = folder()?.join(TRIAL);
    refuse_if_held(&trial)?;
    remove_from(&trial)?;
    if trial.exists() {
        std::fs::remove_dir(&trial).map_err(context_io(&trial))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

    /// A program that only keeps the DLL has no delivery thread; one taking pictures has.
    #[test]
    fn a_reader_is_told_from_a_program_that_only_loaded_the_filter() {
        let own = std::process::id();
        assert!(!streaming(own));
        let (end, wait) = std::sync::mpsc::channel::<()>();
        let (up, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(DELIVERY.into())
            .spawn(move || {
                up.send(()).unwrap();
                let _ = wait.recv();
            })
            .unwrap();
        started.recv().unwrap();
        assert!(streaming(own));
        assert_eq!(takes_stills(own), Some(false), "an earlier filter");
        drop(end);
        thread.join().unwrap();
        assert!(!streaming(own));
        assert_eq!(takes_stills(own), None);

        let (end, wait) = std::sync::mpsc::channel::<()>();
        let (up, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(shared::DELIVERY_THREAD.into())
            .spawn(move || {
                up.send(()).unwrap();
                let _ = wait.recv();
            })
            .unwrap();
        started.recv().unwrap();
        assert!(streaming(own));
        assert_eq!(takes_stills(own), Some(true));
        drop(end);
        thread.join().unwrap();
    }

    /// What "Read by" rests on for DirectShow: a program with the file loaded is named.
    #[test]
    fn a_program_with_the_file_loaded_is_named_without_administrator() {
        let windows = std::env::var_os("SystemRoot").expect("SystemRoot");
        // Beside the test program, in the build folder; the same place on every run.
        let folder = std::env::current_exe()
            .unwrap()
            .with_file_name("vcam-holding");
        std::fs::create_dir_all(&folder).unwrap();
        let copy = folder.join("held.dll");
        if !copy.is_file() {
            std::fs::copy(PathBuf::from(windows).join(r"System32\version.dll"), &copy).unwrap();
        }
        let name = HSTRING::from(copy.as_os_str());
        // SAFETY: a copy of a system library, loaded for the length of the test run.
        unsafe { LoadLibraryExW(&name, None, LOAD_WITH_ALTERED_SEARCH_PATH) }.unwrap();
        let held = holding(std::slice::from_ref(&copy)).unwrap();
        let own = format!("(pid {})", std::process::id());
        assert!(held.iter().any(|h| h.contains(&own)), "{held:?}");
    }
}
