//! A second program's view of "Open Camera" (and nothing else), for timing: one line for
//! every picture, saying when it arrived and whether it is the calm still.
//!
//! `watch_camera SECONDS FILE`

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    use vcam_source::convert;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
    use windows::core::PWSTR;

    let mut args = std::env::args().skip(1);
    let seconds: u64 = args.next().ok_or("seconds")?.parse()?;
    let mut out = std::fs::File::create(args.next().ok_or("file")?)?;
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    };
    let start = Instant::now();
    // SAFETY: the documented calls of a source reader; what they return is freed once.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let ours = loop {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.ok_or("attributes")?;
            attributes.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
            let (mut list, mut count) = (std::ptr::null_mut(), 0);
            MFEnumDeviceSources(&attributes, &mut list, &mut count)?;
            let mut found = None;
            for i in 0..count as usize {
                if let Some(device) = std::ptr::read(list.add(i)) {
                    let (mut text, mut length) = (PWSTR::null(), 0);
                    device.GetAllocatedString(
                        &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                        &mut text,
                        &mut length,
                    )?;
                    if text.to_string()? == "Open Camera (Windows Virtual Camera)" {
                        found = Some(device);
                    }
                    CoTaskMemFree(Some(text.0.cast()));
                }
            }
            CoTaskMemFree(Some(list.cast()));
            if let Some(found) = found {
                break found;
            }
            if start.elapsed().as_secs() >= seconds {
                return Err("Open Camera is not listed".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let source: IMFMediaSource = ours.ActivateObject()?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, None)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let kind = reader.GetCurrentMediaType(stream)?;
        let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as usize, size as u32 as usize);
        writeln!(out, "reading {w}x{h}")?;
        let mut still = vec![0; w * h * 3 / 2];
        convert::still(w, h, &mut still);
        while start.elapsed().as_secs() < seconds {
            let (mut flags, mut sample) = (0, None);
            let read =
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample));
            if read.is_err() || flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                writeln!(out, "{} gone", now())?;
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let bytes = std::slice::from_raw_parts(data, length as usize);
            // Mean difference of the brightness from the still, over every 7th pixel.
            let apart: u64 = bytes[..w * h]
                .iter()
                .zip(&still)
                .step_by(7)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum::<u64>()
                / (w * h / 7) as u64;
            buffer.Unlock()?;
            let what = if apart < 4 { "still" } else { "live" };
            writeln!(out, "{} {what} {apart}", now())?;
        }
        source.Shutdown()?;
        MFShutdown()?;
    }
    Ok(())
}
