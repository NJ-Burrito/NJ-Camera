//! A moving test picture: red, green, blue and white corners (orientation and
//! channel order), a yellow circle (stretching) and a sweeping bar (change).

use std::time::{Duration, Instant};
use vcam_host::{Camera, Fit, Format};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

/// Share of all processor time in use since the previous call.
fn load(last: &mut (u64, u64)) -> u64 {
    let (mut idle, mut kernel, mut user) = Default::default();
    // SAFETY: three out parameters. Kernel time includes idle time.
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return 0;
    }
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    let now = (ticks(idle), ticks(kernel) + ticks(user));
    let (idle, total) = (now.0 - last.0, now.1 - last.1);
    *last = now;
    100 * total.saturating_sub(idle) / total.max(1)
}

pub fn run(
    formats: &[Format],
    fit: Fit,
    seconds: Option<u64>,
    filter_only: bool,
) -> Result<(), String> {
    let (&format, extra) = formats.split_first().ok_or("no format")?;
    let (w, h) = (format.width as usize, format.height as usize);
    let mut camera = if filter_only {
        Camera::start_filter_only(format)?
    } else {
        Camera::start(format)?
    };
    camera.set_fit(fit);
    if !filter_only {
        camera.set_extra(extra)?;
    }
    println!("feeding {w}x{h} at {} fps, {fit:?}", format.fps);
    let mut frame = vec![0u8; w * h * 4];
    draw_background(&mut frame, w, h);
    let background = frame.clone();
    let start = Instant::now();
    let interval = Duration::from_secs(1) / format.fps;
    let mut due = start;
    let (mut n, mut spent) = (0usize, Duration::ZERO);
    let (mut times, mut mark, mut marked) = ((0, 0), start, 0);
    load(&mut times);
    while seconds.is_none_or(|s| start.elapsed() < Duration::from_secs(s)) {
        frame.copy_from_slice(&background);
        let x = (n * w / 90) % (w - w / 40);
        fill(&mut frame, w, x, h * 4 / 5, w / 40, h / 10, [255, 0, 255]);
        let before = Instant::now();
        camera.push_rgba(&frame)?;
        spent += before.elapsed();
        n += 1;
        let since = mark.elapsed();
        if since >= Duration::from_secs(2) {
            println!(
                "  t+{:.0}s {:.1} fps, machine load {}%",
                start.elapsed().as_secs_f64(),
                (n - marked) as f64 / since.as_secs_f64(),
                load(&mut times)
            );
            (mark, marked) = (Instant::now(), n);
        }
        due += interval;
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    println!(
        "pushed {n} frames in {:.1} s ({:.1} fps), {:.2} ms per push",
        start.elapsed().as_secs_f64(),
        n as f64 / start.elapsed().as_secs_f64(),
        spent.as_secs_f64() * 1000.0 / n.max(1) as f64
    );
    Ok(())
}

fn fill(frame: &mut [u8], width: usize, x: usize, y: usize, w: usize, h: usize, rgb: [u8; 3]) {
    for row in frame.chunks_exact_mut(width * 4).skip(y).take(h) {
        for px in row.as_chunks_mut::<4>().0.iter_mut().skip(x).take(w) {
            px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
}

fn draw_background(frame: &mut [u8], w: usize, h: usize) {
    fill(frame, w, 0, 0, w, h, [70, 70, 70]);
    let c = w.min(h) / 6;
    fill(frame, w, 0, 0, c, c, [255, 0, 0]);
    fill(frame, w, w - c, 0, c, c, [0, 255, 0]);
    fill(frame, w, 0, h - c, c, c, [0, 0, 255]);
    fill(frame, w, w - c, h - c, c, c, [255, 255, 255]);
    let r = (w.min(h) / 4) as isize;
    for (i, px) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let dx = (i % w) as isize - w as isize / 2;
        let dy = (i / w) as isize - h as isize / 2;
        if dx * dx + dy * dy <= r * r {
            px.copy_from_slice(&[255, 255, 0, 255]);
        }
    }
}
