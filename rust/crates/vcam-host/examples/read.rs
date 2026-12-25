//! A second program's view of the camera, through a Media Foundation source
//! reader. Opens "Open Camera" (as Windows lists it) and nothing else.
//!
//! read [--camera 1|2|3] [--seconds N] [--size WxH] [--rgb32] [--bmp file] [--keep]
//! `--share` opens in Frame Server sharing mode (Windows 11 24H2+): it reads the
//! current type beside the app that controls the camera. `--keep` sets no type.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::collections::HashSet;
    use std::hash::{Hash, Hasher};
    use std::time::Instant;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
    use windows_core::PWSTR;

    // mfidl.h, SDK 26100; not in the `windows` crate yet.
    const SHARE_MODE: windows_core::GUID =
        windows_core::GUID::from_u128(0x44d1a9bc_2999_4238_ae43_0730ceb2ab1b);
    let mut args = std::env::args().skip(1);
    let (mut seconds, mut size, mut subtype, mut bmp) = (5u64, None, MFVideoFormat_NV12, None);
    let (mut share, mut keep) = (false, false);
    let mut camera = 1u32;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--camera" => camera = args.next().ok_or("camera")?.parse()?,
            "--seconds" => seconds = args.next().ok_or("seconds")?.parse()?,
            "--size" => {
                let v = args.next().ok_or("size")?;
                let (w, h) = v.split_once('x').ok_or("size")?;
                size = Some((w.parse::<u32>()?, h.parse::<u32>()?));
            }
            "--rgb32" => subtype = MFVideoFormat_RGB32,
            "--bmp" => bmp = args.next(),
            "--keep" => keep = true,
            "--share" => share = true,
            _ => return Err("unknown argument".into()),
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or("attributes")?;
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&attributes, &mut list, &mut count)?;
        let mut ours = None;
        for i in 0..count as usize {
            if let Some(device) = std::ptr::read(list.add(i)) {
                let (mut text, mut length) = (PWSTR::null(), 0);
                device.GetAllocatedString(
                    &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                    &mut text,
                    &mut length,
                )?;
                let wanted = match camera {
                    1 => "Open Camera (Windows Virtual Camera)".to_string(),
                    n => format!("Open Camera {n} (Windows Virtual Camera)"),
                };
                if text.to_string()? == wanted {
                    ours = Some(device);
                }
                CoTaskMemFree(Some(text.0.cast()));
            }
        }
        let ours = ours.ok_or("Open Camera is not listed")?;
        if share {
            ours.SetUINT32(&SHARE_MODE, 1)?;
        }
        let source: IMFMediaSource = ours.ActivateObject()?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, None)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let dimensions = |t: &IMFMediaType| -> windows_core::Result<(u32, u32, u32)> {
            let s = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let r = t.GetUINT64(&MF_MT_FRAME_RATE)?;
            let fps = (r >> 32) as u32 / (r as u32).max(1);
            Ok(((s >> 32) as u32, s as u32, fps))
        };
        let mut native = 0;
        let mut chosen = None;
        while let Ok(t) = reader.GetNativeMediaType(stream, native) {
            let (w, h, _) = dimensions(&t)?;
            if chosen.is_none()
                && t.GetGUID(&MF_MT_SUBTYPE)? == subtype
                && size.is_none_or(|s| s == (w, h))
            {
                chosen = Some(t);
            }
            native += 1;
        }
        if !keep {
            let chosen = chosen.ok_or("format not offered")?;
            reader.SetCurrentMediaType(stream, None, &chosen)?;
        }
        let (w, h, fps) = dimensions(&reader.GetCurrentMediaType(stream)?)?;
        let rgb = subtype == MFVideoFormat_RGB32;
        let kind = if rgb { "RGB32" } else { "NV12" };
        println!("{native} native types; reading {w}x{h}@{fps} {kind}");
        let (w, h) = (w as usize, h as usize);

        let mut pixels = vec![[0u8; 3]; w * h]; // RGB
        let mut hashes = HashSet::new();
        let (mut frames, mut first, mut last) = (0u32, None, 0i64);
        let clock = || {
            let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            since.map_or(0.0, |d| d.as_secs_f64() % 1000.0)
        };
        println!("camera {camera} reading from {:.1}", clock());
        let start = Instant::now();
        while start.elapsed().as_secs() < seconds {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("stream error".into());
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let bytes = std::slice::from_raw_parts(data, length as usize).to_vec();
            buffer.Unlock()?;
            let mut hash = std::hash::DefaultHasher::new();
            bytes.hash(&mut hash);
            hashes.insert(hash.finish());
            frames += 1;
            if frames % 90 == 1 {
                let mid = w / 2 + (h / 8) * w;
                println!(
                    "  t+{:.1}s frame {frames} first byte {} sample {}",
                    start.elapsed().as_secs_f64(),
                    bytes[0],
                    bytes[mid.min(bytes.len() - 1)]
                );
            }
            first.get_or_insert(time);
            last = time;
            let need = if rgb { w * h * 4 } else { w * h * 3 / 2 };
            if bytes.len() < need {
                return Err(format!("short frame: {} of {need}", bytes.len()).into());
            }
            for (i, p) in pixels.iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                *p = if rgb {
                    let at = i * 4;
                    [bytes[at + 2], bytes[at + 1], bytes[at]]
                } else {
                    let uv = w * h + (y / 2) * w + (x & !1);
                    let c = 298 * (bytes[i] as i32 - 16) + 128;
                    let (d, e) = (bytes[uv] as i32 - 128, bytes[uv + 1] as i32 - 128);
                    let byte = |v: i32| (v >> 8).clamp(0, 255) as u8;
                    [
                        byte(c + 409 * e),
                        byte(c - 100 * d - 208 * e),
                        byte(c + 516 * d),
                    ]
                };
            }
        }
        println!("camera {camera} read until {:.1}", clock());
        source.Shutdown()?;
        let span = (last - first.unwrap_or(last)) as f64 / 1e7;
        println!(
            "{frames} frames, {} distinct, {:.1} fps by timestamps",
            hashes.len(),
            f64::from(frames.saturating_sub(1)) / span.max(1e-9)
        );
        let at = |x: usize, y: usize| pixels[y * w + x];
        println!(
            "corners TL {:?} TR {:?} BL {:?} BR {:?}",
            at(4, 4),
            at(w - 5, 4),
            at(4, h - 5),
            at(w - 5, h - 5)
        );
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        for (i, p) in pixels.iter().enumerate() {
            if p[0] > 200 && p[1] > 200 && p[2] < 60 {
                let (x, y) = (i % w, i / w);
                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            }
        }
        if x1 > x0 {
            println!("yellow circle {}x{}", x1 - x0 + 1, y1 - y0 + 1);
        }
        if let Some(path) = bmp {
            let row = (w * 3 + 3) & !3;
            let mut file = b"BM".to_vec();
            for v in [(54 + row * h) as u32, 0, 54, 40, w as u32, h as u32] {
                file.extend(v.to_le_bytes());
            }
            file.extend([1, 0, 24, 0]);
            file.resize(54, 0);
            for line in pixels.chunks(w).rev() {
                let end = file.len() + row;
                line.iter().for_each(|p| file.extend([p[2], p[1], p[0]]));
                file.resize(end, 0);
            }
            std::fs::write(path, file)?;
        }
        MFShutdown()?;
    }
    Ok(())
}
