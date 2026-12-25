//! The developer camera: a picture of an invented person (see `assets/demo/SOURCE.md`) that sways,
//! comes closer and now and then moves quickly, so that tracking has real work.
//!
//! `--feed <folder>` plays pictures of a head instead (`docs/sources.md` says which), for
//! what one portrait cannot show: a head that turns and tips.

use super::Mode;
use super::camera::Latest;
use open_camera_effect_core::RgbFrame;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

/// The demo's pictures made on a thread at the chosen rate, the way a camera delivers them.
pub struct Feed {
    pub latest: Arc<Mutex<Latest>>,
    pub mode: Mode,
    running: Arc<AtomicBool>,
}

impl Feed {
    pub fn start(mode: Mode, dark: bool, from: Option<&Path>, wake: Box<dyn Fn() + Send>) -> Self {
        let latest: Arc<Mutex<Latest>> = Arc::default();
        let running = Arc::new(AtomicBool::new(true));
        let (shared, keep) = (latest.clone(), running.clone());
        let demo = Demo::new(dark, from);
        let body = move || {
            let clock = Instant::now();
            let period = Duration::from_secs(1) / mode.fps.max(1);
            let mut next = Instant::now();
            while keep.load(Ordering::Relaxed) {
                let frame = demo.frame(clock.elapsed().as_secs_f32(), mode.width, mode.height);
                thread::sleep(next.saturating_duration_since(Instant::now()));
                next = (next + period).max(Instant::now());
                shared.lock().unwrap().put(frame);
                wake();
            }
        };
        // Named, so that its cost can be told apart from the program's own.
        let _ = thread::Builder::new()
            .name("demo-camera".into())
            .spawn(body);
        Self {
            latest,
            mode,
            running,
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

pub struct Demo {
    photo: image::RgbImage,
    dark: bool,
    /// The pictures of `--feed`, in the order of their names.
    frames: Vec<PathBuf>,
}

/// The rate `--feed`'s pictures were cut at.
const FEED_FPS: f32 = 30.0;

/// The JPEG and PNG files of a folder, by name.
fn pictures(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension().is_some_and(|e| {
                ["jpg", "jpeg", "png"]
                    .iter()
                    .any(|known| e.eq_ignore_ascii_case(known))
            })
        })
        .collect();
    found.sort();
    found
}

/// There and back again, so that the head never jumps when the pictures run out.
fn there_and_back(step: usize, count: usize) -> usize {
    let round = (2 * count).saturating_sub(2).max(1);
    let at = step % round;
    at.min(round - at)
}

/// What a webcam makes of a dim room with a bright window behind: the portrait at under a
/// quarter of its light with grain, and a white window beside the head.
fn darken(pixels: &mut [u8], width: u32, height: u32, t: f32) {
    let mut seed = (t * 1000.0) as u32 | 1;
    for (i, p) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let window = x > width / 25 && x < width * 3 / 10 && y > height / 12 && y < height * 3 / 5;
        for v in p {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let grain = (seed % 13) as i32 - 6;
            *v = if window {
                (240 + grain).clamp(0, 255) as u8
            } else {
                (i32::from(*v) * 2 / 9 + grain).clamp(0, 255) as u8
            };
        }
    }
}

impl Demo {
    pub fn new(dark: bool, from: Option<&Path>) -> Self {
        let photo = image::load_from_memory(include_bytes!("../../assets/demo/face.jpg"))
            .expect("the built-in demo picture decodes")
            .to_rgb8();
        let frames = from.map(pictures).unwrap_or_default();
        if let Some(folder) = from.filter(|_| frames.is_empty()) {
            eprintln!("No pictures in {}: the portrait stays.", folder.display());
        }
        Self {
            photo,
            dark,
            frames,
        }
    }

    pub fn frame(&self, t: f32, width: u32, height: u32) -> RgbFrame {
        // One picture at a time is read: all of them would be most of a gigabyte.
        let fed = (!self.frames.is_empty()).then(|| {
            let step = (t * FEED_FPS) as usize;
            let path = &self.frames[there_and_back(step, self.frames.len())];
            image::open(path).map(|i| i.to_rgb8())
        });
        let (photo, moved): (Cow<image::RgbImage>, bool) = match fed {
            Some(Ok(picture)) => (Cow::Owned(picture), false),
            _ => (Cow::Borrowed(&self.photo), true),
        };
        let (pw, ph) = (photo.width() as f32, photo.height() as f32);
        let sway = [(t * 0.9).sin() * 0.035, (t * 1.4).sin() * 0.015];
        // Every seven seconds: a quick step to the side and back.
        let phase = t % 7.0;
        let jerk = if (5.0..5.8).contains(&phase) {
            ((phase - 5.0) / 0.8 * std::f32::consts::PI).sin() * 0.11
        } else {
            0.0
        };
        // Photo pixels per picture pixel: 820 photo rows make the picture, with room above
        // the head for a hat. What lies outside the photo is its own mirror image.
        // A head of `--feed` moves by itself: its picture only fills the frame.
        let (k, center) = if moved {
            (
                820.0 / height as f32 / (1.0 + (t * 0.5).sin() * 0.04),
                [pw / 2.0 - (sway[0] + jerk) * pw, ph * 0.29 - sway[1] * ph],
            )
        } else {
            let k = (pw / width as f32).min(ph / height as f32);
            (k, [pw / 2.0, ph / 2.0])
        };
        let reflect = |v: f32, last: f32| (last - (last - v.abs()).abs()).clamp(0.0, last);
        let raw = photo.as_raw();
        let stride = pw as usize * 3;
        let mut pixels = vec![0; width as usize * height as usize * 3];
        // Where each column of the picture comes from is the same for every row.
        let columns: Vec<(usize, u32)> = (0..width)
            .map(|x| {
                let at = reflect(center[0] + (x as f32 - width as f32 / 2.0) * k, pw - 2.0);
                (at as usize * 3, (at.fract() * 256.0) as u32)
            })
            .collect();
        for (y, row) in pixels.chunks_exact_mut(width as usize * 3).enumerate() {
            let sy = reflect(center[1] + (y as f32 - height as f32 / 2.0) * k, ph - 2.0);
            let (y0, fy) = (sy as usize, (sy.fract() * 256.0) as u32);
            let top = &raw[y0 * stride..][..stride];
            let low = &raw[(y0 + 1) * stride..][..stride];
            for (px, &(at, fx)) in row.as_chunks_mut::<3>().0.iter_mut().zip(&columns) {
                for (c, p) in px.iter_mut().enumerate() {
                    let a = u32::from(top[at + c]) * (256 - fx) + u32::from(top[at + 3 + c]) * fx;
                    let b = u32::from(low[at + c]) * (256 - fx) + u32::from(low[at + 3 + c]) * fx;
                    *p = ((a * (256 - fy) + b * fy) >> 16) as u8;
                }
            }
        }
        if self.dark {
            darken(&mut pixels, width, height, t);
        }
        RgbFrame {
            width,
            height,
            pixels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fed_pictures_run_there_and_back() {
        let order: Vec<usize> = (0..8).map(|s| there_and_back(s, 4)).collect();
        assert_eq!(order, [0, 1, 2, 3, 2, 1, 0, 1]);
        assert_eq!(there_and_back(5, 1), 0);
    }

    #[test]
    fn a_folder_of_pictures_is_played_in_place_of_the_portrait() {
        let folder = std::env::temp_dir().join("open-camera-feed-test");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, shade) in [("b.png", 200u8), ("a.png", 100)] {
            let picture = image::RgbImage::from_pixel(64, 48, image::Rgb([shade; 3]));
            picture.save(folder.join(name)).unwrap();
        }
        std::fs::write(folder.join("notes.txt"), "not a picture").unwrap();
        let demo = Demo::new(false, Some(&folder));
        assert_eq!(demo.frame(0.0, 32, 32).pixels[0], 100);
        assert_eq!(demo.frame(1.5 / FEED_FPS, 32, 32).pixels[0], 200);
    }
}
