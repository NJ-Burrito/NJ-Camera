//! A DirectShow program's view of the camera: source -> sample grabber -> null
//! renderer. Binds only the device with exactly the given name.
//!
//! read_ds [--name N] [--size WxH] [--fps F] [--layout nv12|i420|yuy2] [--seconds S]
//!         [--dump last-frame-file]
#![allow(non_snake_case)]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod grabber {
    use core::ffi::c_void;
    use windows_core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, interface};

    pub const SAMPLE_GRABBER: GUID = GUID::from_u128(0xc1f400a0_3f08_11d3_9f0b_006008039e37);
    pub const NULL_RENDERER: GUID = GUID::from_u128(0xc1f400a4_3f08_11d3_9f0b_006008039e37);

    #[interface("6b652fff-11fe-4fce-92ad-0266b5d7c78f")]
    pub unsafe trait ISampleGrabber: IUnknown {
        pub fn SetOneShot(&self, one_shot: i32) -> HRESULT;
        pub fn SetMediaType(&self, media: *const c_void) -> HRESULT;
        pub fn GetConnectedMediaType(&self, media: *mut c_void) -> HRESULT;
        pub fn SetBufferSamples(&self, buffer: i32) -> HRESULT;
        pub fn GetCurrentBuffer(&self, size: *mut i32, buffer: *mut i32) -> HRESULT;
        pub fn GetCurrentSample(&self, sample: *mut *mut c_void) -> HRESULT;
        pub fn SetCallback(&self, callback: *mut c_void, method: i32) -> HRESULT;
    }

    #[interface("0579154a-2b53-4994-b0d0-e773148eff85")]
    pub unsafe trait ISampleGrabberCB: IUnknown {
        pub fn SampleCB(&self, time: f64, sample: *mut c_void) -> HRESULT;
        pub fn BufferCB(&self, time: f64, buffer: *mut u8, length: i32) -> HRESULT;
    }
}

#[cfg(windows)]
#[derive(Default)]
struct Seen {
    frames: u32,
    hashes: std::collections::HashSet<u64>,
    first_byte: u8,
    length: i32,
    last: Vec<u8>,
}

#[cfg(windows)]
#[windows_core::implement(grabber::ISampleGrabberCB)]
struct Count(std::sync::Arc<std::sync::Mutex<Seen>>);

#[cfg(windows)]
impl grabber::ISampleGrabberCB_Impl for Count_Impl {
    unsafe fn SampleCB(&self, _: f64, _: *mut core::ffi::c_void) -> windows_core::HRESULT {
        windows_core::HRESULT(0)
    }
    unsafe fn BufferCB(&self, _: f64, buffer: *mut u8, length: i32) -> windows_core::HRESULT {
        use std::hash::{Hash, Hasher};
        let bytes = unsafe { std::slice::from_raw_parts(buffer, length.max(0) as usize) };
        let mut hash = std::hash::DefaultHasher::new();
        bytes.hash(&mut hash);
        let mut seen = self.0.lock().unwrap();
        seen.frames += 1;
        seen.hashes.insert(hash.finish());
        seen.first_byte = bytes.first().copied().unwrap_or(0);
        seen.length = length;
        seen.last.clear();
        seen.last.extend_from_slice(bytes);
        windows_core::HRESULT(0)
    }
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use grabber::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::DirectShow::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Variant::VARIANT;
    use windows_core::{Interface, w};

    let mut args = std::env::args().skip(1);
    let (mut name, mut size, mut fps) = ("Open Camera".to_string(), None, 30i64);
    let (mut layout, mut seconds, mut dump) = (None, 5u64, None);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or("missing value");
        match a.as_str() {
            "--name" => name = value()?,
            "--size" => {
                let v = value()?;
                let (w, h) = v.split_once('x').ok_or("size")?;
                size = Some((w.parse::<i32>()?, h.parse::<i32>()?));
            }
            "--fps" => fps = value()?.parse()?,
            "--layout" => layout = Some(value()?.to_uppercase()),
            "--seconds" => seconds = value()?.parse()?,
            "--dump" => dump = Some(value()?),
            _ => return Err("unknown argument".into()),
        }
    }
    let bits = usize::BITS;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let devices: ICreateDevEnum =
            CoCreateInstance(&CLSID_SystemDeviceEnum, None, CLSCTX_INPROC_SERVER)?;
        let mut monikers = None;
        devices.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut monikers, 0)?;
        let monikers = monikers.ok_or("no cameras")?;
        let mut camera: Option<IBaseFilter> = None;
        let mut one = [None];
        while monikers.Next(&mut one, None).is_ok() {
            let Some(moniker) = one[0].take() else { break };
            let bag: IPropertyBag = moniker.BindToStorage(None, None)?;
            let mut value = VARIANT::default();
            bag.Read(w!("FriendlyName"), &mut value, None)?;
            if value.to_string() == name {
                camera = Some(moniker.BindToObject(None, None)?);
                break;
            }
        }
        let camera = camera.ok_or_else(|| format!("{name} is not listed"))?;
        let graph: IGraphBuilder =
            CoCreateInstance(&CLSID_FilterGraph, None, CLSCTX_INPROC_SERVER)?;
        let grab: IBaseFilter = CoCreateInstance(&SAMPLE_GRABBER, None, CLSCTX_INPROC_SERVER)?;
        let sink: IBaseFilter = CoCreateInstance(&NULL_RENDERER, None, CLSCTX_INPROC_SERVER)?;
        graph.AddFilter(&camera, w!("camera"))?;
        graph.AddFilter(&grab, w!("grabber"))?;
        graph.AddFilter(&sink, w!("sink"))?;

        let output = camera.FindPin(w!("Capture"))?;
        let config: IAMStreamConfig = output.cast()?;
        let (mut count, mut caps_size) = (0, 0);
        config.GetNumberOfCapabilities(&mut count, &mut caps_size)?;
        let mut chosen = None;
        for i in 0..count {
            let mut media = std::ptr::null_mut();
            let mut caps = vec![0u8; caps_size as usize];
            config.GetStreamCaps(i, &mut media, caps.as_mut_ptr())?;
            let m = &*media;
            let header = m.pbFormat.cast::<VIDEOINFOHEADER>().read_unaligned();
            let (w, h) = (header.bmiHeader.biWidth, header.bmiHeader.biHeight);
            let fourcc = header.bmiHeader.biCompression.to_le_bytes();
            let fourcc = String::from_utf8_lossy(&fourcc).to_string();
            if size.is_none_or(|s| s == (w, h))
                && header.AvgTimePerFrame == 10_000_000 / fps
                && layout.as_ref().is_none_or(|l| *l == fourcc)
            {
                chosen = Some((media, w, h, fourcc));
                break;
            }
        }
        let (media, w, h, fourcc) = chosen.ok_or("format not offered")?;
        config.SetFormat(media)?;
        println!("{bits}-bit, {count} formats; reading {w}x{h}@{fps} {fourcc}");

        let input = |f: &IBaseFilter, direction| -> windows_core::Result<IPin> {
            let pins = f.EnumPins()?;
            let mut one = [None];
            while pins.Next(&mut one, None).is_ok() {
                let Some(pin) = one[0].take() else { break };
                if pin.QueryDirection()? == direction {
                    return Ok(pin);
                }
            }
            Err(windows_core::Error::empty())
        };
        graph.ConnectDirect(&output, &input(&grab, PINDIR_INPUT)?, None)?;
        graph.ConnectDirect(
            &input(&grab, PINDIR_OUTPUT)?,
            &input(&sink, PINDIR_INPUT)?,
            None,
        )?;
        let grabber: ISampleGrabber = grab.cast()?;
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Seen::default()));
        let callback: ISampleGrabberCB = Count(seen.clone()).into();
        grabber.SetCallback(callback.as_raw(), 1).ok()?;
        let control: IMediaControl = graph.cast()?;
        control.Run()?;
        let clock = || {
            let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            since.map_or(0.0, |d| d.as_secs_f64() % 1000.0)
        };
        println!("reading from {:.1}", clock());
        let start = Instant::now();
        let (mut before, mut unlike) = (0, 0);
        for second in 1..=seconds {
            let until = start + Duration::from_secs(second);
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
            let s = seen.lock().unwrap();
            // The still picture starts with luma 34; the test pattern never does.
            let picture = if s.first_byte == 34 { "still" } else { "live" };
            println!(
                "  t+{second}s {} frames, {} new, {picture}",
                s.frames - before,
                s.hashes.len() - unlike
            );
            unlike = s.hashes.len();
            before = s.frames;
        }
        println!("read until {:.1}", clock());
        let stopping = Instant::now();
        control.Stop()?;
        let s = seen.lock().unwrap();
        if let Some(path) = dump {
            std::fs::write(path, &s.last)?;
        }
        println!(
            "{} frames of {} bytes, {} distinct, {:.1} fps; stop took {} ms",
            s.frames,
            s.length,
            s.hashes.len(),
            f64::from(s.frames) / seconds as f64,
            stopping.elapsed().as_millis()
        );
    }
    Ok(())
}
