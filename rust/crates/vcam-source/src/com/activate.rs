//! `IMFActivate`: an attribute store that Windows fills before asking for the source.

use super::{FORMAT_ATTRIBUTES, guard, source};
use crate::Format;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{BOOL, GUID, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement};

#[implement(IMFActivate)]
struct Activate {
    attributes: IMFAttributes,
    source: std::sync::Mutex<Option<IMFMediaSourceEx>>,
}

pub fn create() -> Result<IMFActivate> {
    let mut attributes = None;
    // SAFETY: plain creation of an empty store.
    unsafe { MFCreateAttributes(&mut attributes, 4)? };
    let attributes = attributes.ok_or_else(windows_core::Error::empty)?;
    Ok(Activate {
        attributes,
        source: Default::default(),
    }
    .into())
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut core::ffi::c_void) -> Result<()> {
        guard(|| {
            let mut slot = self.source.lock().unwrap_or_else(|e| e.into_inner());
            let source = match slot.as_ref() {
                Some(source) => source.clone(),
                None => {
                    // SAFETY: reading our own store.
                    let get = |i: usize| unsafe {
                        FORMAT_ATTRIBUTES
                            .get(i)
                            .and_then(|key| self.attributes.GetUINT32(key).ok())
                            .unwrap_or(0)
                    };
                    let custom = Format::new(get(0), get(1), get(2));
                    let source = source::create(&self.attributes, Some(custom))?;
                    slot.insert(source).clone()
                }
            };
            // SAFETY: COM passes a valid IID and out pointer.
            unsafe { source.query(riid, ppv).ok() }
        })
    }

    fn ShutdownObject(&self) -> Result<()> {
        guard(|| {
            let source = self.source.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(source) = source {
                // SAFETY: our own source.
                unsafe { source.Shutdown()? };
            }
            Ok(())
        })
    }

    fn DetachObject(&self) -> Result<()> {
        guard(|| {
            self.source.lock().unwrap_or_else(|e| e.into_inner()).take();
            Ok(())
        })
    }
}

// Everything below forwards to the real attribute store.
// SAFETY (all): the pointers come from the COM caller and go straight through.
impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, key: *const GUID, value: *mut PROPVARIANT) -> Result<()> {
        unsafe { self.attributes.GetItem(key, Some(value)) }
    }
    fn GetItemType(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        unsafe { self.attributes.GetItemType(key) }
    }
    fn CompareItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        unsafe { self.attributes.CompareItem(key, value) }
    }
    fn Compare(&self, theirs: Ref<IMFAttributes>, kind: MF_ATTRIBUTES_MATCH_TYPE) -> Result<BOOL> {
        unsafe { self.attributes.Compare(theirs.as_ref(), kind) }
    }
    fn GetUINT32(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetUINT32(key) }
    }
    fn GetUINT64(&self, key: *const GUID) -> Result<u64> {
        unsafe { self.attributes.GetUINT64(key) }
    }
    fn GetDouble(&self, key: *const GUID) -> Result<f64> {
        unsafe { self.attributes.GetDouble(key) }
    }
    fn GetGUID(&self, key: *const GUID) -> Result<GUID> {
        unsafe { self.attributes.GetGUID(key) }
    }
    fn GetStringLength(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetStringLength(key) }
    }
    fn GetString(&self, key: *const GUID, out: PWSTR, size: u32, length: *mut u32) -> Result<()> {
        unsafe {
            (Interface::vtable(&self.attributes).GetString)(
                Interface::as_raw(&self.attributes),
                key,
                out,
                size,
                length,
            )
            .ok()
        }
    }
    fn GetAllocatedString(
        &self,
        key: *const GUID,
        out: *mut PWSTR,
        length: *mut u32,
    ) -> Result<()> {
        unsafe { self.attributes.GetAllocatedString(key, out, length) }
    }
    fn GetBlobSize(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetBlobSize(key) }
    }
    fn GetBlob(&self, key: *const GUID, buf: *mut u8, size: u32, got: *mut u32) -> Result<()> {
        unsafe {
            (Interface::vtable(&self.attributes).GetBlob)(
                Interface::as_raw(&self.attributes),
                key,
                buf,
                size,
                got,
            )
            .ok()
        }
    }
    fn GetAllocatedBlob(&self, key: *const GUID, buf: *mut *mut u8, size: *mut u32) -> Result<()> {
        unsafe { self.attributes.GetAllocatedBlob(key, buf, size) }
    }
    fn GetUnknown(
        &self,
        key: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        unsafe {
            (Interface::vtable(&self.attributes).GetUnknown)(
                Interface::as_raw(&self.attributes),
                key,
                riid,
                ppv,
            )
            .ok()
        }
    }
    fn SetItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<()> {
        unsafe { self.attributes.SetItem(key, value) }
    }
    fn DeleteItem(&self, key: *const GUID) -> Result<()> {
        unsafe { self.attributes.DeleteItem(key) }
    }
    fn DeleteAllItems(&self) -> Result<()> {
        unsafe { self.attributes.DeleteAllItems() }
    }
    fn SetUINT32(&self, key: *const GUID, value: u32) -> Result<()> {
        unsafe { self.attributes.SetUINT32(key, value) }
    }
    fn SetUINT64(&self, key: *const GUID, value: u64) -> Result<()> {
        unsafe { self.attributes.SetUINT64(key, value) }
    }
    fn SetDouble(&self, key: *const GUID, value: f64) -> Result<()> {
        unsafe { self.attributes.SetDouble(key, value) }
    }
    fn SetGUID(&self, key: *const GUID, value: *const GUID) -> Result<()> {
        unsafe { self.attributes.SetGUID(key, value) }
    }
    fn SetString(&self, key: *const GUID, value: &PCWSTR) -> Result<()> {
        unsafe { self.attributes.SetString(key, *value) }
    }
    fn SetBlob(&self, key: *const GUID, buf: *const u8, size: u32) -> Result<()> {
        unsafe {
            (Interface::vtable(&self.attributes).SetBlob)(
                Interface::as_raw(&self.attributes),
                key,
                buf,
                size,
            )
            .ok()
        }
    }
    fn SetUnknown(&self, key: *const GUID, unknown: Ref<IUnknown>) -> Result<()> {
        unsafe { self.attributes.SetUnknown(key, unknown.as_ref()) }
    }
    fn LockStore(&self) -> Result<()> {
        unsafe { self.attributes.LockStore() }
    }
    fn UnlockStore(&self) -> Result<()> {
        unsafe { self.attributes.UnlockStore() }
    }
    fn GetCount(&self) -> Result<u32> {
        unsafe { self.attributes.GetCount() }
    }
    fn GetItemByIndex(&self, index: u32, key: *mut GUID, value: *mut PROPVARIANT) -> Result<()> {
        unsafe { self.attributes.GetItemByIndex(index, key, Some(value)) }
    }
    fn CopyAllItems(&self, destination: Ref<IMFAttributes>) -> Result<()> {
        unsafe { self.attributes.CopyAllItems(destination.as_ref()) }
    }
}
