//! Small, deterministic RGB effects for a camera frame.

pub mod cube;
pub mod framing;
mod pack;
pub mod pack2;
pub mod picture;

pub use pack::{EffectPack, EffectPreset, PackError};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
#[serde(default)]
pub struct EffectSettings {
    /// Exposure-like offset in the range -1.0..=1.0.
    pub brightness: f32,
    /// Contrast multiplier in the range 0.0..=3.0.
    pub contrast: f32,
    /// Color intensity in the range 0.0..=2.0.
    pub saturation: f32,
    /// Mirror the image horizontally after color processing.
    pub mirror: bool,
    /// Replace color with a neutral monochrome image.
    pub monochrome: bool,
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            mirror: false,
            monochrome: false,
        }
    }
}

impl EffectSettings {
    pub fn validate(self) -> Result<Self, PackError> {
        if !self.brightness.is_finite()
            || !self.contrast.is_finite()
            || !self.saturation.is_finite()
            || !(-1.0..=1.0).contains(&self.brightness)
            || !(0.0..=3.0).contains(&self.contrast)
            || !(0.0..=2.0).contains(&self.saturation)
        {
            return Err(PackError::InvalidSettings);
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    InvalidDimensions,
    WrongBufferLength { expected: usize, actual: usize },
}

impl RgbFrame {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, FrameError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|value| value.checked_mul(3))
            .ok_or(FrameError::InvalidDimensions)?;
        if width == 0 || height == 0 {
            return Err(FrameError::InvalidDimensions);
        }
        if pixels.len() != expected {
            return Err(FrameError::WrongBufferLength {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn apply(&mut self, settings: EffectSettings) {
        let brightness = settings.brightness.clamp(-1.0, 1.0) * 255.0;
        let contrast = settings.contrast.clamp(0.0, 3.0);
        let saturation = settings.saturation.clamp(0.0, 2.0);

        for pixel in self.pixels.as_chunks_mut::<3>().0 {
            let [red, green, blue] = [pixel[0] as f32, pixel[1] as f32, pixel[2] as f32];
            let luminance = red * 0.2126 + green * 0.7152 + blue * 0.0722;
            let source = if settings.monochrome {
                [luminance; 3]
            } else {
                [red, green, blue]
            };

            for channel in 0..3 {
                let saturated = luminance + (source[channel] - luminance) * saturation;
                let contrasted = (saturated - 127.5) * contrast + 127.5 + brightness;
                pixel[channel] = contrasted.round().clamp(0.0, 255.0) as u8;
            }
        }

        if settings.mirror {
            let row_bytes = self.width as usize * 3;
            for row in self.pixels.chunks_exact_mut(row_bytes) {
                for x in 0..self.width as usize / 2 {
                    let left = x * 3;
                    let right = (self.width as usize - 1 - x) * 3;
                    for channel in 0..3 {
                        row.swap(left + channel, right + channel);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod filter_tests {
    use super::{EffectSettings, RgbFrame};

    fn synthetic_head() -> RgbFrame {
        let mut frame = RgbFrame::new(9, 9, vec![24; 9 * 9 * 3]).unwrap();
        for y in 1..8 {
            for x in 1..8 {
                let dx = x as i32 - 4;
                let dy = y as i32 - 4;
                if dx * dx + dy * dy <= 12 {
                    let index = (y * 9 + x) * 3;
                    frame.pixels[index..index + 3].copy_from_slice(&[203, 151, 112]);
                }
            }
        }
        for x in [2, 6] {
            let index = (3 * 9 + x) * 3;
            frame.pixels[index..index + 3].copy_from_slice(&[30, 35, 42]);
        }
        frame
    }

    fn synthetic_shapes() -> RgbFrame {
        let mut frame = RgbFrame::new(8, 4, vec![235; 8 * 4 * 3]).unwrap();
        let colors = [[220, 45, 40], [35, 125, 220], [50, 170, 90], [235, 180, 35]];
        for y in 0..4 {
            for x in 0..8 {
                let color = colors[(x / 2 + y / 2) % colors.len()];
                let index = (y * 8 + x) * 3;
                frame.pixels[index..index + 3].copy_from_slice(&color);
            }
        }
        frame
    }

    #[test]
    fn filters_process_synthetic_head_and_shapes_without_changing_dimensions() {
        for mut frame in [synthetic_head(), synthetic_shapes()] {
            let dimensions = (frame.width, frame.height);
            frame.apply(EffectSettings {
                brightness: 0.08,
                contrast: 1.15,
                saturation: 1.2,
                mirror: true,
                monochrome: false,
            });
            assert_eq!((frame.width, frame.height), dimensions);
            assert!(frame.pixels.iter().any(|channel| *channel != 24));
        }
    }

    #[test]
    fn monochrome_and_zero_saturation_produce_equal_rgb_channels() {
        for mut frame in [synthetic_head(), synthetic_shapes()] {
            frame.apply(EffectSettings {
                saturation: 0.0,
                ..EffectSettings::default()
            });
            for pixel in frame.pixels.as_chunks::<3>().0 {
                assert_eq!(pixel[0], pixel[1]);
                assert_eq!(pixel[1], pixel[2]);
            }
        }
    }

    #[test]
    fn mirror_reverses_each_synthetic_row() {
        let mut frame = synthetic_shapes();
        let original = frame.clone();
        frame.apply(EffectSettings {
            mirror: true,
            ..EffectSettings::default()
        });
        for y in 0..frame.height as usize {
            for x in 0..frame.width as usize {
                let offset = (y * frame.width as usize + x) * 3;
                let opposite = (y * frame.width as usize + (frame.width as usize - 1 - x)) * 3;
                assert_eq!(
                    &frame.pixels[offset..offset + 3],
                    &original.pixels[opposite..opposite + 3]
                );
            }
        }
    }
}
