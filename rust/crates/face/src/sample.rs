//! Cuts a rotated square or rectangle out of an RGB frame into a model input.

/// Maps model-input pixels to frame pixels: a centre, a size in the frame and an angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub centre: [f32; 2],
    pub size: [f32; 2],
    /// Radians, clockwise on screen.
    pub angle: f32,
}

impl Region {
    /// Frame position of a point given as fractions (0..1) of the region.
    pub fn frame_point(&self, u: f32, v: f32) -> [f32; 2] {
        let (sin, cos) = self.angle.sin_cos();
        let (x, y) = ((u - 0.5) * self.size[0], (v - 0.5) * self.size[1]);
        [
            self.centre[0] + x * cos - y * sin,
            self.centre[1] + x * sin + y * cos,
        ]
    }

    /// Bilinear sample into `out` (`width * height * 3` floats). Outside the frame is black.
    /// Each channel is `byte * scale + bias`.
    pub fn sample(
        &self,
        rgb: &[u8],
        frame: (usize, usize),
        (width, height): (usize, usize),
        (scale, bias): (f32, f32),
        out: &mut Vec<f32>,
    ) {
        out.clear();
        out.reserve(width * height * 3);
        let origin = self.frame_point(0.5 / width as f32, 0.5 / height as f32);
        let right = self.frame_point(1.5 / width as f32, 0.5 / height as f32);
        let down = self.frame_point(0.5 / width as f32, 1.5 / height as f32);
        let dx = [right[0] - origin[0], right[1] - origin[1]];
        let dy = [down[0] - origin[0], down[1] - origin[1]];
        let (fw, fh) = frame;
        for row in 0..height {
            for column in 0..width {
                let x = origin[0] + dx[0] * column as f32 + dy[0] * row as f32 - 0.5;
                let y = origin[1] + dx[1] * column as f32 + dy[1] * row as f32 - 0.5;
                if x < -0.5 || y < -0.5 || x > fw as f32 - 0.5 || y > fh as f32 - 0.5 {
                    out.extend_from_slice(&[bias; 3]);
                    continue;
                }
                let (x, y) = (x.max(0.0), y.max(0.0));
                let (x0, y0) = (x as usize, y as usize);
                let (x1, y1) = ((x0 + 1).min(fw - 1), (y0 + 1).min(fh - 1));
                let (tx, ty) = (x - x0 as f32, y - y0 as f32);
                for c in 0..3 {
                    let p = |x: usize, y: usize| rgb[(y * fw + x) * 3 + c] as f32;
                    let top = p(x0, y0) + (p(x1, y0) - p(x0, y0)) * tx;
                    let bottom = p(x0, y1) + (p(x1, y1) - p(x0, y1)) * tx;
                    out.push((top + (bottom - top) * ty) * scale + bias);
                }
            }
        }
    }
}
