#[path = "../src/camera_output.rs"]
mod camera_output;

use camera_output::CameraOutput;
use open_camera_effect_core::RgbFrame;
use std::{thread, time::Duration};

fn main() -> Result<(), String> {
    let (width, height) = (640, 480);
    let mut output = CameraOutput::start(width, height, 30)?;
    for frame_number in 0..150u32 {
        let mut pixels = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                let band = ((x / 80 + frame_number / 10) % 3) as u8;
                let colors = [[230, 40, 40], [40, 220, 60], [40, 80, 230]];
                pixels.extend_from_slice(&colors[band as usize]);
                let _ = y;
            }
        }
        output.send(&RgbFrame {
            width,
            height,
            pixels,
        })?;
        thread::sleep(Duration::from_millis(33));
    }
    Ok(())
}
