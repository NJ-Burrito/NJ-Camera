//! The video stream. A thread answers sample requests at the negotiated rate with
//! the app's newest frame, or the still picture when there is none.

use super::guard;
use crate::{Format, convert, feed, shared};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_INVALIDARG, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows::Win32::Media::KernelStreaming::PINNAME_VIDEO_CAPTURE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Memory::*;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows_core::{GUID, HRESULT, HSTRING, IUnknown, Ref, Result, implement};

struct State {
    events: IMFMediaEventQueue,
    source: Option<IMFMediaSource>,
    descriptor: IMFStreamDescriptor,
    running: MF_STREAM_STATE,
    format: Format,
    rgb: bool,
    shut: bool,
    /// Sample requests for the delivery thread; dropped at shutdown to end it.
    requests: Option<Sender<Request>>,
}

struct Request(Option<IUnknown>);
// SAFETY: the token is an agile reference that we only hand back to Media Foundation.
unsafe impl Send for Request {}

struct Shared(Mutex<State>);
// SAFETY: Media Foundation queues and descriptors are free threaded, and every use
// is behind the mutex.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[implement(IMFMediaStream2)]
struct Stream(Arc<Shared>);

/// What the source keeps of its stream.
pub struct Handle {
    pub object: IMFMediaStream2,
    pub descriptor: IMFStreamDescriptor,
    pub attributes: IMFAttributes,
    shared: Arc<Shared>,
}

impl Handle {
    pub fn start(&self, media_type: &IMFMediaType) -> Result<()> {
        // SAFETY: reading the negotiated type.
        let (format, rgb) = unsafe {
            let size = media_type.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let rate = media_type.GetUINT64(&MF_MT_FRAME_RATE)?;
            let fps = (rate >> 32) as u32 / (rate as u32).max(1);
            let format = Format::new((size >> 32) as u32, size as u32, fps);
            let rgb = media_type.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_RGB32;
            (format, rgb)
        };
        if !format.is_valid() {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        let mut state = self.shared.lock();
        state.format = format;
        state.rgb = rgb;
        state.running = MF_STREAM_STATE_RUNNING;
        queue(&state.events, MEStreamStarted)
    }

    pub fn stop(&self) -> Result<()> {
        let mut state = self.shared.lock();
        state.running = MF_STREAM_STATE_STOPPED;
        queue(&state.events, MEStreamStopped)
    }

    pub fn shutdown(&self) {
        let mut state = self.shared.lock();
        state.shut = true;
        state.running = MF_STREAM_STATE_STOPPED;
        state.source = None;
        state.requests = None;
        // SAFETY: our own queue; nothing to do if it is already down.
        let _ = unsafe { state.events.Shutdown() };
    }
}

fn queue(events: &IMFMediaEventQueue, kind: MF_EVENT_TYPE) -> Result<()> {
    // SAFETY: an event without a value.
    unsafe {
        events.QueueEventParamVar(
            kind.0 as u32,
            &GUID::zeroed(),
            HRESULT(0),
            &PROPVARIANT::default(),
        )
    }
}

fn media_type(format: Format, subtype: GUID) -> Result<IMFMediaType> {
    let pair = |a: u32, b: u32| u64::from(a) << 32 | u64::from(b);
    let rgb = subtype == MFVideoFormat_RGB32;
    // SAFETY: filling a new media type.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(format.width, format.height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(format.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        let (stride, bytes) = if rgb {
            (format.width * 4, format.width * format.height * 4)
        } else {
            t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            (format.width, format.nv12_len() as u32)
        };
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, stride)?;
        t.SetUINT32(&MF_MT_SAMPLE_SIZE, bytes)?;
        t.SetUINT32(&MF_MT_AVG_BITRATE, bytes.saturating_mul(8 * format.fps))?;
        Ok(t)
    }
}

pub fn create(source: IMFMediaSource, formats: Vec<Format>) -> Result<Handle> {
    let mut types = Vec::new();
    for subtype in [MFVideoFormat_NV12, MFVideoFormat_RGB32] {
        for &format in &formats {
            types.push(Some(media_type(format, subtype)?));
        }
    }
    let format = formats.first().copied().unwrap_or(Format::DEFAULT);
    // SAFETY: Media Foundation object creation with our own arguments.
    unsafe {
        let descriptor = MFCreateStreamDescriptor(0, &types)?;
        let first = types.first().cloned().flatten().ok_or(E_INVALIDARG)?;
        descriptor
            .GetMediaTypeHandler()?
            .SetCurrentMediaType(&first)?;
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 4)?;
        let attributes = attributes.ok_or_else(windows_core::Error::empty)?;
        for store in [&attributes, &windows_core::Interface::cast(&descriptor)?] {
            store.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
            store.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
            store.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
            // MFFrameSourceTypes_Color
            store.SetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES, 1)?;
        }
        let (requests, receiver) = channel();
        let shared = Arc::new(Shared(Mutex::new(State {
            events: MFCreateEventQueue()?,
            source: Some(source),
            descriptor: descriptor.clone(),
            running: MF_STREAM_STATE_STOPPED,
            format,
            rgb: false,
            shut: false,
            requests: Some(requests),
        })));
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("open-camera-frames".into())
            .spawn(move || {
                // A panic ends delivery; it never reaches the frame server.
                let _ = guard(|| {
                    deliver(&worker, &receiver);
                    Ok(())
                });
            })
            .map_err(|_| windows_core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
        Ok(Handle {
            object: Stream(shared.clone()).into(),
            descriptor,
            attributes,
            shared,
        })
    }
}

/// The app's frames, mapped on first use.
#[derive(Default)]
struct Feed {
    mapping: Option<(HANDLE, MEMORY_MAPPED_VIEW_ADDRESS, shared::Region)>,
    picture: feed::Picture,
}

impl Feed {
    fn map(&mut self) {
        if self.mapping.is_some() {
            return;
        }
        // SAFETY: creating (or opening) our own named section with a fixed DACL.
        unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(shared::MAPPING_SDDL),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .is_err()
            {
                return;
            }
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&security),
                PAGE_READWRITE,
                0,
                shared::MAPPING_LEN as u32,
                &HSTRING::from(shared::MAPPING_NAME),
            );
            LocalFree(Some(windows::Win32::Foundation::HLOCAL(descriptor.0)));
            let Ok(handle) = handle else { return };
            // Mapping the full length fails for a smaller section of the same name.
            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, shared::MAPPING_LEN);
            if view.Value.is_null() {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
                return;
            }
            self.mapping = Some((handle, view, shared::Region::new(view.Value.cast())));
        }
    }

    /// The NV12 picture for this moment at the reader's size.
    fn picture(&mut self, format: Format) -> &[u8] {
        self.map();
        let region = self.mapping.map(|(_, _, region)| region);
        // SAFETY: no preconditions.
        let now = unsafe { GetTickCount64() };
        self.picture.render(region, now, format)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        if let Some((handle, view, _)) = self.mapping.take() {
            // SAFETY: both are ours, and the region is not used after this.
            unsafe {
                let _ = UnmapViewOfFile(view);
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        }
    }
}

fn deliver(shared: &Shared, requests: &Receiver<Request>) {
    let mut feed = Feed::default();
    let mut due = Instant::now();
    for Request(token) in requests {
        let (format, rgb) = {
            let state = shared.lock();
            (state.format, state.rgb)
        };
        let interval = Duration::from_secs(1) / format.fps.max(1);
        due = (due + interval).max(Instant::now());
        std::thread::sleep(due - Instant::now().min(due));
        let sample = sample(&mut feed, format, rgb, token.as_ref());
        let state = shared.lock();
        if state.running != MF_STREAM_STATE_RUNNING || state.format != format {
            continue;
        }
        // SAFETY: our own queue and sample.
        let _ = unsafe {
            match sample {
                Ok(sample) => state.events.QueueEventParamUnk(
                    MEMediaSample.0 as u32,
                    &GUID::zeroed(),
                    HRESULT(0),
                    &sample,
                ),
                Err(e) => state.events.QueueEventParamVar(
                    MEError.0 as u32,
                    &GUID::zeroed(),
                    e.code(),
                    &PROPVARIANT::default(),
                ),
            }
        };
    }
}

fn sample(
    feed: &mut Feed,
    format: Format,
    rgb: bool,
    token: Option<&IUnknown>,
) -> Result<IMFSample> {
    let (w, h) = (format.width as usize, format.height as usize);
    let picture = feed.picture(format);
    // SAFETY: the locked buffer is written only within the length it reports.
    unsafe {
        // D3DFMT_X8R8G8B8 or the NV12 FourCC.
        let fourcc = if rgb { 22 } else { MFVideoFormat_NV12.data1 };
        let buffer = MFCreate2DMediaBuffer(format.width, format.height, fourcc, false)?;
        let flat: IMF2DBuffer2 = windows_core::Interface::cast(&buffer)?;
        let (mut line, mut start) = (std::ptr::null_mut(), std::ptr::null_mut());
        let (mut pitch, mut length) = (0i32, 0u32);
        flat.Lock2DSize(
            MF2DBuffer_LockFlags_Write,
            &mut line,
            &mut pitch,
            &mut start,
            &mut length,
        )?;
        let offset = line.offset_from(start).max(0) as usize;
        let room = (length as usize).saturating_sub(offset);
        let pitch = pitch.max(0) as usize;
        let out = std::slice::from_raw_parts_mut(line, room);
        if rgb {
            convert::nv12_to_bgra(picture, w, h, out, pitch);
        } else {
            convert::copy_nv12(picture, w, out, pitch);
        }
        flat.Unlock2D()?;
        buffer.SetCurrentLength(flat.GetContiguousLength()?)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(MFGetSystemTime())?;
        sample.SetSampleDuration(10_000_000 / i64::from(format.fps.max(1)))?;
        if let Some(token) = token {
            sample.SetUnknown(&MFSampleExtension_Token, token)?;
        }
        Ok(sample)
    }
}

impl IMFMediaEventGenerator_Impl for Stream_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        let events = self.live(|state| Ok(state.events.clone()))?;
        // SAFETY: may block, so it runs without our lock.
        unsafe { events.GetEvent(flags.0) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, object: Ref<IUnknown>) -> Result<()> {
        // SAFETY: forwarding the caller's objects.
        self.live(|s| unsafe { s.events.BeginGetEvent(callback.as_ref(), object.as_ref()) })
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        // SAFETY: as above.
        self.live(|s| unsafe { s.events.EndGetEvent(result.as_ref()) })
    }
    fn QueueEvent(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: as above.
        self.live(|s| unsafe { s.events.QueueEventParamVar(kind, extended, status, value) })
    }
}

impl Stream_Impl {
    fn live<T>(&self, f: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        guard(|| {
            let mut state = self.0.lock();
            if state.shut {
                return Err(MF_E_SHUTDOWN.into());
            }
            f(&mut state)
        })
    }
}

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        self.live(|s| s.source.clone().ok_or_else(|| MF_E_SHUTDOWN.into()))
    }
    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        self.live(|s| Ok(s.descriptor.clone()))
    }
    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        self.live(|s| {
            if s.running != MF_STREAM_STATE_RUNNING {
                return Err(MF_E_INVALIDREQUEST.into());
            }
            let requests = s.requests.as_ref().ok_or(MF_E_SHUTDOWN)?;
            requests
                .send(Request(token.cloned()))
                .map_err(|_| MF_E_SHUTDOWN.into())
        })
    }
}

impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> Result<()> {
        self.live(|s| {
            let was = s.running;
            if value == was {
                return Ok(());
            }
            s.running = value;
            match value {
                MF_STREAM_STATE_RUNNING => queue(&s.events, MEStreamStarted),
                MF_STREAM_STATE_STOPPED => queue(&s.events, MEStreamStopped),
                MF_STREAM_STATE_PAUSED if was == MF_STREAM_STATE_RUNNING => Ok(()),
                _ => {
                    s.running = was;
                    Err(MF_E_INVALID_STATE_TRANSITION.into())
                }
            }
        })
    }
    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        self.live(|s| Ok(s.running))
    }
}
