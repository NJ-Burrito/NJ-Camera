//! The media source: one presentation with one colour video stream.

use super::{guard, stream};
use crate::Format;
use std::sync::{Mutex, MutexGuard};
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, ERROR_SET_NOT_FOUND};
use windows::Win32::Media::KernelStreaming::{IKsControl, IKsControl_Impl, KSIDENTIFIER};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement, w};

struct State {
    /// `None` once shut down.
    live: Option<Live>,
    started: bool,
}

struct Live {
    events: IMFMediaEventQueue,
    attributes: IMFAttributes,
    presentation: IMFPresentationDescriptor,
    stream: stream::Handle,
    was_selected: bool,
}

#[implement(IMFMediaSourceEx, IKsControl, IMFGetService)]
struct Source {
    state: Mutex<State>,
}

pub fn create(activate: &IMFAttributes, custom: Option<Format>) -> Result<IMFMediaSourceEx> {
    // SAFETY: Media Foundation object creation with our own arguments.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 4)?;
        let attributes = attributes.ok_or_else(windows_core::Error::empty)?;
        activate.CopyAllItems(&attributes)?;
        let profiles = MFCreateSensorProfileCollection()?;
        let profile = MFCreateSensorProfile(
            &windows::Win32::Media::KernelStreaming::KSCAMERAPROFILE_Legacy,
            0,
            PCWSTR::null(),
        )?;
        profile.AddProfileFilter(0, w!("((RES==;FRT<=60,1;SUT==))"))?;
        profiles.AddProfile(&profile)?;
        attributes.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &profiles)?;

        let source: IMFMediaSourceEx = Source {
            state: Mutex::new(State {
                live: None,
                started: false,
            }),
        }
        .into();
        let stream = stream::create(source.cast()?, Format::offered(custom))?;
        let presentation =
            MFCreatePresentationDescriptor(Some(&[Some(stream.descriptor.clone())]))?;
        let this: &Source = windows_core::AsImpl::as_impl(&source);
        this.lock().live = Some(Live {
            events: MFCreateEventQueue()?,
            attributes,
            presentation,
            stream,
            was_selected: false,
        });
        Ok(source)
    }
}

impl Source {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T>(&self, f: impl FnOnce(&mut Live) -> Result<T>) -> Result<T> {
        guard(|| match self.lock().live.as_mut() {
            Some(live) => f(live),
            None => Err(MF_E_SHUTDOWN.into()),
        })
    }

    fn events(&self) -> Result<IMFMediaEventQueue> {
        self.with(|live| Ok(live.events.clone()))
    }
}

fn now() -> PROPVARIANT {
    // SAFETY: no preconditions.
    PROPVARIANT::from(unsafe { MFGetSystemTime() })
}

impl IMFMediaEventGenerator_Impl for Source_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        let events = self.events()?;
        // SAFETY: may block, so it runs without our lock.
        unsafe { events.GetEvent(flags.0) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        // SAFETY: forwarding the caller's objects.
        self.with(|live| unsafe { live.events.BeginGetEvent(callback.as_ref(), state.as_ref()) })
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        // SAFETY: as above.
        self.with(|live| unsafe { live.events.EndGetEvent(result.as_ref()) })
    }
    fn QueueEvent(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: as above.
        self.with(|live| unsafe {
            live.events
                .QueueEventParamVar(kind, extended, status, value)
        })
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.with(|_| Ok(MFMEDIASOURCE_IS_LIVE.0 as u32))
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        // SAFETY: our own descriptor.
        self.with(|live| unsafe { live.presentation.Clone() })
    }

    fn Start(
        &self,
        presentation: Ref<IMFPresentationDescriptor>,
        time_format: *const GUID,
        position: *const PROPVARIANT,
    ) -> Result<()> {
        guard(|| {
            let requested = presentation.ok()?;
            if position.is_null() {
                return Err(E_INVALIDARG.into());
            }
            // SAFETY: a non-null time format points at a GUID.
            if !time_format.is_null() && unsafe { *time_format } != GUID::zeroed() {
                return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
            }
            let mut state = self.lock();
            let live = state.live.as_mut().ok_or(MF_E_SHUTDOWN)?;
            // SAFETY: walking the caller's one-stream descriptor.
            unsafe {
                let mut selected = windows_core::BOOL(0);
                let mut descriptor = None;
                requested.GetStreamDescriptorByIndex(0, &mut selected, &mut descriptor)?;
                let descriptor = descriptor.ok_or(E_INVALIDARG)?;
                if selected.as_bool() {
                    live.presentation.SelectStream(0)?;
                    let media_type = descriptor.GetMediaTypeHandler()?.GetCurrentMediaType()?;
                    let event = if live.was_selected {
                        MEUpdatedStream
                    } else {
                        MENewStream
                    };
                    let unknown: IUnknown = live.stream.object.cast()?;
                    live.events.QueueEventParamUnk(
                        event.0 as u32,
                        &GUID::zeroed(),
                        HRESULT(0),
                        &unknown,
                    )?;
                    live.was_selected = true;
                    live.stream.start(&media_type)?;
                } else {
                    live.presentation.DeselectStream(0)?;
                    live.was_selected = false;
                    live.stream.stop()?;
                }
                live.events.QueueEventParamVar(
                    MESourceStarted.0 as u32,
                    &GUID::zeroed(),
                    HRESULT(0),
                    &now(),
                )?;
            }
            state.started = true;
            Ok(())
        })
    }

    fn Stop(&self) -> Result<()> {
        guard(|| {
            let mut state = self.lock();
            if state.live.is_none() {
                return Err(MF_E_SHUTDOWN.into());
            }
            if !state.started {
                return Err(MF_E_INVALID_STATE_TRANSITION.into());
            }
            state.started = false;
            let live = state.live.as_mut().ok_or(MF_E_SHUTDOWN)?;
            live.was_selected = false;
            live.stream.stop()?;
            // SAFETY: our own objects.
            unsafe {
                live.presentation.DeselectStream(0)?;
                live.events.QueueEventParamVar(
                    MESourceStopped.0 as u32,
                    &GUID::zeroed(),
                    HRESULT(0),
                    &now(),
                )
            }
        })
    }

    fn Pause(&self) -> Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> Result<()> {
        guard(|| {
            let Some(live) = self.lock().live.take() else {
                return Err(MF_E_SHUTDOWN.into());
            };
            live.stream.shutdown();
            // SAFETY: our own queue.
            unsafe { live.events.Shutdown() }
        })
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.with(|live| Ok(live.attributes.clone()))
    }
    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        self.with(|live| match id {
            0 => Ok(live.stream.attributes.clone()),
            _ => Err(MF_E_INVALIDSTREAMNUMBER.into()),
        })
    }
    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(
        &self,
        _service: *const GUID,
        _riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        if ppv.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked above.
        unsafe { *ppv = std::ptr::null_mut() };
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

/// No camera controls are offered.
fn no_property() -> Result<()> {
    Err(HRESULT::from_win32(ERROR_SET_NOT_FOUND.0).into())
}

impl IKsControl_Impl for Source_Impl {
    fn KsProperty(
        &self,
        _property: *const KSIDENTIFIER,
        _length: u32,
        _data: *mut core::ffi::c_void,
        _size: u32,
        _returned: *mut u32,
    ) -> Result<()> {
        no_property()
    }
    fn KsMethod(
        &self,
        _method: *const KSIDENTIFIER,
        _length: u32,
        _data: *mut core::ffi::c_void,
        _size: u32,
        _returned: *mut u32,
    ) -> Result<()> {
        no_property()
    }
    fn KsEvent(
        &self,
        _event: *const KSIDENTIFIER,
        _length: u32,
        _data: *mut core::ffi::c_void,
        _size: u32,
        _returned: *mut u32,
    ) -> Result<()> {
        no_property()
    }
}
