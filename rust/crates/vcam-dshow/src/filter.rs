//! The filter: one capture pin and the run state.

use crate::{CLSID, guard, pin};
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER, S_FALSE};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::IReferenceClock;
use windows::Win32::System::Com::IPersist_Impl;
use windows_core::{ComObject, GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

/// What the filter, its pin and its delivery thread share.
pub struct State {
    pub run: FILTER_STATE,
    pub clock: Option<IReferenceClock>,
    /// Stream time zero on the clock.
    pub start: i64,
    /// Borrowed, as the graph rules require.
    pub graph: *mut core::ffi::c_void,
    /// The filter itself, borrowed; cleared when it goes away.
    pub filter: *mut core::ffi::c_void,
    name: [u16; 128],
    pub pin: pin::Link,
}

pub struct Shared(Mutex<State>);
// SAFETY: DirectShow objects are free threaded (registered as "Both"), and all
// state is behind the mutex.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[implement(IBaseFilter, IAMFilterMiscFlags)]
struct Filter {
    shared: Arc<Shared>,
    pin: ComObject<pin::Pin>,
}

pub fn create() -> Result<IBaseFilter> {
    let shared = Arc::new(Shared(Mutex::new(State {
        run: State_Stopped,
        clock: None,
        start: 0,
        graph: std::ptr::null_mut(),
        filter: std::ptr::null_mut(),
        name: [0; 128],
        pin: pin::Link::default(),
    })));
    let filter: IBaseFilter = Filter {
        pin: ComObject::new(pin::Pin::new(shared.clone())),
        shared: shared.clone(),
    }
    .into();
    shared.lock().filter = filter.as_raw();
    Ok(filter)
}

impl Drop for Filter {
    fn drop(&mut self) {
        self.pin.halt();
        self.shared.lock().filter = std::ptr::null_mut();
    }
}

impl IPersist_Impl for Filter_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Ok(CLSID)
    }
}

impl IMediaFilter_Impl for Filter_Impl {
    fn Stop(&self) -> Result<()> {
        guard(|| {
            self.shared.lock().run = State_Stopped;
            self.pin.halt();
            Ok(())
        })
    }

    /// A live source has nothing to show while paused, which `S_FALSE` says.
    fn Pause(&self) -> Result<()> {
        guard(|| {
            self.shared.lock().run = State_Paused;
            self.pin.begin()?;
            Err(S_FALSE.into())
        })
    }

    fn Run(&self, start: i64) -> Result<()> {
        guard(|| {
            self.shared.lock().start = start;
            self.pin.begin()?;
            self.shared.lock().run = State_Running;
            Ok(())
        })
    }

    fn GetState(&self, _wait: u32) -> Result<FILTER_STATE> {
        Ok(self.shared.lock().run)
    }

    fn SetSyncSource(&self, clock: Ref<IReferenceClock>) -> Result<()> {
        let old = std::mem::replace(&mut self.shared.lock().clock, clock.cloned());
        drop(old);
        Ok(())
    }

    fn GetSyncSource(&self) -> Result<IReferenceClock> {
        // An empty error is S_OK with a null clock, as the contract wants.
        let clock = self.shared.lock().clock.clone();
        clock.ok_or_else(windows_core::Error::empty)
    }
}

impl IBaseFilter_Impl for Filter_Impl {
    fn EnumPins(&self) -> Result<IEnumPins> {
        guard(|| Ok(pin::Pins::enumerator(self.pin.to_interface())))
    }

    fn FindPin(&self, id: &PCWSTR) -> Result<IPin> {
        guard(|| {
            // SAFETY: the caller passes a string or null.
            if !id.is_null() && unsafe { id.to_string() }.is_ok_and(|id| id == pin::ID) {
                Ok(self.pin.to_interface())
            } else {
                Err(VFW_E_NOT_FOUND.into())
            }
        })
    }

    fn QueryFilterInfo(&self, info: *mut FILTER_INFO) -> Result<()> {
        guard(|| {
            if info.is_null() {
                return Err(E_POINTER.into());
            }
            let state = self.shared.lock();
            // SAFETY: the graph pointer is valid while we are in the graph, and
            // the caller owns the reference it gets.
            unsafe {
                let graph = IFilterGraph::from_raw_borrowed(&state.graph).cloned();
                info.write(FILTER_INFO {
                    achName: state.name,
                    pGraph: std::mem::ManuallyDrop::new(graph),
                });
            }
            Ok(())
        })
    }

    fn JoinFilterGraph(&self, graph: Ref<IFilterGraph>, name: &PCWSTR) -> Result<()> {
        guard(|| {
            let mut state = self.shared.lock();
            state.graph = graph
                .as_ref()
                .map_or(std::ptr::null_mut(), Interface::as_raw);
            state.name = [0; 128];
            if !name.is_null() {
                // SAFETY: a NUL-terminated string from the graph.
                let name = unsafe { name.as_wide() };
                for (to, from) in state.name.iter_mut().zip(name.iter().take(127)) {
                    *to = *from;
                }
            }
            Ok(())
        })
    }

    fn QueryVendorInfo(&self) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
}

impl IAMFilterMiscFlags_Impl for Filter_Impl {
    fn GetMiscFlags(&self) -> u32 {
        AM_FILTER_MISC_FLAGS_IS_SOURCE.0 as u32
    }
}
