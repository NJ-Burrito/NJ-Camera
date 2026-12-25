//! "Open Camera" media source, loaded by the Windows Camera Frame Server, plus the
//! frame format and shared-memory protocol it shares with `vcam-host`.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)
)]

pub mod convert;
pub mod feed;
pub mod shared;

/// The DirectShow filter's class, registered by `vcam-host` and `vcam-dshow`.
pub const FILTER_CLSID: u128 = 0x6f1d3c10_8b52_4e0e_9a57_2c5b7a41d9e3;
pub const FILTER_CLSID_STRING: &str = "{6F1D3C10-8B52-4E0E-9A57-2C5B7A41D9E3}";

#[cfg(all(windows, feature = "mf-server"))]
mod com;
#[cfg(all(windows, feature = "mf-server"))]
pub use com::{CLSID, CLSID_STRING, FORMAT_ATTRIBUTES};

/// One output format. Width and height are even (NV12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Room for 2560x1440, 1920x1920 and everything smaller.
pub const MAX_PIXELS: u32 = 1920 * 1920;

impl Format {
    pub const DEFAULT: Self = Self::new(1280, 720, 30);
    pub const SIZES: [(u32, u32); 6] = [
        (1280, 720),
        (1920, 1080),
        (640, 480),
        (1080, 1920),
        (720, 1280),
        (1080, 1080),
    ];
    pub const RATES: [u32; 3] = [30, 60, 24];

    pub const fn new(width: u32, height: u32, fps: u32) -> Self {
        Self { width, height, fps }
    }

    pub fn is_valid(self) -> bool {
        let side = |v: u32| (64..=4096).contains(&v) && v.is_multiple_of(2);
        side(self.width)
            && side(self.height)
            && self.width * self.height <= MAX_PIXELS
            && (1..=120).contains(&self.fps)
    }

    /// Bytes of one NV12 frame.
    pub fn nv12_len(self) -> usize {
        self.width as usize * self.height as usize * 3 / 2
    }

    /// Every offered format, the user's own first so that readers default to it.
    pub fn offered(custom: Option<Self>) -> Vec<Self> {
        let first = custom.filter(|f| f.is_valid()).unwrap_or(Self::DEFAULT);
        let mut all = vec![first];
        for (width, height) in Self::SIZES {
            for fps in Self::RATES {
                let f = Self::new(width, height, fps);
                if f != first {
                    all.push(f);
                }
            }
        }
        all
    }
}

/// How a frame is put into a reader's size when the aspect ratios differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fit {
    /// Cover the whole picture and crop what overflows.
    #[default]
    Fill,
    /// Show the whole frame with black bars.
    Letterbox,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_formats_are_valid_and_custom_comes_first() {
        let custom = Format::new(1234, 700, 50);
        let all = Format::offered(Some(custom));
        assert_eq!(all[0], custom);
        assert_eq!(all.len(), 19);
        assert!(all.iter().all(|f| f.is_valid()));
        assert_eq!(Format::offered(None).len(), 18);
        assert_eq!(
            Format::offered(Some(Format::new(3, 3, 0)))[0],
            Format::DEFAULT
        );
        assert!(!Format::new(3840, 2160, 30).is_valid());
    }
}
