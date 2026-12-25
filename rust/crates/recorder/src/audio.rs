//! Sound capture: WASAPI for a real microphone, a generated beep for the tests.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::HSTRING;

use crate::mux::{AUDIO_CHANNELS, AUDIO_RATE, Platform};

/// The id of the generated source: 1 kHz for 100 ms at every whole second after `epoch`.
pub const TEST_TONE: &str = "test:tone";

#[derive(Clone, Copy)]
pub struct Tone {
    pub epoch: Instant,
    /// How much faster than the wall clock the pretend device runs.
    pub drift_ppm: f64,
    pub vanish_after: Option<Duration>,
}

/// Runs on its own thread until `stop`; `sink` gets interleaved stereo and the time of its first sample.
/// Returns once the source is open. The thread ends with `Err` if the microphone goes away.
pub fn start(
    id: &str,
    tone: Tone,
    stop: std::sync::Arc<AtomicBool>,
    sink: impl FnMut(Instant, &[i16]) + Send + 'static,
) -> Result<JoinHandle<Result<(), String>>, String> {
    let id = id.to_owned();
    let (ready, opened) = mpsc::channel();
    let thread = thread::spawn(move || {
        if id == TEST_TONE {
            let _ = ready.send(Ok(()));
            return beep(tone, &stop, sink);
        }
        let open = Platform::new().and_then(|p| Ok((open(&id)?, p)));
        match open {
            Ok(((client, capture), _platform)) => {
                let _ = ready.send(Ok(()));
                let result = pull(&capture, &stop, sink).map_err(|e| e.message());
                unsafe {
                    let _ = client.Stop();
                }
                drop((client, capture));
                result
            }
            Err(e) => {
                let _ = ready.send(Err(e.message()));
                Ok(())
            }
        }
    });
    opened
        .recv()
        .map_err(|_| "the sound thread ended".to_owned())??;
    Ok(thread)
}

fn open(id: &str) -> windows::core::Result<(IAudioClient, IAudioCaptureClient)> {
    let block = AUDIO_CHANNELS as u16 * 2;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: AUDIO_CHANNELS as u16,
        nSamplesPerSec: AUDIO_RATE,
        nAvgBytesPerSec: AUDIO_RATE * u32::from(block),
        nBlockAlign: block,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let client: IAudioClient = devices
            .GetDevice(&HSTRING::from(id))?
            .Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            10_000_000,
            0,
            &format,
            None,
        )?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        Ok((client, capture))
    }
}

/// The performance counter in 100 ns units, the unit WASAPI stamps packets with.
fn ticks() -> u64 {
    let (mut now, mut per_second) = (0, 0);
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut per_second);
    }
    (now as u128 * 10_000_000 / per_second.max(1) as u128) as u64
}

fn pull(
    capture: &IAudioCaptureClient,
    stop: &AtomicBool,
    mut sink: impl FnMut(Instant, &[i16]),
) -> windows::core::Result<()> {
    let mut samples = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(10));
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags, mut stamp) = (0, 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut stamp))?;
                samples.clear();
                samples.resize((frames * AUDIO_CHANNELS) as usize, 0i16);
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                    std::ptr::copy_nonoverlapping(
                        data,
                        samples.as_mut_ptr().cast(),
                        samples.len() * 2,
                    );
                }
                capture.ReleaseBuffer(frames)?;
                let age = Duration::from_nanos(ticks().saturating_sub(stamp) * 100);
                let now = Instant::now();
                sink(now.checked_sub(age).unwrap_or(now), &samples);
            }
        }
    }
    Ok(())
}

fn beep(
    tone: Tone,
    stop: &AtomicBool,
    mut sink: impl FnMut(Instant, &[i16]),
) -> Result<(), String> {
    const PACKET: u64 = 480;
    let rate = f64::from(AUDIO_RATE) * (1.0 + tone.drift_ppm / 1e6);
    let begin = Instant::now();
    let mut sample = 0u64;
    let at = |s: u64| begin + Duration::from_secs_f64(s as f64 / rate);
    while !stop.load(Ordering::Relaxed) {
        if tone.vanish_after.is_some_and(|d| begin.elapsed() >= d) {
            return Err("the test microphone was removed".into());
        }
        // a packet exists once its last sample has been "heard"
        thread::sleep(at(sample + PACKET).saturating_duration_since(Instant::now()));
        let packet: Vec<i16> = (sample..sample + PACKET)
            .flat_map(|s| {
                let t = at(s).saturating_duration_since(tone.epoch).as_secs_f64();
                let v = if at(s) >= tone.epoch && t.fract() < 0.1 {
                    ((t * std::f64::consts::TAU * 1000.0).sin() * 12_000.0) as i16
                } else {
                    0
                };
                [v, v]
            })
            .collect();
        sink(at(sample), &packet);
        sample += PACKET;
    }
    Ok(())
}
