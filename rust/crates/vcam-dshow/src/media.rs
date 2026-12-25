//! The formats offered and their `AM_MEDIA_TYPE`.

use std::mem::ManuallyDrop;
use vcam_source::{Format, convert};
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Media::MediaFoundation::{
    AM_MEDIA_TYPE, FORMAT_VideoInfo, MEDIATYPE_Video, VIDEOINFOHEADER,
};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows_core::{GUID, Result};

/// YUV only: DirectShow RGB is bottom-up and no tested program needs it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    Nv12,
    I420,
    Yuy2,
}

impl Layout {
    pub const ALL: [Self; 3] = [Self::Nv12, Self::I420, Self::Yuy2];

    fn fourcc(self) -> u32 {
        u32::from_le_bytes(match self {
            Self::Nv12 => *b"NV12",
            Self::I420 => *b"I420",
            Self::Yuy2 => *b"YUY2",
        })
    }

    fn subtype(self) -> GUID {
        GUID::from_u128(u128::from(self.fourcc()) << 96 | 0x0000_0010_8000_00aa_0038_9b71)
    }

    fn bits(self) -> u16 {
        match self {
            Self::Yuy2 => 16,
            _ => 12,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Spec {
    pub layout: Layout,
    pub format: Format,
}

impl Spec {
    pub fn bytes(self) -> usize {
        let pixels = self.format.width as usize * self.format.height as usize;
        pixels * usize::from(self.layout.bits()) / 8
    }

    pub fn interval(self) -> i64 {
        10_000_000 / i64::from(self.format.fps.max(1))
    }

    /// Every type on offer, the size being fed first.
    pub fn all(fed: Option<Format>) -> Vec<Self> {
        let mut all = Vec::new();
        for format in Format::offered(fed) {
            all.extend(Layout::ALL.map(|layout| Self { layout, format }));
        }
        all
    }

    /// `picture` is tight NV12 of this size.
    pub fn write(self, picture: &[u8], out: &mut [u8]) {
        let (w, h) = (self.format.width as usize, self.format.height as usize);
        match self.layout {
            Layout::Nv12 => convert::copy_nv12(picture, w, out, w),
            Layout::I420 => convert::nv12_to_i420(picture, w, h, out),
            Layout::Yuy2 => convert::nv12_to_yuy2(picture, w, h, out),
        }
    }

    /// Fills `out`; the format block is the receiver's to free.
    pub fn fill(self, out: &mut AM_MEDIA_TYPE) -> Result<()> {
        let size = size_of::<VIDEOINFOHEADER>();
        // SAFETY: the block is allocated for exactly this header and zeroed.
        let header = unsafe {
            let block = CoTaskMemAlloc(size).cast::<VIDEOINFOHEADER>();
            if block.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            block.write_bytes(0, 1);
            &mut *block
        };
        let (w, h) = (self.format.width as i32, self.format.height as i32);
        header.AvgTimePerFrame = self.interval();
        header.dwBitRate = (self.bytes() as u32)
            .saturating_mul(8)
            .saturating_mul(self.format.fps);
        header.bmiHeader.biSize = size_of_val(&header.bmiHeader) as u32;
        header.bmiHeader.biWidth = w;
        header.bmiHeader.biHeight = h;
        header.bmiHeader.biPlanes = 1;
        header.bmiHeader.biBitCount = self.layout.bits();
        header.bmiHeader.biCompression = self.layout.fourcc();
        header.bmiHeader.biSizeImage = self.bytes() as u32;
        *out = AM_MEDIA_TYPE {
            majortype: MEDIATYPE_Video,
            subtype: self.layout.subtype(),
            bFixedSizeSamples: true.into(),
            bTemporalCompression: false.into(),
            lSampleSize: self.bytes() as u32,
            formattype: FORMAT_VideoInfo,
            pUnk: ManuallyDrop::new(None),
            cbFormat: size as u32,
            pbFormat: std::ptr::from_mut(header).cast(),
        };
        Ok(())
    }

    /// A newly allocated type, as `IEnumMediaTypes` and `IAMStreamConfig` return.
    pub fn allocate(self) -> Result<*mut AM_MEDIA_TYPE> {
        // SAFETY: allocated for one type, initialised before it is handed out.
        unsafe {
            let block = CoTaskMemAlloc(size_of::<AM_MEDIA_TYPE>()).cast::<AM_MEDIA_TYPE>();
            if block.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            block.write_bytes(0, 1);
            if let Err(e) = self.fill(&mut *block) {
                CoTaskMemFree(Some(block.cast()));
                return Err(e);
            }
            Ok(block)
        }
    }

    /// Reads a type somebody else built; anything unexpected is refused.
    ///
    /// # Safety
    /// `media` is null or points at an `AM_MEDIA_TYPE` whose format block has
    /// `cbFormat` readable bytes.
    pub unsafe fn parse(media: *const AM_MEDIA_TYPE) -> Option<Self> {
        // SAFETY: guaranteed by the caller.
        let media = unsafe { media.as_ref() }?;
        if media.majortype != MEDIATYPE_Video
            || media.formattype != FORMAT_VideoInfo
            || (media.cbFormat as usize) < size_of::<VIDEOINFOHEADER>()
            || media.pbFormat.is_null()
        {
            return None;
        }
        let layout = Layout::ALL
            .into_iter()
            .find(|l| l.subtype() == media.subtype)?;
        // SAFETY: the length was checked above.
        let header = unsafe { media.pbFormat.cast::<VIDEOINFOHEADER>().read_unaligned() };
        let interval = header.AvgTimePerFrame;
        let fps = if interval > 0 {
            ((10_000_000 + interval / 2) / interval).clamp(1, 120) as u32
        } else {
            30
        };
        let format = Format::new(
            u32::try_from(header.bmiHeader.biWidth).ok()?,
            header.bmiHeader.biHeight.unsigned_abs(),
            fps,
        );
        format.is_valid().then_some(Self { layout, format })
    }
}

/// Frees the format block of a type we filled into our own storage.
pub fn release(media: &mut AM_MEDIA_TYPE) {
    // SAFETY: allocated by `fill`.
    unsafe { CoTaskMemFree(Some(media.pbFormat.cast())) };
    media.pbFormat = std::ptr::null_mut();
    media.cbFormat = 0;
}
