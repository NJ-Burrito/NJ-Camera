//! Writes a counting picture with a flash each second and a beep at the flash, without any camera or
//! microphone. `record_test <file> <width> <height> <fps> <seconds> [options]`, `record_test mics <id>...`

use std::time::{Duration, Instant};

use open_camera_recorder::*;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes,
};

fn seconds(t: FILETIME) -> f64 {
    ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 1e7
}

/// CPU seconds of the whole process and of this thread, which only draws the pictures.
fn cpu() -> (f64, f64) {
    let [mut c, mut e, mut k, mut u] = [FILETIME::default(); 4];
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        let process = seconds(k) + seconds(u);
        let _ = GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u);
        (process, seconds(k) + seconds(u))
    }
}

fn fill(rgba: &mut [u8], width: usize, [x, y, w, h]: [usize; 4], colour: [u8; 3]) {
    for row in y..y + h {
        let line = &mut rgba[(row * width + x) * 4..(row * width + x + w) * 4];
        line.as_chunks_mut::<4>()
            .0
            .fill([colour[0], colour[1], colour[2], 255]);
    }
}

/// Seven-segment digits, `unit` pixels per stroke.
fn number(rgba: &mut [u8], width: usize, x: usize, y: usize, unit: usize, value: u64) {
    const DIGITS: [u8; 10] = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f];
    const BARS: [[usize; 4]; 7] = [
        [0, 0, 4, 1],
        [3, 0, 1, 4],
        [3, 3, 1, 4],
        [0, 6, 4, 1],
        [0, 3, 1, 4],
        [0, 0, 1, 4],
        [0, 3, 4, 1],
    ];
    for (place, digit) in format!("{value:04}").bytes().enumerate() {
        for (bit, bar) in BARS.iter().enumerate() {
            if DIGITS[usize::from(digit - b'0')] & (1 << bit) != 0 {
                let [bx, by, bw, bh] = bar.map(|n| n * unit);
                fill(
                    rgba,
                    width,
                    [x + place * 5 * unit + bx, y + by, bw, bh],
                    [255, 200, 0],
                );
            }
        }
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "mics" {
        for id in &args[1..] {
            println!("{id} -> {:?}", webcam_microphone(id));
        }
        return Ok(());
    }
    if args[0] == "meter" {
        let meter = LevelMeter::open(&Microphone {
            id: TEST_TONE.into(),
            name: "test".into(),
        })?;
        for _ in 0..24 {
            std::thread::sleep(Duration::from_millis(50));
            print!("{:.2} ", meter.level());
        }
        println!();
        return Ok(());
    }
    let n = |i: usize| {
        args[i]
            .parse::<u32>()
            .map_err(|e| format!("{}: {e}", args[i]))
    };
    let (width, height, fps, length) = (n(1)?, n(2)?, n(3)?, f64::from(n(4)?));
    let option = |name: &str, i: usize| {
        args.iter()
            .position(|a| a == name)
            .and_then(|p| args.get(p + i))
            .and_then(|v| v.parse::<f64>().ok())
    };
    let flag = |name: &str| args.iter().any(|a| a == name);
    let epoch = Instant::now();
    let microphone = (!flag("--no-sound")).then(|| Microphone {
        id: TEST_TONE.into(),
        name: "test tone".into(),
    });
    let recorder = Recorder::start_test(
        Settings {
            path: args[0].clone().into(),
            width,
            height,
            fps,
            microphone,
        },
        Test {
            epoch: Some(epoch),
            drift_ppm: option("--drift", 1).unwrap_or(0.0),
            vanish_after: option("--vanish", 1).map(Duration::from_secs_f64),
            disk_free: option("--disk-free", 1).map(|b| b as u64),
            software_encoder: flag("--software"),
        },
    )?;
    println!("encoder {:?}", recorder.encoder());

    let (w, h) = (width as usize, height as usize);
    let mut rgba = vec![0u8; w * h * 4];
    let (before, mut longest, mut report) = (cpu(), Duration::ZERO, 5.0);
    let mut frame = (epoch.elapsed().as_secs_f64() * f64::from(fps)).ceil() as u64;
    let began = Instant::now();
    let mut paused = false;
    let mut late = 0;
    loop {
        let due = epoch + Duration::from_secs_f64(frame as f64 / f64::from(fps));
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let at = Instant::now();
        let wall = at.duration_since(epoch).as_secs_f64();
        if wall >= length {
            break;
        }
        if option("--die", 1).is_some_and(|d| wall >= d) {
            println!(
                "killing this process at {wall:.2} s, status {:?}",
                recorder.status()
            );
            std::process::abort();
        }
        if let (Some(from), Some(len)) = (option("--pause", 1), option("--pause", 2)) {
            if !paused && wall >= from && wall < from + len {
                recorder.pause();
                paused = true;
            } else if paused && wall >= from + len {
                recorder.resume();
                paused = false;
            }
        }
        if (wall + 0.002).fract() < 0.1 {
            fill(&mut rgba, w, [0, 0, w, h], [255, 255, 255]);
        } else {
            fill(&mut rgba, w, [0, 0, w, h], [20, 24, 40]);
        }
        // red top left, green top right, blue bottom left: shows flips and swapped channels
        let mark = h / 10;
        fill(&mut rgba, w, [0, 0, mark, mark], [255, 0, 0]);
        fill(&mut rgba, w, [w - mark, 0, mark, mark], [0, 255, 0]);
        fill(&mut rgba, w, [0, h - mark, mark, mark], [0, 0, 255]);
        let unit = (h / 40).max(1);
        if w > 20 * unit {
            number(&mut rgba, w, (w - 20 * unit) / 2, h / 4, unit, wall as u64);
            number(
                &mut rgba,
                w,
                (w - 20 * unit) / 2,
                h / 2 + unit,
                unit,
                frame % u64::from(fps),
            );
        }
        let called = Instant::now();
        recorder.push_rgba(&rgba, at);
        longest = longest.max(called.elapsed());
        if wall >= report {
            report += if length > 120.0 { 60.0 } else { 5.0 };
            println!("at {wall:.0} s: {:?}", recorder.status());
        }
        let next = (frame + 1).max((epoch.elapsed().as_secs_f64() * f64::from(fps)) as u64);
        late += next - frame - 1;
        frame = next;
        if recorder.status().stopped.is_some() {
            break;
        }
    }
    let (after, ran) = (cpu(), began.elapsed().as_secs_f64());
    let status = recorder.status();
    let path = recorder.stop()?;
    println!("status {status:?}");
    println!("pictures this test was too late to draw: {late}");
    println!(
        "cpu: process {:.1}% of one core, of which drawing test pictures {:.1}%; longest push_rgba {:.1} ms",
        (after.0 - before.0) / ran * 100.0,
        (after.1 - before.1) / ran * 100.0,
        longest.as_secs_f64() * 1000.0
    );
    println!("wrote {}", path.display());
    Ok(())
}
