//! `bench <face-photo> [effect-id]...`: time per frame on synthetic frames with one face in them.
//! Ids given are timed at 1080p against "nothing worn", and nothing else is.
use std::time::Instant;

use open_camera_effect_core::{
    EffectSettings, RgbFrame,
    framing::Framing,
    pack2::{Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_face::{Face, Segmenter, Tracker};
use open_camera_render::{Frame, Library, Renderer, Scene};

const FRAMES: usize = 300;
const WARMUP: usize = 30;

/// A textured room with the photo's head and shoulders in the middle.
fn frame(photo: &image::RgbImage, width: u32, height: u32) -> Vec<u8> {
    let mut out = image::RgbImage::from_fn(width, height, |x, y| {
        let v = ((x * 7 + y * 13) % 97) as u8;
        image::Rgb([
            90 + v / 2,
            100 + ((x / 64 + y / 64) % 2) as u8 * 50,
            120 + v / 3,
        ])
    });
    let w = height * photo.width() / photo.height();
    let small = image::imageops::resize(photo, w, height, image::imageops::FilterType::Triangle);
    image::imageops::replace(&mut out, &small, i64::from((width - w) / 2), 0);
    out.into_raw()
}

fn time(label: &str, mut step: impl FnMut(usize)) {
    let mut times = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES + WARMUP {
        let start = Instant::now();
        step(i);
        if i >= WARMUP {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "| {label} | {:.2} | {:.2} |",
        times[FRAMES / 2],
        times[FRAMES * 95 / 100]
    );
}

fn stack(ids: &[&str]) -> Stack {
    Stack {
        items: ids.iter().map(|id| StackItem::new(*id)).collect(),
    }
}

/// Each effect on a 1080p frame with the face and the mask already known.
fn effects_alone(
    photo: &image::RgbImage,
    ids: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let (width, height) = (1920, 1080);
    let rgb = frame(photo, width, height);
    let faces = Tracker::new()?.track(&rgb, width, height, 0.0)?.to_vec();
    let mask = Segmenter::new()?.segment(&rgb, width, height)?.clone();
    let library = Library::builtin();
    let mut renderer = Renderer::headless()?;
    println!("adapter: {}", renderer.adapter());
    println!("\n| Effect | median ms | p95 ms |\n| --- | --- | --- |");
    for id in std::iter::once("").chain(ids.iter().map(String::as_str)) {
        let worn = stack(&[id][usize::from(id.is_empty())..]);
        let label = if id.is_empty() { "nothing worn" } else { id };
        time(label, |i| {
            let scene = Scene {
                faces: &faces,
                mask: Some(&mask),
                stack: &worn,
                framing: &Framing::default(),
                picture: &PictureSettings::default(),
                time: 100.0 + i as f64 / 30.0,
            };
            let input = Frame {
                rgb: &rgb,
                width,
                height,
            };
            renderer.render(&library, &input, &scene).unwrap();
            renderer.read_rgba().unwrap();
        });
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let photo = image::open(std::env::args().nth(1).ok_or("usage: bench <face-photo>")?)?.to_rgb8();
    let asked: Vec<String> = std::env::args().skip(2).collect();
    if !asked.is_empty() {
        return effects_alone(&photo, &asked);
    }
    let mut library = Library::builtin();
    let color = EffectSettings {
        brightness: 0.04,
        contrast: 1.12,
        saturation: 1.2,
        mirror: true,
        monochrome: false,
    };
    library.load_pack(
        r#"{"format_version":1,"id":"bench","name":"b","author":"b","effects":[
          {"id":"bench-color","name":"c","description":"c","settings":
           {"brightness":0.04,"contrast":1.12,"saturation":1.2,"mirror":true}}]}"#,
        None,
    )?;
    // The largest table a person can add: 65 points a side.
    let dir = std::env::temp_dir().join("oc-bench-lut");
    std::fs::create_dir_all(&dir)?;
    let mut table = String::from("LUT_3D_SIZE 65\n");
    for i in 0..65_u32 * 65 * 65 {
        let [r, g, b] = [i % 65, i / 65 % 65, i / 4225].map(|v| f64::from(v) / 64.0);
        std::fmt::Write::write_fmt(&mut table, format_args!("{r:.6} {g:.6} {b:.6}\n"))?;
    }
    println!("65-point table: {} bytes of text", table.len());
    std::fs::write(dir.join("big.cube"), &table)?;
    let started = Instant::now();
    library.load_pack(
        r#"{"format_version":2,"id":"l","name":"l","author":"l","effects":[{"id":"bench-lut",
            "name":"l","description":"l","layers":[{"type":"lut","file":"big.cube"}]}]}"#,
        Some(&dir),
    )?;
    println!(
        "read in {:.0} ms; kept and on the card: {} bytes each",
        started.elapsed().as_secs_f64() * 1000.0,
        65 * 65 * 65 * 4
    );
    // The layers of their own, one effect each.
    std::fs::write(
        dir.join("edge.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><rect x="2" y="2" width="156" height="86" rx="8" fill="none" stroke="#fff" stroke-width="3"/></svg>"##,
    )?;
    let layers = [
        ("bench-frame", r#"{"type":"overlay","art":"edge.svg"}"#),
        (
            "bench-badge",
            r#"{"type":"overlay","art":"edge.svg","anchor":"top_right"}"#,
        ),
        (
            "bench-tag",
            r#"{"type":"text","text":"Name Surname\nWhat I do","plate":[0,0,0,160]}"#,
        ),
        (
            "bench-tone",
            r#"{"type":"background_tone","dim":0.4,"saturation":0.2}"#,
        ),
        ("bench-light", r#"{"type":"face_light","side":0.5}"#),
    ]
    .map(|(id, layer)| {
        format!(r#"{{"id":"{id}","name":"n","description":"d","layers":[{layer}]}}"#)
    });
    library.load_pack(
        &format!(
            r#"{{"format_version":2,"id":"new","name":"n","author":"n","effects":[{}]}}"#,
            layers.join(",")
        ),
        Some(&dir),
    )?;
    let mut tracker = Tracker::new()?;
    let mut segmenter = Segmenter::new()?;
    let mut renderer = Renderer::headless()?;
    println!("adapter: {}", renderer.adapter());
    let framing = Framing::default();
    let manual = PictureSettings::default();
    let auto = PictureSettings::auto();
    let full_stack = stack(&[
        "sunset-shore",
        "big-eyes",
        "freckles",
        "round-glasses",
        "crown",
        "love-breath",
        "golden-hour",
    ]);

    for (width, height) in [(1280_u32, 720_u32), (1920, 1080)] {
        let rgb = frame(&photo, width, height);
        let faces: Vec<Face> = tracker.track(&rgb, width, height, 0.0)?.to_vec();
        assert_eq!(faces.len(), 1, "the face must be found");
        let mask = segmenter.segment(&rgb, width, height)?.clone();
        println!("\n### {width}x{height}\n\n| Step | median ms | p95 ms |\n| --- | --- | --- |");
        let input = Frame {
            rgb: &rgb,
            width,
            height,
        };
        let cpu = RgbFrame::new(width, height, rgb.clone()).map_err(|e| format!("{e:?}"))?;
        time("CPU path, colour + mirror", |_| {
            let mut f = cpu.clone();
            f.apply(color);
            std::hint::black_box(&f);
        });
        time("face tracking alone", |i| {
            tracker.track(&rgb, width, height, i as f64 / 30.0).unwrap();
        });
        time("person mask alone", |_| {
            segmenter.segment(&rgb, width, height).unwrap();
        });
        let mut run = |label: &str,
                       stack: &Stack,
                       picture: &PictureSettings,
                       track: bool,
                       segment: bool,
                       read: bool| {
            time(label, |i| {
                let at = i as f64 / 30.0;
                let tracked;
                let faces = if track {
                    tracked = tracker.track(&rgb, width, height, at).unwrap();
                    tracked
                } else {
                    &faces
                };
                let segmented;
                let mask = if segment {
                    segmented = segmenter.segment(&rgb, width, height).unwrap();
                    segmented
                } else {
                    &mask
                };
                let mut shown = faces.to_vec();
                shown[0].mouth_open = 1.0;
                let scene = Scene {
                    faces: &shown,
                    mask: Some(mask),
                    stack,
                    framing: &framing,
                    picture,
                    time: at,
                };
                renderer.render(&library, &input, &scene).unwrap();
                if read {
                    renderer.read_rgba().unwrap();
                } else {
                    renderer.wait();
                }
            });
        };
        run(
            "colour + mirror, RGBA read back",
            &stack(&["bench-color"]),
            &manual,
            false,
            false,
            true,
        );
        run(
            "**tracking + glasses, RGBA read back**",
            &stack(&["round-glasses"]),
            &manual,
            true,
            false,
            true,
        );
        run(
            "tracking + glasses, texture only",
            &stack(&["round-glasses"]),
            &manual,
            true,
            false,
            false,
        );
        run(
            "tracking + mask + new background, read back",
            &stack(&["sunset-shore"]),
            &manual,
            true,
            true,
            true,
        );
        run(
            "tracking + mask + 7 stacked + all auto, read back",
            &full_stack,
            &auto,
            true,
            true,
            true,
        );

        for id in ["bench-lut", "style-comic", "style-neon", "style-pixelate"] {
            run(
                &format!("{id}, read back"),
                &stack(&[id]),
                &manual,
                false,
                false,
                true,
            );
        }
        for id in [
            "bench-frame",
            "bench-badge",
            "bench-tag",
            "bench-tone",
            "bench-light",
            "tiger",
            "big-face",
            "round-glasses",
        ] {
            run(
                &format!("{id}, read back"),
                &stack(&[id]),
                &manual,
                false,
                false,
                true,
            );
        }
        // Tracking and the mask as well: these layers need them.
        for id in ["big-face", "bench-light", "bench-tone", "round-glasses"] {
            run(
                &format!("tracking + mask + {id}, read back"),
                &stack(&[id]),
                &manual,
                true,
                true,
                true,
            );
        }
        run(
            "nothing worn, read back",
            &Stack::default(),
            &manual,
            false,
            false,
            true,
        );

        // What an app gets when tracking has its own thread: the landmarks are one frame old.
        let glasses = stack(&["round-glasses"]);
        time("tracking on its own thread + glasses, read back", |i| {
            let at = i as f64 / 30.0;
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    tracker.track(&rgb, width, height, at).unwrap();
                });
                let scene = Scene {
                    faces: &faces,
                    mask: None,
                    stack: &glasses,
                    framing: &framing,
                    picture: &manual,
                    time: at,
                };
                renderer.render(&library, &input, &scene).unwrap();
                renderer.read_rgba().unwrap();
            });
        });

        let ids: Vec<&str> = library
            .effects()
            .iter()
            .map(|e| e.id.as_str())
            .take(24)
            .collect();
        let scene = Scene {
            faces: &faces,
            mask: Some(&mask),
            stack: &stack(&["round-glasses"]),
            framing: &framing,
            picture: &manual,
            time: 0.0,
        };
        renderer.render(&library, &input, &scene)?;
        renderer.thumbnails(&library, &ids, 24)?;
        renderer.wait();
        for budget in [6, 12, 24] {
            time(
                &format!("thumbnails, 24 visible at 200 px, {budget} redrawn per call"),
                |_| {
                    renderer.thumbnails(&library, &ids, budget).unwrap();
                    renderer.wait();
                },
            );
        }
        time("thumbnails, 12 per call, processor time only", |_| {
            renderer.thumbnails(&library, &ids, 12).unwrap();
        });
        renderer.wait();
    }

    let rgb = frame(&photo, 1920, 1080);
    let faces = tracker.track(&rgb, 1920, 1080, 0.0)?.to_vec();
    println!(
        "\n### 1920x1080 camera, 3840x2160 output\n\n| Step | median ms | p95 ms |\n| --- | --- | --- |"
    );
    let framing = Framing {
        output: Some((3840, 2160)),
        ..Framing::default()
    };
    time("glasses, RGBA read back", |_| {
        let scene = Scene {
            faces: &faces,
            mask: None,
            stack: &stack(&["round-glasses"]),
            framing: &framing,
            picture: &manual,
            time: 0.0,
        };
        let input = Frame {
            rgb: &rgb,
            width: 1920,
            height: 1080,
        };
        renderer.render(&library, &input, &scene).unwrap();
        renderer.read_rgba().unwrap();
    });
    Ok(())
}
