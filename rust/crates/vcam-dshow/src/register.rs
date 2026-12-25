//! `regsvr32 [/u] /s vcam_dshow.dll` registers under the camera's name;
//! `/n /i:"name"` under another, for a trial beside an installed one.

use crate::{CLSID, guard};
use windows::Win32::Foundation::{E_FAIL, HMODULE, S_OK};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::MediaFoundation::{
    CLSID_FilterMapper2, CLSID_VideoInputDeviceCategory, MEDIATYPE_Video,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_core::{BOOL, GUID, HRESULT, HSTRING, PCWSTR, Result};
use windows_registry::LOCAL_MACHINE;

const NAME: &str = "Open Camera";

/// In a 32-bit process Windows redirects this to the 32-bit view by itself.
fn class_key() -> String {
    format!(
        r"SOFTWARE\Classes\CLSID\{}",
        vcam_source::FILTER_CLSID_STRING
    )
}

fn dll_path() -> Result<HSTRING> {
    let mut module = HMODULE::default();
    let mut path = [0u16; 1024];
    // SAFETY: any address inside this module names it.
    let length = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(dll_path as *const u16),
            &mut module,
        )?;
        GetModuleFileNameW(Some(module), &mut path) as usize
    };
    let path = path
        .get(..length)
        .filter(|p| !p.is_empty() && p.len() < 1023);
    Ok(HSTRING::from_wide(path.ok_or(E_FAIL)?))
}

fn mapper() -> Result<IFilterMapper2> {
    // SAFETY: the system's filter mapper.
    unsafe { CoCreateInstance(&CLSID_FilterMapper2, None, CLSCTX_INPROC_SERVER) }
}

fn with_com(f: impl FnOnce() -> Result<()>) -> HRESULT {
    let done = guard(|| {
        // SAFETY: balanced below when it succeeded.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let result = f();
        if com.is_ok() {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
        result
    });
    done.map_or_else(|e| e.code(), |()| S_OK)
}

fn register(name: &str) -> Result<()> {
    let key = LOCAL_MACHINE.create(format!(r"{}\InprocServer32", class_key()))?;
    key.set_hstring("", &dll_path()?)?;
    key.set_string("ThreadingModel", "Both")?;

    let major: GUID = MEDIATYPE_Video;
    let types = [REGPINTYPES {
        clsMajorType: &major,
        clsMinorType: std::ptr::null(),
    }];
    let pins = [REGFILTERPINS2 {
        dwFlags: REG_PINFLAG_B_OUTPUT.0 as u32,
        cInstances: 1,
        nMediaTypes: 1,
        lpMediaType: types.as_ptr(),
        nMediums: 0,
        lpMedium: std::ptr::null(),
        clsPinCategory: &windows::Win32::Media::MediaFoundation::PIN_CATEGORY_CAPTURE,
    }];
    let filter = REGFILTER2 {
        dwVersion: 2,
        dwMerit: MERIT_DO_NOT_USE.0 as u32,
        Anonymous: REGFILTER2_0 {
            Anonymous2: REGFILTER2_0_1 {
                cPins2: 1,
                rgPins2: pins.as_ptr(),
            },
        },
    };
    // SAFETY: every pointer lives until the call returns.
    unsafe {
        mapper()?.RegisterFilter(
            &CLSID,
            &HSTRING::from(name),
            None,
            &CLSID_VideoInputDeviceCategory,
            PCWSTR::null(),
            &filter,
        )
    }
}

fn unregister() -> Result<()> {
    // SAFETY: our own registration.
    let removed = unsafe {
        mapper()?.UnregisterFilter(&CLSID_VideoInputDeviceCategory, PCWSTR::null(), &CLSID)
    };
    if LOCAL_MACHINE.open(class_key()).is_ok() {
        LOCAL_MACHINE.remove_tree(class_key())?;
    }
    // Not being registered is not a failure.
    let _ = removed;
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    with_com(|| register(NAME))
}

#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    with_com(unregister)
}

/// # Safety
/// `name` is null or a NUL-terminated string, as regsvr32 passes it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllInstall(install: BOOL, name: PCWSTR) -> HRESULT {
    let name = (!name.is_null())
        // SAFETY: guaranteed by the caller.
        .then(|| unsafe { name.to_string() }.ok())
        .flatten()
        .filter(|n| !n.is_empty());
    with_com(|| {
        if install.as_bool() {
            register(name.as_deref().unwrap_or(NAME))
        } else {
            unregister()
        }
    })
}
