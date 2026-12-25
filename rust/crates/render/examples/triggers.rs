//! `triggers <folder> [fps]`: what the face in each picture of a folder measures, and when the
//! triggers go on. With a rate the pictures are one film; without, each stands alone.
use open_camera_effect_core::pack2::Trigger;
use open_camera_face::Tracker;
use open_camera_render::Follow;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().ok_or("usage: triggers <folder> [fps]")?;
    let fps: Option<f32> = args.next().and_then(|v| v.parse().ok());
    let mut files: Vec<_> = std::fs::read_dir(&folder)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png"))
        .collect();
    files.sort();
    let mut tracker = Tracker::new()?;
    let mut follows = [Follow::default(); 3];
    let watched = [Trigger::Smile, Trigger::BrowsUp, Trigger::Tilt];
    let mut fired = [0; 3];
    for (i, path) in files.iter().enumerate() {
        let picture = image::open(path)?.to_rgb8();
        let (w, h) = picture.dimensions();
        if fps.is_none() {
            tracker.reset();
        }
        let dt = 1.0 / fps.unwrap_or(30.0);
        let faces = tracker.track(&picture, w, h, i as f64 * f64::from(dt))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some(f) = faces.first() else {
            println!("{name} none");
            continue;
        };
        let mut on = String::new();
        if fps.is_some() {
            let values = [f.smile, [f.brows, 0.0], [f.pose.roll, 0.0]];
            for ((follow, trigger), (value, count)) in follows
                .iter_mut()
                .zip(watched)
                .zip(values.into_iter().zip(&mut fired))
            {
                let was = follow.on();
                follow.step(trigger, value, dt);
                *count += i32::from(follow.on() && !was);
                if follow.on() {
                    on += &format!(" {trigger:?}");
                }
            }
        }
        println!(
            "{name} faces {} yaw {:.0} pitch {:.0} roll {:.0} width {:.0} smile {:.3} {:.3} brows {:.3}{on}",
            faces.len(),
            f.pose.yaw.to_degrees(),
            f.pose.pitch.to_degrees(),
            f.pose.roll.to_degrees(),
            (f.landmarks[454][0] - f.landmarks[234][0]).abs(),
            f.smile[0],
            f.smile[1],
            f.brows,
        );
    }
    if fps.is_some() {
        println!(
            "went on: smile {} brows {} tilt {} in {} pictures",
            fired[0],
            fired[1],
            fired[2],
            files.len()
        );
    }
    Ok(())
}
