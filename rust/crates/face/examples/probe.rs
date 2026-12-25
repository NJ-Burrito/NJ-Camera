//! `probe <image>...`: what is found in each picture and how long it takes.
use std::time::Instant;

use open_camera_face::{Segmenter, Tracker};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    {
        let mut tracker = Tracker::new()?;
        let mut segmenter = Segmenter::new()?;
        for path in std::env::args().skip(1) {
            let image = image::open(&path)?.to_rgb8();
            let (w, h) = image.dimensions();
            tracker.reset();
            let mut times = Vec::new();
            let mut seg = Vec::new();
            let mut found = Vec::new();
            for i in 0..60 {
                let start = Instant::now();
                let faces = tracker.track(&image, w, h, f64::from(i) / 30.0)?;
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                found = faces
                    .iter()
                    .map(|f| (f.pose, f.mouth_open, f.blink, f.landmarks[1]))
                    .collect();
                let start = Instant::now();
                segmenter.segment(&image, w, h)?;
                seg.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            seg.sort_by(f64::total_cmp);
            println!(
                "{w}x{h} {path}: track median {:.2} ms p95 {:.2}, segment median {:.2} ms, {} face(s)",
                times[30],
                times[57],
                seg[30],
                found.len()
            );
            for f in found {
                println!(
                    "  pose {:?} mouth {:.2} blink {:?} nose {:?}",
                    f.0, f.1, f.2, f.3
                );
            }
        }
    }
    Ok(())
}
