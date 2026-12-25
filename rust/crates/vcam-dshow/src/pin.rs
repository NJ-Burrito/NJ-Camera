//! The capture pin: connection, format choice and the thread that delivers.

use crate::filter::Shared;
use crate::guard;
use crate::media::{self, Spec};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use vcam_source::{Format, feed::Picture, shared};
use windows::Win32::Foundation::{
    CloseHandle, E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER, E_UNEXPECTED, HANDLE, S_FALSE, S_OK,
    SIZE,
};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::KernelStreaming::{IKsPropertySet, IKsPropertySet_Impl};
use windows::Win32::Media::MediaFoundation::{
    AM_MEDIA_TYPE, AMPROPSETID_Pin, CLSID_MemoryAllocator, FORMAT_VideoInfo, PIN_CATEGORY_CAPTURE,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemAlloc,
    CoUninitialize,
};
use windows::Win32::System::Memory::{
    FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows_core::{
    GUID, HRESULT, HSTRING, IUnknownImpl, Interface, OutRef, PWSTR, Ref, Result, implement,
};

pub const ID: &str = "Capture";

struct Connection {
    peer: IPin,
    input: IMemInputPin,
    allocator: IMemAllocator,
    spec: Spec,
}

struct Worker {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// The pin's part of the shared state.
#[derive(Default)]
pub struct Link {
    connection: Option<Connection>,
    /// The type a program chose with `IAMStreamConfig::SetFormat`.
    chosen: Option<Spec>,
    worker: Option<Worker>,
}

#[implement(IPin, IAMStreamConfig, IKsPropertySet, IQualityControl)]
pub struct Pin {
    shared: Arc<Shared>,
}

/// The app's frames, opened read-only when they appear.
#[derive(Default)]
struct Source {
    mapping: Option<(HANDLE, MEMORY_MAPPED_VIEW_ADDRESS, shared::Region)>,
    next_try: Option<Instant>,
}

impl Source {
    fn region(&mut self) -> Option<shared::Region> {
        if self.mapping.is_none() && self.next_try.is_none_or(|t| Instant::now() >= t) {
            self.next_try = Some(Instant::now() + Duration::from_millis(250));
            // SAFETY: mapping the full length, which fails for a smaller section.
            // `Region` only loads from it here, so a read-only view is enough.
            unsafe {
                let name = HSTRING::from(shared::FILTER_MAPPING_NAME);
                let handle = OpenFileMappingW(FILE_MAP_READ.0, false, &name).ok()?;
                let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, shared::MAPPING_LEN);
                if view.Value.is_null() {
                    let _ = CloseHandle(handle);
                } else {
                    let region = shared::Region::new(view.Value.cast());
                    self.mapping = Some((handle, view, region));
                }
            }
        }
        self.mapping.map(|(_, _, region)| region)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some((handle, view, _)) = self.mapping.take() {
            // SAFETY: ours, and the region is not used after this.
            unsafe {
                let _ = UnmapViewOfFile(view);
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// The size the app is feeding right now, to be offered first.
fn fed() -> Option<Format> {
    let mut source = Source::default();
    let region = source.region()?;
    let mut frame = Vec::new();
    // SAFETY: no preconditions.
    let (w, h) = region.read(unsafe { GetTickCount64() }, &mut frame)?;
    Some(Format::new(w as u32, h as u32, 30))
}

struct Delivery {
    shared: Arc<Shared>,
    input: IMemInputPin,
    allocator: IMemAllocator,
    spec: Spec,
    stop: Arc<AtomicBool>,
}
// SAFETY: the pin it delivers to and its allocator are used from a streaming
// thread by design.
unsafe impl Send for Delivery {}

impl Delivery {
    fn run(&self) {
        let interval = Duration::from_nanos(self.spec.interval() as u64 * 100);
        let (mut source, mut picture) = (Source::default(), Picture::default());
        let (mut due, mut index) = (Instant::now(), 0i64);
        while !self.stop.load(Ordering::Acquire) {
            // Paused delivers too: a renderer finishes pausing on its first
            // sample, and only then does the graph call `Run`.
            let (run, clock, start) = {
                let state = self.shared.lock();
                (state.run, state.clock.clone(), state.start)
            };
            if run == State_Stopped {
                std::thread::sleep(Duration::from_millis(5));
                due = Instant::now();
                continue;
            }
            due = (due + interval).max(Instant::now());
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let mut sample = None;
            // SAFETY: blocks until a buffer is free; decommit releases it.
            let got = unsafe { self.allocator.GetBuffer(&mut sample, None, None, 0) };
            let Some(sample) = sample.filter(|_| got.is_ok()) else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            // SAFETY: no preconditions.
            let now = unsafe { GetTickCount64() };
            // The person may have chosen the still picture for this program alone.
            let region = source.region().filter(|r| !r.blocks(std::process::id()));
            let frame = picture.render(region, now, self.spec.format);
            // SAFETY: the sample's buffer is written within its stated size.
            unsafe {
                let Ok(data) = sample.GetPointer() else {
                    continue;
                };
                let size = self.spec.bytes();
                if data.is_null() || (sample.GetSize() as usize) < size {
                    continue;
                }
                self.spec
                    .write(frame, std::slice::from_raw_parts_mut(data, size));
                let _ = sample.SetActualDataLength(size as i32);
                let _ = sample.SetSyncPoint(true);
                // Stream time exists only while running; before that the sample
                // is shown at once.
                if run == State_Running {
                    let begin = clock
                        .and_then(|c| c.GetTime().ok())
                        .map_or(index * self.spec.interval(), |t| t - start);
                    let end = begin + self.spec.interval();
                    let _ = sample.SetTime(Some(&begin), Some(&end));
                } else {
                    let _ = sample.SetTime(None, None);
                }
                // A refusal (flushing, stopping) just drops this frame.
                let _ = self.input.Receive(&sample);
            }
            index += 1;
        }
    }
}

impl Pin {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }

    /// Commits the buffers and starts delivering, once.
    pub fn begin(&self) -> Result<()> {
        let mut state = self.shared.lock();
        if state.pin.worker.is_some() {
            return Ok(());
        }
        let Some(c) = &state.pin.connection else {
            return Ok(());
        };
        // SAFETY: our negotiated allocator.
        unsafe { c.allocator.Commit()? };
        let stop = Arc::new(AtomicBool::new(false));
        let delivery = Delivery {
            shared: self.shared.clone(),
            input: c.input.clone(),
            allocator: c.allocator.clone(),
            spec: c.spec,
            stop: stop.clone(),
        };
        let thread = std::thread::Builder::new()
            .name(shared::DELIVERY_THREAD.into())
            .spawn(move || {
                let delivery = delivery;
                // SAFETY: paired on this thread.
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                // A panic ends delivery; it never reaches the host.
                let _ = guard(|| {
                    delivery.run();
                    Ok(())
                });
                drop(delivery);
                if com.is_ok() {
                    // SAFETY: as above.
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|_| windows_core::Error::from(E_FAIL))?;
        state.pin.worker = Some(Worker { stop, thread });
        Ok(())
    }

    /// Stops delivering. Never waits for long: a host whose `Receive` does not
    /// return must not hang us.
    pub fn halt(&self) {
        let (worker, allocator) = {
            let mut state = self.shared.lock();
            let allocator = state.pin.connection.as_ref().map(|c| c.allocator.clone());
            (state.pin.worker.take(), allocator)
        };
        let Some(worker) = worker else { return };
        worker.stop.store(true, Ordering::Release);
        if let Some(allocator) = allocator {
            // SAFETY: releases a thread waiting for a buffer.
            let _ = unsafe { allocator.Decommit() };
        }
        let until = Instant::now() + Duration::from_secs(2);
        while !worker.thread.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        if worker.thread.is_finished() {
            let _ = worker.thread.join();
        }
    }

    fn connected(&self) -> Option<Spec> {
        self.shared.lock().pin.connection.as_ref().map(|c| c.spec)
    }
}

impl Pin_Impl {
    /// Offers one type to the other pin and agrees on buffers.
    fn attempt(&self, peer: &IPin, spec: Spec) -> Result<Connection> {
        let input: IMemInputPin = peer.cast()?;
        let mut media = AM_MEDIA_TYPE::default();
        spec.fill(&mut media)?;
        let me: IPin = self.to_interface();
        // SAFETY: `media` lives across the call and is released afterwards.
        let accepted = unsafe { peer.ReceiveConnection(&me, &media) };
        media::release(&mut media);
        accepted?;
        // SAFETY: standard allocator negotiation with the connected input pin.
        let allocator = unsafe {
            let allocator = match input.GetAllocator() {
                Ok(a) => Ok(a),
                Err(_) => CoCreateInstance(&CLSID_MemoryAllocator, None, CLSCTX_INPROC_SERVER),
            };
            allocator.and_then(|allocator: IMemAllocator| {
                let wanted = input.GetAllocatorRequirements().unwrap_or_default();
                let request = ALLOCATOR_PROPERTIES {
                    cBuffers: wanted.cBuffers.max(4),
                    cbBuffer: wanted.cbBuffer.max(spec.bytes() as i32),
                    cbAlign: wanted.cbAlign.max(1),
                    cbPrefix: wanted.cbPrefix,
                };
                let got = allocator.SetProperties(&request)?;
                if (got.cbBuffer as usize) < spec.bytes() {
                    return Err(E_FAIL.into());
                }
                input.NotifyAllocator(&allocator, false)?;
                Ok(allocator)
            })
        };
        match allocator {
            Ok(allocator) => Ok(Connection {
                peer: peer.clone(),
                input,
                allocator,
                spec,
            }),
            Err(e) => {
                // SAFETY: undoing the connection we just made.
                let _ = unsafe { peer.Disconnect() };
                Err(e)
            }
        }
    }
}

impl IPin_Impl for Pin_Impl {
    fn Connect(&self, peer: Ref<IPin>, wanted: *const AM_MEDIA_TYPE) -> Result<()> {
        guard(|| {
            let peer = peer.ok()?;
            let chosen = {
                let state = self.shared.lock();
                if state.pin.connection.is_some() {
                    return Err(VFW_E_ALREADY_CONNECTED.into());
                }
                if state.run != State_Stopped {
                    return Err(VFW_E_NOT_STOPPED.into());
                }
                state.pin.chosen
            };
            // SAFETY: the caller's type, or null. A partial one does not parse
            // and our own list is tried instead.
            let asked = unsafe { Spec::parse(wanted) };
            let candidates = match asked.or(chosen) {
                Some(spec) => vec![spec],
                None => Spec::all(fed()),
            };
            // No lock is held while the other pin is called.
            for spec in candidates {
                if let Ok(connection) = self.attempt(peer, spec) {
                    self.shared.lock().pin.connection = Some(connection);
                    return Ok(());
                }
            }
            Err(VFW_E_NO_ACCEPTABLE_TYPES.into())
        })
    }

    fn ReceiveConnection(&self, _peer: Ref<IPin>, _media: *const AM_MEDIA_TYPE) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }

    fn Disconnect(&self) -> Result<()> {
        guard(|| {
            if self.shared.lock().run != State_Stopped {
                return Err(VFW_E_NOT_STOPPED.into());
            }
            let old = self.shared.lock().pin.connection.take();
            match old {
                Some(_) => Ok(()),
                None => Err(S_FALSE.into()),
            }
        })
    }

    fn ConnectedTo(&self) -> Result<IPin> {
        let state = self.shared.lock();
        let peer = state.pin.connection.as_ref().map(|c| c.peer.clone());
        peer.ok_or_else(|| VFW_E_NOT_CONNECTED.into())
    }

    fn ConnectionMediaType(&self, media: *mut AM_MEDIA_TYPE) -> Result<()> {
        guard(|| {
            // SAFETY: the caller's storage.
            let media = unsafe { media.as_mut() }.ok_or(E_POINTER)?;
            self.connected().ok_or(VFW_E_NOT_CONNECTED)?.fill(media)
        })
    }

    fn QueryPinInfo(&self, info: *mut PIN_INFO) -> Result<()> {
        guard(|| {
            if info.is_null() {
                return Err(E_POINTER.into());
            }
            let state = self.shared.lock();
            let mut name = [0u16; 128];
            for (to, from) in name.iter_mut().zip(ID.encode_utf16()) {
                *to = from;
            }
            // SAFETY: the filter pointer is cleared before the filter goes, and
            // the caller owns the reference it gets.
            unsafe {
                let filter = IBaseFilter::from_raw_borrowed(&state.filter).cloned();
                info.write(PIN_INFO {
                    pFilter: std::mem::ManuallyDrop::new(filter),
                    dir: PINDIR_OUTPUT,
                    achName: name,
                });
            }
            Ok(())
        })
    }

    fn QueryDirection(&self) -> Result<PIN_DIRECTION> {
        Ok(PINDIR_OUTPUT)
    }

    fn QueryId(&self) -> Result<PWSTR> {
        let wide: Vec<u16> = ID.encode_utf16().chain([0]).collect();
        // SAFETY: allocated for the whole string, which the caller frees.
        unsafe {
            let block = CoTaskMemAlloc(wide.len() * 2).cast::<u16>();
            if block.is_null() {
                return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
            }
            block.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
            Ok(PWSTR(block))
        }
    }

    fn QueryAccept(&self, media: *const AM_MEDIA_TYPE) -> HRESULT {
        // SAFETY: the caller's type.
        match unsafe { Spec::parse(media) } {
            Some(_) => S_OK,
            None => S_FALSE,
        }
    }

    fn EnumMediaTypes(&self) -> Result<IEnumMediaTypes> {
        guard(|| {
            let mut all = Spec::all(fed());
            if let Some(chosen) = self.shared.lock().pin.chosen {
                all.retain(|s| *s != chosen);
                all.insert(0, chosen);
            }
            Ok(Types::enumerator(all.into(), 0))
        })
    }

    fn QueryInternalConnections(&self, _pins: OutRef<IPin>, _count: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    // A source has no input to end, flush or segment.
    fn EndOfStream(&self) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn BeginFlush(&self) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn EndFlush(&self) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn NewSegment(&self, _start: i64, _stop: i64, _rate: f64) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
}

/// Renderers report being late; a live source keeps its rate.
impl IQualityControl_Impl for Pin_Impl {
    fn Notify(&self, _from: Ref<IBaseFilter>, _quality: &Quality) -> Result<()> {
        Ok(())
    }
    fn SetSink(&self, _sink: Ref<IQualityControl>) -> Result<()> {
        Ok(())
    }
}

impl IAMStreamConfig_Impl for Pin_Impl {
    fn SetFormat(&self, media: *const AM_MEDIA_TYPE) -> Result<()> {
        guard(|| {
            // SAFETY: the caller's type, or null to forget the choice.
            let spec = match unsafe { Spec::parse(media) } {
                Some(spec) => Some(spec),
                None if media.is_null() => None,
                None => return Err(VFW_E_INVALIDMEDIATYPE.into()),
            };
            let mut state = self.shared.lock();
            if state.run != State_Stopped {
                return Err(VFW_E_NOT_STOPPED.into());
            }
            // A connected pin keeps its type until it is reconnected.
            let connected = state.pin.connection.as_ref().map(|c| c.spec);
            if connected.is_some() && spec.is_some() && connected != spec {
                return Err(VFW_E_ALREADY_CONNECTED.into());
            }
            state.pin.chosen = spec;
            Ok(())
        })
    }

    fn GetFormat(&self) -> Result<*mut AM_MEDIA_TYPE> {
        guard(|| {
            let current = self.connected().or(self.shared.lock().pin.chosen);
            match current.or_else(|| Spec::all(fed()).first().copied()) {
                Some(spec) => spec.allocate(),
                None => Err(E_UNEXPECTED.into()),
            }
        })
    }

    fn GetNumberOfCapabilities(&self, count: *mut i32, size: *mut i32) -> Result<()> {
        if count.is_null() || size.is_null() {
            return Err(E_POINTER.into());
        }
        guard(|| {
            // SAFETY: checked above.
            unsafe {
                *count = Spec::all(fed()).len() as i32;
                *size = size_of::<VIDEO_STREAM_CONFIG_CAPS>() as i32;
            }
            Ok(())
        })
    }

    fn GetStreamCaps(
        &self,
        index: i32,
        media: *mut *mut AM_MEDIA_TYPE,
        caps: *mut u8,
    ) -> Result<()> {
        if media.is_null() || caps.is_null() {
            return Err(E_POINTER.into());
        }
        guard(|| {
            let all = Spec::all(fed());
            let Some(&spec) = usize::try_from(index).ok().and_then(|i| all.get(i)) else {
                return Err(if index < 0 {
                    E_INVALIDARG.into()
                } else {
                    S_FALSE.into()
                });
            };
            let size = SIZE {
                cx: spec.format.width as i32,
                cy: spec.format.height as i32,
            };
            let bits = (spec.bytes() as i32)
                .saturating_mul(8)
                .saturating_mul(spec.format.fps as i32);
            let value = VIDEO_STREAM_CONFIG_CAPS {
                guid: FORMAT_VideoInfo,
                InputSize: size,
                MinCroppingSize: size,
                MaxCroppingSize: size,
                MinOutputSize: size,
                MaxOutputSize: size,
                MinFrameInterval: spec.interval(),
                MaxFrameInterval: spec.interval(),
                MinBitsPerSecond: bits,
                MaxBitsPerSecond: bits,
                ..Default::default()
            };
            // SAFETY: the caller provides the size `GetNumberOfCapabilities` gave.
            unsafe {
                caps.cast::<VIDEO_STREAM_CONFIG_CAPS>()
                    .write_unaligned(value);
                *media = spec.allocate()?;
            }
            Ok(())
        })
    }
}

/// Programs look only at pins that report the capture category.
impl IKsPropertySet_Impl for Pin_Impl {
    fn Set(
        &self,
        _set: *const GUID,
        _id: u32,
        _instance: *const core::ffi::c_void,
        _instance_size: u32,
        _data: *const core::ffi::c_void,
        _size: u32,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Get(
        &self,
        set: *const GUID,
        id: u32,
        _instance: *const core::ffi::c_void,
        _instance_size: u32,
        data: *mut core::ffi::c_void,
        size: u32,
        returned: *mut u32,
    ) -> Result<()> {
        self.QuerySupported(set, id)?;
        // SAFETY: the caller's buffers, checked before writing.
        unsafe {
            if let Some(returned) = returned.as_mut() {
                *returned = size_of::<GUID>() as u32;
            }
            if data.is_null() {
                return if returned.is_null() {
                    Err(E_POINTER.into())
                } else {
                    Ok(())
                };
            }
            if (size as usize) < size_of::<GUID>() {
                return Err(E_UNEXPECTED.into());
            }
            data.cast::<GUID>().write_unaligned(PIN_CATEGORY_CAPTURE);
        }
        Ok(())
    }

    /// Returns `KSPROPERTY_SUPPORT_GET` for the pin category, the only property.
    fn QuerySupported(&self, set: *const GUID, id: u32) -> Result<u32> {
        // SAFETY: the caller's GUID, or null.
        if unsafe { set.as_ref() } != Some(&AMPROPSETID_Pin) {
            return Err(HRESULT(0x8007_0492_u32 as i32).into());
        }
        if id != AMPROPERTY_PIN_CATEGORY.0 as u32 {
            return Err(HRESULT(0x8007_0490_u32 as i32).into());
        }
        Ok(1)
    }
}

#[implement(IEnumPins)]
pub struct Pins {
    pin: IPin,
    at: AtomicUsize,
}

impl Pins {
    pub fn enumerator(pin: IPin) -> IEnumPins {
        Self {
            pin,
            at: AtomicUsize::new(0),
        }
        .into()
    }
}

/// Shared by both enumerators: how many to hand out and the result code.
fn report(fetched: *mut u32, given: u32, asked: u32) -> HRESULT {
    // SAFETY: optional out parameter of `Next`.
    if let Some(fetched) = unsafe { fetched.as_mut() } {
        *fetched = given;
    }
    if given == asked { S_OK } else { S_FALSE }
}

impl IEnumPins_Impl for Pins_Impl {
    fn Next(&self, count: u32, pins: *mut Option<IPin>, fetched: *mut u32) -> HRESULT {
        if pins.is_null() {
            return E_POINTER;
        }
        let give = count > 0 && self.at.fetch_add(1, Ordering::Relaxed) == 0;
        if give {
            // SAFETY: room for `count` >= 1 pointers.
            unsafe { pins.write(Some(self.pin.clone())) };
        }
        report(fetched, u32::from(give), count)
    }
    fn Skip(&self, count: u32) -> Result<()> {
        self.at.fetch_add(count as usize, Ordering::Relaxed);
        Ok(())
    }
    fn Reset(&self) -> Result<()> {
        self.at.store(0, Ordering::Relaxed);
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumPins> {
        Ok(Pins {
            pin: self.pin.clone(),
            at: AtomicUsize::new(self.at.load(Ordering::Relaxed)),
        }
        .into())
    }
}

#[implement(IEnumMediaTypes)]
struct Types {
    all: Arc<[Spec]>,
    at: AtomicUsize,
}

impl Types {
    fn enumerator(all: Arc<[Spec]>, at: usize) -> IEnumMediaTypes {
        Self {
            all,
            at: AtomicUsize::new(at),
        }
        .into()
    }
}

impl IEnumMediaTypes_Impl for Types_Impl {
    fn Next(&self, count: u32, media: *mut *mut AM_MEDIA_TYPE, fetched: *mut u32) -> HRESULT {
        if media.is_null() {
            return E_POINTER;
        }
        let mut given = 0;
        while given < count {
            let at = self.at.fetch_add(1, Ordering::Relaxed);
            let Some(Ok(one)) = self.all.get(at).map(|s| s.allocate()) else {
                break;
            };
            // SAFETY: room for `count` pointers.
            unsafe { media.add(given as usize).write(one) };
            given += 1;
        }
        report(fetched, given, count)
    }
    fn Skip(&self, count: u32) -> Result<()> {
        self.at.fetch_add(count as usize, Ordering::Relaxed);
        Ok(())
    }
    fn Reset(&self) -> Result<()> {
        self.at.store(0, Ordering::Relaxed);
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumMediaTypes> {
        Ok(Types::enumerator(
            self.all.clone(),
            self.at.load(Ordering::Relaxed),
        ))
    }
}
