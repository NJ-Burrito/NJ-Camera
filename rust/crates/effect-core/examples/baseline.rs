//! Times the CPU path (`RgbFrame::apply`) on synthetic frames. Run with `--release`.
use open_camera_effect_core::{EffectSettings, RgbFrame};
use std::{hint::black_box, time::Instant};

fn main() {
    let settings = EffectSettings {
        brightness: 0.04,
        contrast: 1.12,
        saturation: 1.2,
        mirror: true,
        monochrome: false,
    };
    for (width, height) in [(1280u32, 720u32), (1920, 1080)] {
        let pixels: Vec<u8> = (0..width * height * 3)
            .map(|i| (i * 7 % 251) as u8)
            .collect();
        let source = RgbFrame::new(width, height, pixels).expect("sized frame");
        let mut times = Vec::new();
        for _ in 0..200 {
            let mut frame = source.clone();
            let start = Instant::now();
            frame.apply(black_box(settings));
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            black_box(&frame);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "cpu {width}x{height}: median {:.2} ms, p95 {:.2} ms",
            times[100], times[190]
        );
    }
}
