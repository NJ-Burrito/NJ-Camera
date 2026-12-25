/// RGBA to NV12, BT.709 limited range. Width and height are even.
pub fn rgba_to_nv12(rgba: &[u8], width: usize, height: usize, nv12: &mut Vec<u8>) {
    nv12.resize(width * height * 3 / 2, 0);
    let (luma, chroma) = nv12.split_at_mut(width * height);
    for ((rows, y), uv) in rgba
        .chunks_exact(width * 8)
        .zip(luma.chunks_exact_mut(width * 2))
        .zip(chroma.chunks_exact_mut(width))
    {
        let (top, bottom) = rows.split_at(width * 4);
        let (y0, y1) = y.split_at_mut(width);
        for x in (0..width).step_by(2) {
            let mut sum = [0i32; 3];
            for (row, out) in [(top, &mut *y0), (bottom, &mut *y1)] {
                for i in x..x + 2 {
                    let [r, g, b] = [0, 1, 2].map(|c| i32::from(row[i * 4 + c]));
                    out[i] = (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16) as u8;
                    sum[0] += r;
                    sum[1] += g;
                    sum[2] += b;
                }
            }
            let [r, g, b] = sum;
            uv[x] = (((-26 * r - 86 * g + 112 * b + 512) >> 10) + 128) as u8;
            uv[x + 1] = (((112 * r - 102 * g - 10 * b + 512) >> 10) + 128) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn primaries_land_on_bt709() {
        let mut out = Vec::new();
        for (rgb, yuv) in [
            ([255, 0, 0], [63, 102, 240]),
            ([0, 0, 255], [32, 240, 118]),
            ([255, 255, 255], [235, 128, 128]),
        ] {
            let pixel = [rgb[0], rgb[1], rgb[2], 255];
            super::rgba_to_nv12(&pixel.repeat(4), 2, 2, &mut out);
            for (got, want) in [out[0], out[4], out[5]].into_iter().zip(yuv) {
                assert!(got.abs_diff(want) <= 1, "{rgb:?}: {out:?}");
            }
        }
    }
}
