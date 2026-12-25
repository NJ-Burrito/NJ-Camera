//! `styles <out.png> <photo>`: every style and one colour table, each drawn at 1280x720 and at
//! 1920x1080 and shown at the same size, so that the two can be compared.
use std::fmt::Write as _;

use open_camera_effect_core::{
    framing::Framing,
    pack2::{Stack, StackItem},
    picture::PictureSettings,
};
use open_camera_render::{Frame, Library, Renderer, Scene};

const TILE: (u32, u32) = (480, 270);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: styles <out.png> <photo>")?;
    let photo = image::open(args.next().ok_or("no photo")?)?.to_rgb8();

    // A warm-and-teal table, read the way a person's own file is.
    let dir = std::env::temp_dir().join("oc-styles-sheet");
    std::fs::create_dir_all(&dir)?;
    let mut table = String::from("LUT_3D_SIZE 17\n");
    for i in 0..17_u32 * 17 * 17 {
        let [r, g, b] = [i % 17, i / 17 % 17, i / 289].map(|v| v as f32 / 16.0);
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let s = |v: f32| v * v * (3.0 - 2.0 * v);
        writeln!(
            table,
            "{} {} {}",
            s(r) + 0.10 * (luma - 0.45),
            s(g),
            s(b) - 0.12 * (luma - 0.45)
        )?;
    }
    std::fs::write(dir.join("teal.cube"), table)?;
    let mut library = Library::builtin();
    library.load_pack(
        r#"{"format_version":2,"id":"s","name":"s","author":"s","effects":[{"id":"sheet-lut",
            "name":"l","description":"d","layers":[{"type":"lut","file":"teal.cube"}]}]}"#,
        Some(&dir),
    )?;

    let mut ids = vec!["original".to_owned(), "sheet-lut".to_owned()];
    ids.extend(
        library
            .effects()
            .iter()
            .filter(|e| e.category == "Style")
            .map(|e| e.id.clone()),
    );
    let mut renderer = Renderer::headless()?;
    println!("{}", renderer.adapter());
    let rows = (ids.len() as u32).div_ceil(2);
    let mut sheet = image::RgbaImage::from_pixel(
        TILE.0 * 4 + 12,
        (TILE.1 + 6) * rows,
        image::Rgba([255, 0, 128, 255]),
    );
    for (i, id) in ids.iter().enumerate() {
        let stack = Stack {
            items: (id != "original")
                .then(|| StackItem::new(id))
                .into_iter()
                .collect(),
        };
        for (n, (width, height)) in [(1280_u32, 720_u32), (1920, 1080)].into_iter().enumerate() {
            // The photo's head and shoulders in the middle of a plain room.
            let mut frame = image::RgbImage::from_fn(width, height, |x, y| {
                image::Rgb([
                    60 + (x * 120 / width) as u8,
                    90 + (y * 90 / height) as u8,
                    130 - (x / (width / 8) % 2) as u8 * 40,
                ])
            });
            let w = height * photo.width() / photo.height();
            let person =
                image::imageops::resize(&photo, w, height, image::imageops::FilterType::Triangle);
            image::imageops::replace(&mut frame, &person, i64::from((width - w) / 2), 0);
            renderer.render(
                &library,
                &Frame {
                    rgb: &frame,
                    width,
                    height,
                },
                &Scene {
                    faces: &[],
                    mask: None,
                    stack: &stack,
                    framing: &Framing::default(),
                    picture: &PictureSettings::default(),
                    // A moment when the glitch has slipped.
                    time: 2.6,
                },
            )?;
            let (rgba, w, h) = renderer.read_rgba()?;
            let drawn = image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or("tile size")?;
            let tile = image::imageops::resize(
                &drawn,
                TILE.0,
                TILE.1,
                image::imageops::FilterType::Triangle,
            );
            let x = (i as u32 % 2) * (TILE.0 * 2 + 12) + n as u32 * TILE.0;
            let y = (i as u32 / 2) * (TILE.1 + 6);
            image::imageops::replace(&mut sheet, &tile, i64::from(x), i64::from(y));
        }
        println!("tile {i} {id}");
    }
    sheet.save(&out)?;
    Ok(())
}
