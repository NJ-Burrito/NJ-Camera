//! Pixel work: RGBA to NV12 (BT.601, limited range), fitting one NV12 frame into
//! another size, and NV12 to the two output layouts.

use crate::Fit;

/// `src` is tightly packed RGBA, `dst` is tightly packed NV12. Alpha is ignored.
pub fn rgba_to_nv12(src: &[u8], width: usize, height: usize, dst: &mut [u8]) {
    if width < 2 || height < 2 || src.len() < width * height * 4 {
        return;
    }
    let Some((luma, chroma)) = dst.split_at_mut_checked(width * height) else {
        return;
    };
    let rows = src.chunks_exact(width * 8);
    let luma = luma.chunks_exact_mut(width * 2);
    let chroma = chroma.chunks_exact_mut(width);
    for ((src, luma), chroma) in rows.zip(luma).zip(chroma) {
        let (top, bottom) = src.split_at(width * 4);
        let (y_top, y_bottom) = luma.split_at_mut(width);
        let blocks = top
            .as_chunks::<8>()
            .0
            .iter()
            .zip(bottom.as_chunks::<8>().0.iter())
            .zip(y_top.as_chunks_mut::<2>().0.iter_mut())
            .zip(y_bottom.as_chunks_mut::<2>().0.iter_mut())
            .zip(chroma.as_chunks_mut::<2>().0.iter_mut());
        for ((((a, b), ya), yb), uv) in blocks {
            let mut sum = [0i32; 3];
            let pixels = a
                .as_chunks::<4>()
                .0
                .iter()
                .chain(b.as_chunks::<4>().0.iter());
            for (p, y) in pixels.zip(ya.iter_mut().chain(yb.iter_mut())) {
                let &[r, g, b, _] = p;
                let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                *y = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
                sum = [sum[0] + r, sum[1] + g, sum[2] + b];
            }
            let [r, g, b] = sum.map(|v| (v + 2) / 4);
            let [u, v] = uv;
            *u = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            *v = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// The largest even-sided `aw`:`ah` rectangle centred in `w` x `h`.
fn centred(w: usize, h: usize, aw: usize, ah: usize) -> Rect {
    let even = |v: usize| (v & !1).max(2);
    let (rw, rh) = if w * ah > h * aw {
        (even(h * aw / ah), h)
    } else {
        (w, even(w * ah / aw))
    };
    Rect {
        x: ((w - rw.min(w)) / 2) & !1,
        y: ((h - rh.min(h)) / 2) & !1,
        w: rw.min(w),
        h: rh.min(h),
    }
}

/// Which source rectangle goes to which destination rectangle.
fn placement(sw: usize, sh: usize, dw: usize, dh: usize, fit: Fit) -> (Rect, Rect) {
    let whole = |w, h| Rect { x: 0, y: 0, w, h };
    match fit {
        Fit::Fill => (centred(sw, sh, dw, dh), whole(dw, dh)),
        Fit::Letterbox => (whole(sw, sh), centred(dw, dh, sw, sh)),
    }
}

/// Bilinear resize of one plane. Rectangles and strides count samples of `N` bytes.
fn scale<const N: usize>(
    src: &[u8],
    src_width: usize,
    from: Rect,
    dst: &mut [u8],
    dst_width: usize,
    to: Rect,
) {
    let rows = dst.chunks_exact_mut(dst_width * N).skip(to.y).take(to.h);
    let line = |y: usize| src.get((from.y + y) * src_width * N..)?.get(from.x * N..);
    // Position in 16.16 fixed point, sampling at pixel centres.
    let at = |i: usize, from: usize, to: usize| {
        // In u64: this passes 32 bits at ordinary picture sizes.
        let p = (((2 * i as u64 + 1) * from as u64) << 15) / to as u64;
        let p = p.saturating_sub(1 << 15) as usize;
        let first = (p >> 16).min(from - 1);
        (first, (first + 1).min(from - 1), ((p >> 8) & 255) as u32)
    };
    for (y, row) in rows.enumerate() {
        let (y0, y1, fy) = at(y, from.h, to.h);
        let (Some(a), Some(b)) = (line(y0), line(y1)) else {
            return;
        };
        let Some(row) = row.get_mut(to.x * N..(to.x + to.w) * N) else {
            return;
        };
        if from.w == to.w && fy == 0 {
            if let Some(a) = a.get(..row.len()) {
                row.copy_from_slice(a);
            }
            continue;
        }
        for (x, out) in row.as_chunks_mut::<N>().0.iter_mut().enumerate() {
            let (x0, x1, fx) = at(x, from.w, to.w);
            for (c, out) in out.iter_mut().enumerate() {
                let get = |s: &[u8], x: usize| u32::from(s.get(x * N + c).copied().unwrap_or(0));
                let top = get(a, x0) * (256 - fx) + get(a, x1) * fx;
                let bottom = get(b, x0) * (256 - fx) + get(b, x1) * fx;
                *out = ((top * (256 - fy) + bottom * fy + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

/// Puts an NV12 frame into an NV12 frame of any other even size without stretching.
pub fn fit_nv12(
    src: &[u8],
    (sw, sh): (usize, usize),
    dst: &mut [u8],
    (dw, dh): (usize, usize),
    fit: Fit,
) {
    let (Some((sy, suv)), Some((dy, duv))) = (
        src.split_at_checked(sw * sh),
        dst.split_at_mut_checked(dw * dh),
    ) else {
        return;
    };
    if sw < 2 || sh < 2 || dw < 2 || dh < 2 {
        return;
    }
    let (from, to) = placement(sw, sh, dw, dh, fit);
    if fit == Fit::Letterbox {
        dy.fill(16);
        duv.fill(128);
    }
    let half = |r: Rect| Rect {
        x: r.x / 2,
        y: r.y / 2,
        w: r.w / 2,
        h: r.h / 2,
    };
    scale::<1>(sy, sw, from, dy, dw, to);
    scale::<2>(suv, sw / 2, half(from), duv, dw / 2, half(to));
}

/// Copies tight NV12 into a locked buffer with `pitch` bytes per row.
pub fn copy_nv12(src: &[u8], width: usize, dst: &mut [u8], pitch: usize) {
    if width == 0 || pitch < width {
        return;
    }
    for (from, to) in src.chunks_exact(width).zip(dst.chunks_mut(pitch)) {
        if let Some(to) = to.get_mut(..width) {
            to.copy_from_slice(from);
        }
    }
}

/// Converts tight NV12 into top-down BGRX with `pitch` bytes per row.
pub fn nv12_to_bgra(src: &[u8], width: usize, height: usize, dst: &mut [u8], pitch: usize) {
    let Some((luma, chroma)) = src.split_at_checked(width * height) else {
        return;
    };
    if width == 0 || pitch < width * 4 {
        return;
    }
    let chroma_rows = chroma.chunks_exact(width).flat_map(|r| [r, r]);
    let rows = luma.chunks_exact(width).zip(chroma_rows);
    for ((luma, chroma), out) in rows.zip(dst.chunks_mut(pitch)) {
        let uv = chroma.as_chunks::<2>().0.iter().flat_map(|p| [p, p]);
        for ((&y, uv), px) in luma
            .iter()
            .zip(uv)
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            let &[u, v] = uv;
            let c = 298 * (i32::from(y) - 16) + 128;
            let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
            let byte = |v: i32| (v >> 8).clamp(0, 255) as u8;
            px.copy_from_slice(&[
                byte(c + 516 * d),
                byte(c - 100 * d - 208 * e),
                byte(c + 409 * e),
                255,
            ]);
        }
    }
}

/// Tight NV12 to tight I420 (planes Y, U, V).
pub fn nv12_to_i420(src: &[u8], width: usize, height: usize, dst: &mut [u8]) {
    let luma = width * height;
    let (Some((y, uv)), Some((out_y, out_uv))) =
        (src.split_at_checked(luma), dst.split_at_mut_checked(luma))
    else {
        return;
    };
    let Some((u, v)) = out_uv.split_at_mut_checked(luma / 4) else {
        return;
    };
    out_y.copy_from_slice(y);
    for ((pair, u), v) in uv.as_chunks::<2>().0.iter().zip(u).zip(v) {
        [*u, *v] = *pair;
    }
}

/// Tight NV12 to tight YUY2; each chroma row serves two picture rows.
pub fn nv12_to_yuy2(src: &[u8], width: usize, height: usize, dst: &mut [u8]) {
    let Some((luma, chroma)) = src.split_at_checked(width * height) else {
        return;
    };
    if width == 0 {
        return;
    }
    let chroma = chroma.chunks_exact(width).flat_map(|r| [r, r]);
    let rows = luma.chunks_exact(width).zip(chroma);
    for ((y, uv), out) in rows.zip(dst.chunks_exact_mut(width * 2)) {
        let pairs = y.as_chunks::<2>().0.iter().zip(uv.as_chunks::<2>().0);
        for ((y, uv), px) in pairs.zip(out.as_chunks_mut::<4>().0) {
            *px = [y[0], uv[0], y[1], uv[1]];
        }
    }
}

/// The picture shown while the app is not feeding: a dim blue-grey field with a ring.
pub fn still(width: usize, height: usize, dst: &mut [u8]) {
    let Some((luma, chroma)) = dst.split_at_mut_checked(width * height) else {
        return;
    };
    if width == 0 || height == 0 {
        return;
    }
    let radius = width.min(height) as i64 / 6;
    for (y, row) in luma.chunks_exact_mut(width).enumerate() {
        let base = 34 + (y * 26 / height) as u8;
        for (x, out) in row.iter_mut().enumerate() {
            let dx = x as i64 - width as i64 / 2;
            let dy = y as i64 - height as i64 / 2;
            let d = (dx * dx + dy * dy).isqrt();
            let ring = (d - radius).abs() < (radius / 12).max(2);
            *out = if ring { 120 } else { base };
        }
    }
    for uv in chroma.as_chunks_mut::<2>().0.iter_mut() {
        uv.copy_from_slice(&[136, 122]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
        let rgba: Vec<u8> = [rgb[0], rgb[1], rgb[2], 255].repeat(w * h);
        let mut nv12 = vec![0; w * h * 3 / 2];
        rgba_to_nv12(&rgba, w, h, &mut nv12);
        nv12
    }

    #[test]
    fn primaries_convert_and_come_back() {
        for (rgb, yuv) in [
            ([255, 255, 255], [235, 128, 128]),
            ([0, 0, 0], [16, 128, 128]),
            ([255, 0, 0], [82, 90, 240]),
            ([0, 0, 255], [41, 240, 110]),
        ] {
            let f = solid(4, 4, rgb);
            assert_eq!([f[0], f[16], f[17]], yuv);
            let mut bgra = vec![0; 4 * 4 * 4];
            nv12_to_bgra(&f, 4, 4, &mut bgra, 16);
            for (got, want) in [bgra[2], bgra[1], bgra[0]].iter().zip(rgb) {
                assert!(got.abs_diff(want) <= 3, "{rgb:?} gave {bgra:?}");
            }
        }
    }

    #[test]
    fn placement_keeps_the_aspect_ratio() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        // Landscape into portrait.
        let (from, to) = placement(1280, 720, 720, 1280, Fit::Fill);
        assert_eq!((from, to), (r(438, 0, 404, 720), r(0, 0, 720, 1280)));
        let (from, to) = placement(1280, 720, 720, 1280, Fit::Letterbox);
        assert_eq!((from, to), (r(0, 0, 1280, 720), r(0, 438, 720, 404)));
        assert_eq!(
            placement(640, 480, 640, 480, Fit::Fill).0,
            r(0, 0, 640, 480)
        );
    }

    #[test]
    fn letterbox_has_black_bars_and_fill_has_none() {
        let white = solid(64, 36, [255, 255, 255]);
        let mut out = vec![0; 36 * 64 * 3 / 2];
        fit_nv12(&white, (64, 36), &mut out, (36, 64), Fit::Letterbox);
        assert_eq!((out[0], out[32 * 36 + 18]), (16, 235));
        fit_nv12(&white, (64, 36), &mut out, (36, 64), Fit::Fill);
        assert!(out[..36 * 64].iter().all(|&y| y == 235));
        assert!(out[36 * 64..].iter().all(|&c| c == 128));
    }

    #[test]
    fn same_size_is_an_exact_copy_and_padding_is_left_alone() {
        let src: Vec<u8> = (0..8 * 4 * 3 / 2).map(|v| v as u8).collect();
        let mut out = vec![0; src.len()];
        fit_nv12(&src, (8, 4), &mut out, (8, 4), Fit::Fill);
        assert_eq!(out, src);
        let mut padded = vec![7; 10 * 6];
        copy_nv12(&src, 8, &mut padded, 10);
        assert_eq!((&padded[10..18], padded[18]), (&src[8..16], 7));
    }

    /// Real picture sizes: the positions overflow 32-bit arithmetic here.
    #[test]
    fn large_frames_scale_correctly_on_32_bit_too() {
        let (w, h) = (1280, 720);
        // A horizontal luma ramp with flat chroma.
        let mut src = vec![128; w * h * 3 / 2];
        for (i, y) in src[..w * h].iter_mut().enumerate() {
            *y = (i % w * 255 / (w - 1)) as u8;
        }
        let mut same = vec![0; src.len()];
        fit_nv12(&src, (w, h), &mut same, (w, h), Fit::Fill);
        assert_eq!(same, src);
        let mut small = vec![0; 640 * 480 * 3 / 2];
        fit_nv12(&src, (w, h), &mut small, (640, 480), Fit::Letterbox);
        // 640x360 picture between 60-line bars, left and right edges intact.
        for row in [60, 240, 418] {
            let line = &small[row * 640..][..640];
            assert!(line[0] <= 2 && line[639] >= 253, "row {row}: {line:?}");
            assert!(line.is_sorted());
        }
        assert_eq!((small[0], small[479 * 640]), (16, 16));
    }

    #[test]
    fn planar_and_packed_layouts() {
        // 2x2: four luma samples, one chroma pair.
        let src = [1, 2, 3, 4, 10, 20];
        let mut i420 = [0; 6];
        nv12_to_i420(&src, 2, 2, &mut i420);
        assert_eq!(i420, [1, 2, 3, 4, 10, 20]);
        let mut yuy2 = [0; 8];
        nv12_to_yuy2(&src, 2, 2, &mut yuy2);
        assert_eq!(yuy2, [1, 10, 2, 20, 3, 10, 4, 20]);
    }

    #[test]
    fn short_buffers_do_nothing() {
        let mut small = [0; 4];
        rgba_to_nv12(&[0; 4], 64, 64, &mut small);
        fit_nv12(&[0; 4], (64, 64), &mut small, (64, 64), Fit::Fill);
        nv12_to_bgra(&[0; 4], 64, 64, &mut small, 256);
        still(64, 64, &mut small);
        assert_eq!(small, [0; 4]);
    }
}
