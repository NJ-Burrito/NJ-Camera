//! The few things asked of Windows: the time of day, opening a file, showing it in its folder
//! and putting it in the Recycle Bin.

use std::path::Path;

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    // Two zeros at the end: the file operations take a list.
    path.as_os_str().encode_wide().chain([0, 0]).collect()
}

/// Year, month, day, hour, minute, as the person's clock shows them.
pub fn now() -> [u16; 5] {
    // SAFETY: the call fills the structure it is given.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute]
}

/// Opens the file as a double click would.
pub fn open(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    // SAFETY: terminated strings; the other arguments may be null.
    let answer = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide(path).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    // Above 32 means done.
    (answer as usize > 32)
        .then_some(())
        .ok_or_else(|| "Windows has no program that opens it".into())
}

/// Opens the folder with the file selected.
pub fn show(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// To the Recycle Bin, from where it can be brought back. Where there is no bin Windows asks
/// before deleting for good.
pub fn recycle(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING,
        SHFILEOPSTRUCTW, SHFileOperationW,
    };
    if !path.is_absolute() || !path.exists() {
        return Err("the file is no longer there".into());
    }
    let from = wide(path);
    // SAFETY: a zeroed structure is valid, and `from` outlives the call.
    let (code, aborted) = unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
        (SHFileOperationW(&mut op), op.fAnyOperationsAborted)
    };
    if code == 0 && aborted == 0 {
        Ok(())
    } else {
        Err(format!("Windows refused (code {code})"))
    }
}
