//! The COM server: class factory, activation object, media source and its one stream.
#![allow(non_snake_case)]

mod activate;
mod source;
mod stream;

use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_POINTER, S_FALSE};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

pub const CLSID: GUID = GUID::from_u128(0x6f1d3c0a_8b52_4e0e_9a57_2c5b7a41d9e3);
pub const CLSID_STRING: &str = "{6F1D3C0A-8B52-4E0E-9A57-2C5B7A41D9E3}";
/// Width, height and frame rate of the user's own format, set on the virtual
/// camera by `vcam-host` and handed to the activation object by Windows.
pub const FORMAT_ATTRIBUTES: [GUID; 3] = [
    GUID::from_u128(0x6f1d3c0b_8b52_4e0e_9a57_2c5b7a41d9e3),
    GUID::from_u128(0x6f1d3c0c_8b52_4e0e_9a57_2c5b7a41d9e3),
    GUID::from_u128(0x6f1d3c0d_8b52_4e0e_9a57_2c5b7a41d9e3),
];

/// A panic must never unwind into the frame server.
fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(windows::Win32::Foundation::E_UNEXPECTED.into()))
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        guard(|| {
            if !outer.is_null() {
                return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
            }
            let activate = activate::create()?;
            // SAFETY: COM passes a valid IID and out pointer.
            unsafe { activate.query(iid, object).ok() }
        })
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// Called by COM with valid pointers.
#[unsafe(export_name = "VcamSourceGetClassObject")]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut core::ffi::c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || object.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked for null above.
    if unsafe { *clsid } != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    // SAFETY: as above.
    unsafe { factory.query(iid, object) }
}

/// Stream threads run our code, so the module stays loaded with its host.
#[unsafe(export_name = "VcamSourceCanUnloadNow")]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
