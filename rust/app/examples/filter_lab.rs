use image::{Rgb, RgbImage};
use open_camera_effect_core::{EffectSettings, RgbFrame};
use std::{fs, path::PathBuf};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("work/test-artifacts/filter-contact-sheet.png"));
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }

    let fixtures = [synthetic_head(), geometric_shapes()];
    let treatments = [
        EffectSettings::default(),
        EffectSettings {
            brightness: 0.04,
            contrast: 1.12,
            saturation: 1.2,
            ..EffectSettings::default()
        },
        EffectSettings {
            monochrome: true,
            ..EffectSettings::default()
        },
        EffectSettings {
            mirror: true,
            ..EffectSettings::default()
        },
    ];
    let mut sheet = RgbImage::from_pixel(WIDTH * 4, HEIGHT * 2, Rgb([244, 241, 233]));
    for (row, fixture) in fixtures.into_iter().enumerate() {
        for (column, treatment) in treatments.iter().enumerate() {
            let mut processed = fixture.clone();
            processed.apply(*treatment);
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let from = ((y * WIDTH + x) * 3) as usize;
                    sheet.put_pixel(
                        column as u32 * WIDTH + x,
                        row as u32 * HEIGHT + y,
                        Rgb([
                            processed.pixels[from],
                            processed.pixels[from + 1],
                            processed.pixels[from + 2],
                        ]),
                    );
                }
            }
        }
    }
    sheet.save(&output)?;
    println!("Synthetic filter contact sheet: {}", output.display());
    Ok(())
}

fn synthetic_head() -> RgbFrame {
    let mut image = RgbImage::from_pixel(WIDTH, HEIGHT, Rgb([40, 57, 67]));
    fill_circle(&mut image, 160, 115, 87, Rgb([49, 37, 32]));
    fill_ellipse(&mut image, 160, 124, 66, 82, Rgb([210, 158, 120]));
    fill_ellipse(&mut image, 160, 65, 69, 38, Rgb([42, 31, 28]));
    fill_ellipse(&mut image, 132, 112, 7, 5, Rgb([32, 34, 36]));
    fill_ellipse(&mut image, 188, 112, 7, 5, Rgb([32, 34, 36]));
    fill_ellipse(&mut image, 160, 136, 7, 14, Rgb([180, 119, 90]));
    fill_ellipse(&mut image, 160, 161, 24, 5, Rgb([119, 48, 53]));
    fill_ellipse(&mut image, 135, 148, 8, 4, Rgb([226, 126, 109]));
    fill_ellipse(&mut image, 185, 148, 8, 4, Rgb([226, 126, 109]));
    frame_from_image(image)
}

fn geometric_shapes() -> RgbFrame {
    let mut image = RgbImage::from_pixel(WIDTH, HEIGHT, Rgb([248, 246, 239]));
    fill_circle(&mut image, 78, 78, 48, Rgb([221, 66, 55]));
    fill_rect(&mut image, 153, 30, 100, 95, Rgb([42, 125, 185]));
    for y in 142..215 {
        for x in 35..111 {
            if y >= 142 + (x - 35) / 2 && y <= 215 - (x - 35) / 2 {
                image.put_pixel(x, y, Rgb([61, 149, 102]));
            }
        }
    }
    fill_circle(&mut image, 192, 173, 43, Rgb([231, 175, 54]));
    fill_circle(&mut image, 192, 173, 21, Rgb([248, 246, 239]));
    frame_from_image(image)
}

fn frame_from_image(image: RgbImage) -> RgbFrame {
    RgbFrame::new(WIDTH, HEIGHT, image.into_raw()).expect("synthetic fixture is valid")
}

fn fill_rect(image: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: Rgb<u8>) {
    for y in y0..y1 {
        for x in x0..x1 {
            image.put_pixel(x, y, color);
        }
    }
}

fn fill_circle(image: &mut RgbImage, cx: i32, cy: i32, radius: i32, color: Rgb<u8>) {
    fill_ellipse(image, cx, cy, radius, radius, color);
}

fn fill_ellipse(image: &mut RgbImage, cx: i32, cy: i32, rx: i32, ry: i32, color: Rgb<u8>) {
    for y in (cy - ry).max(0)..=(cy + ry).min(HEIGHT as i32 - 1) {
        for x in (cx - rx).max(0)..=(cx + rx).min(WIDTH as i32 - 1) {
            let dx = (x - cx) as f32 / rx as f32;
            let dy = (y - cy) as f32 / ry as f32;
            if dx * dx + dy * dy <= 1.0 {
                image.put_pixel(x as u32, y as u32, color);
            }
        }
    }
}
