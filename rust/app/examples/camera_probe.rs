use nokhwa::{
    Camera,
    pixel_format::RgbFormat,
    query,
    utils::{ApiBackend, RequestedFormat, RequestedFormatType},
};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let requested_name = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    let devices = query(ApiBackend::MediaFoundation)?;
    println!("Media Foundation devices: {}", devices.len());
    for device in devices {
        let name = device.human_name();
        if !requested_name.is_empty() && !name.to_lowercase().contains(&requested_name) {
            continue;
        }
        println!("Device: {name} ({:?})", device.index());
        let request = RequestedFormat::new::<RgbFormat>(RequestedFormatType::None);
        let mut camera = match Camera::with_backend(
            device.index().clone(),
            request,
            ApiBackend::MediaFoundation,
        ) {
            Ok(camera) => camera,
            Err(error) => {
                println!("Could not initialize a decodable mode: {error}");
                continue;
            }
        };
        let mut formats = camera.compatible_camera_formats()?;
        formats.sort_by_key(|format| {
            (
                format.frame_rate(),
                format.resolution().x() * format.resolution().y(),
            )
        });
        println!("Supported camera modes (FPS, then resolution):");
        for format in &formats {
            println!("  {format}");
        }
        let realtime = formats
            .iter()
            .filter(|format| format.frame_rate() >= 24)
            .max_by_key(|format| {
                (
                    u64::from(format.resolution().x()) * u64::from(format.resolution().y()),
                    format.frame_rate(),
                )
            })
            .copied();
        let selected = realtime.or_else(|| {
            formats
                .iter()
                .max_by_key(|format| {
                    (
                        format.frame_rate(),
                        u64::from(format.resolution().x()) * u64::from(format.resolution().y()),
                    )
                })
                .copied()
        });
        let Some(selected) = selected else {
            println!("No capture modes were reported.");
            continue;
        };
        let exact = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Exact(selected));
        camera.set_camera_requset(exact)?;
        println!("Selected: {}", camera.camera_format());
        camera.open_stream()?;
        let capture_started = Instant::now();
        let mut raw_frames = Vec::with_capacity(6);
        for _ in 0..6 {
            raw_frames.push(camera.frame()?);
        }
        let capture_elapsed = capture_started.elapsed();
        let decode_started = Instant::now();
        let mut decoded = None;
        for frame in raw_frames {
            decoded = Some(frame.decode_image::<RgbFormat>()?);
        }
        let decode_elapsed = decode_started.elapsed();
        let decoded = decoded.expect("six frames were decoded");
        let (min, max) = decoded
            .as_raw()
            .iter()
            .fold((u8::MAX, u8::MIN), |(min, max), value| {
                (min.min(*value), max.max(*value))
            });
        println!(
            "Six frames OK: {}x{}, RGB range {min}..{max}; capture {:.1} FPS, decode {:.1} FPS",
            decoded.width(),
            decoded.height(),
            6.0 / capture_elapsed.as_secs_f32(),
            6.0 / decode_elapsed.as_secs_f32()
        );
        camera.stop_stream()?;
        return Ok(());
    }
    Err(format!("No Media Foundation camera matched '{requested_name}'").into())
}
