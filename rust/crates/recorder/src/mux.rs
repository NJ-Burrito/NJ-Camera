//! Media Foundation sink writer: NV12 + 16-bit PCM in, fragmented MP4 (H.264 + AAC) out.

use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{GUID, HSTRING, Interface, PWSTR, Result};

pub const AUDIO_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u32 = 2;

/// COM and Media Foundation for the current thread; dropped last.
pub struct Platform;

impl Platform {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e);
            }
        }
        Ok(Self)
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

pub struct Mux {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
}

fn pair(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn video_type(subtype: &GUID, width: u32, height: u32, fps: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

fn audio_type(subtype: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_RATE)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)?;
        Ok(t)
    }
}

impl Mux {
    pub fn new(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        sound: bool,
        hardware: bool,
    ) -> Result<Self> {
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 4)?;
            let attributes = attributes.expect("MFCreateAttributes succeeded");
            attributes.SetGUID(
                &MF_TRANSCODE_CONTAINERTYPE,
                &MFTranscodeContainerType_FMPEG4,
            )?;
            attributes.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )?;
            // Its own throttling deadlocks a single writer thread when the encoder looks ahead;
            // `wait_for_encoder` holds the thread back instead.
            attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            let url = HSTRING::from(path.as_os_str());
            let writer = MFCreateSinkWriterFromURL(&url, None, &attributes)?;

            let out = video_type(&MFVideoFormat_H264, width, height, fps)?;
            let bitrate = (u64::from(width) * u64::from(height) * u64::from(fps) * 3 / 20)
                .clamp(1_000_000, 40_000_000) as u32;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            out.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, fps)?;
            let video = writer.AddStream(&out)?;
            let audio = if sound {
                let out = audio_type(&MFAudioFormat_AAC)?;
                out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
                Some(writer.AddStream(&out)?)
            } else {
                None
            };

            let input = video_type(&MFVideoFormat_NV12, width, height, fps)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
            // No B-frames: they shift the software encoder's picture one frame behind the sound.
            let mut encoding = None;
            MFCreateAttributes(&mut encoding, 1)?;
            let encoding = encoding.expect("MFCreateAttributes succeeded");
            encoding.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
            writer.SetInputMediaType(video, &input, &encoding)?;
            if let Some(audio) = audio {
                let input = audio_type(&MFAudioFormat_PCM)?;
                input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, AUDIO_CHANNELS * 2)?;
                input.SetUINT32(
                    &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                    AUDIO_RATE * AUDIO_CHANNELS * 2,
                )?;
                writer.SetInputMediaType(audio, &input, None)?;
            }
            writer.BeginWriting()?;
            Ok(Self {
                writer,
                video,
                audio,
            })
        }
    }

    /// Name of the H.264 encoder the sink writer picked, and whether it is a hardware one.
    pub fn encoder(&self) -> (String, bool) {
        unsafe {
            let Ok(ex) = self.writer.cast::<IMFSinkWriterEx>() else {
                return ("unknown".into(), false);
            };
            for index in 0.. {
                let mut category = GUID::zeroed();
                let mut transform = None;
                if ex
                    .GetTransformForStream(self.video, index, Some(&mut category), &mut transform)
                    .is_err()
                {
                    break;
                }
                if category != MFT_CATEGORY_VIDEO_ENCODER {
                    continue;
                }
                let Some(attributes) = transform.and_then(|t| t.GetAttributes().ok()) else {
                    break;
                };
                let mut name = PWSTR::null();
                let mut len = 0;
                let text = if attributes
                    .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name, &mut len)
                    .is_ok()
                {
                    let text = name.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(name.0.cast()));
                    text
                } else {
                    "Microsoft software H.264".into()
                };
                let hardware = attributes
                    .GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute)
                    .is_ok();
                return (text, hardware);
            }
            ("unknown".into(), false)
        }
    }

    /// Blocks while more than `limit` pictures wait in the encoder, so a slow one cannot eat the memory.
    pub fn wait_for_encoder(&self, limit: u64) {
        let patience = Instant::now();
        let mut s = MF_SINK_WRITER_STATISTICS {
            cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
            ..Default::default()
        };
        // shortcut: gives up after 2 s so that a stuck encoder cannot hang Stop.
        while unsafe { self.writer.GetStatistics(self.video, &mut s) }.is_ok()
            && s.qwNumSamplesReceived.saturating_sub(s.qwNumSamplesEncoded) > limit
            && patience.elapsed() < Duration::from_secs(2)
        {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `time` and `duration` in 100 ns units.
    pub fn video(&self, nv12: &[u8], time: i64, duration: i64) -> Result<()> {
        self.write(self.video, nv12, time, duration)
    }

    /// Interleaved stereo; `frame` is the index of the first sample frame.
    pub fn audio(&self, pcm: &[i16], frame: u64) -> Result<()> {
        let Some(stream) = self.audio else {
            return Ok(());
        };
        let at = |f: u64| (f * 10_000_000 / u64::from(AUDIO_RATE)) as i64;
        let end = frame + (pcm.len() / AUDIO_CHANNELS as usize) as u64;
        // SAFETY: i16 has no padding and u8 has alignment 1.
        let bytes = unsafe { std::slice::from_raw_parts(pcm.as_ptr().cast::<u8>(), pcm.len() * 2) };
        self.write(stream, bytes, at(frame), at(end) - at(frame))
    }

    fn write(&self, stream: u32, data: &[u8], time: i64, duration: i64) -> Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut target = std::ptr::null_mut();
            buffer.Lock(&mut target, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
            self.writer.WriteSample(stream, &sample)
        }
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}
