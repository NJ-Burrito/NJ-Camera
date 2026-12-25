//! Turns SVG or PNG art into premultiplied RGBA pixels with mip levels.

use resvg::{tiny_skia, usvg};

/// Art files from a pack may not be bigger than this.
pub const MAX_ART_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIDE: u32 = 2048;

pub struct Art {
    pub width: u32,
    pub height: u32,
    /// Level 0 first, each half the size of the one before.
    pub levels: Vec<Vec<u8>>,
}

/// `side` is the longer side an SVG is drawn at.
pub fn rasterize(name: &str, data: &[u8], side: u32) -> Result<Art, String> {
    let pixmap = if name.to_ascii_lowercase().ends_with(".png") {
        // The size in the header is checked before the decoder reserves memory for it.
        let side = |at: usize| {
            data.get(at..at + 4)
                .map_or(0, |b| u32::from_be_bytes(b.try_into().expect("four bytes")))
        };
        if side(16) > MAX_SIDE || side(20) > MAX_SIDE {
            return Err(format!("{name}: larger than {MAX_SIDE} px"));
        }
        let pixmap = tiny_skia::Pixmap::decode_png(data).map_err(|e| format!("{name}: {e}"))?;
        if pixmap.width() > MAX_SIDE || pixmap.height() > MAX_SIDE {
            return Err(format!("{name}: larger than {MAX_SIDE} px"));
        }
        pixmap
    } else {
        // An SVG must not pull in other files or addresses.
        let mut resolvers = usvg::Resolvers::default();
        resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
        // Nor carry a picture inside: its size is not limited by the file's.
        resolvers.image_href.resolve_data = Box::new(|_, _, _, _| None);
        let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers)
            .map_err(|e| format!("{name}: {e}"))?;
        let size = tree.size();
        let scale = side.min(MAX_SIDE) as f32 / size.width().max(size.height());
        let width = (size.width() * scale).round().max(1.0) as u32;
        let height = (size.height() * scale).round().max(1.0) as u32;
        let mut pixmap =
            tiny_skia::Pixmap::new(width, height).ok_or_else(|| format!("{name}: empty"))?;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        pixmap
    };
    Ok(with_mips(
        pixmap.width(),
        pixmap.height(),
        pixmap.data().to_vec(),
    ))
}

fn with_mips(width: u32, height: u32, data: Vec<u8>) -> Art {
    let mut levels = vec![data];
    let (mut w, mut h) = (width, height);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let above = &levels[levels.len() - 1];
        let mut next = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh {
            for x in 0..nw {
                let (x0, y0) = ((x * 2).min(w - 1), (y * 2).min(h - 1));
                let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                for c in 0..4 {
                    let at = |x: u32, y: u32| u32::from(above[((y * w + x) * 4 + c) as usize]);
                    next.push(((at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1) + 2) / 4) as u8);
                }
            }
        }
        levels.push(next);
        (w, h) = (nw, nh);
    }
    Art {
        width,
        height,
        levels,
    }
}
