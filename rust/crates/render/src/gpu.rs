//! Thin helpers over wgpu: textures, the two bind group layouts' one shape, and passes.

use wgpu::*;

pub const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
pub const DEPTH: TextureFormat = TextureFormat::Depth32Float;

pub struct Tex {
    pub texture: Texture,
    pub view: TextureView,
    pub width: u32,
    pub height: u32,
}

pub fn texture(device: &Device, width: u32, height: u32, format: TextureFormat, mips: u32) -> Tex {
    let mut usage = TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
    if format != DEPTH {
        usage |= TextureUsages::COPY_SRC | TextureUsages::COPY_DST;
    }
    let texture = device.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    Tex {
        texture,
        view,
        width: width.max(1),
        height: height.max(1),
    }
}

pub fn write(
    queue: &Queue,
    tex: &Texture,
    level: u32,
    width: u32,
    height: u32,
    bytes: u32,
    data: &[u8],
) {
    queue.write_texture(
        TexelCopyTextureInfo {
            texture: tex,
            mip_level: level,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * bytes),
            rows_per_image: Some(height),
        },
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

pub fn copy(encoder: &mut CommandEncoder, from: &Tex, to: &Tex) {
    encoder.copy_texture_to_texture(
        from.texture.as_image_copy(),
        to.texture.as_image_copy(),
        from.texture.size(),
    );
}

/// One long-lived buffer that all passes of a submission share. Making a new buffer for
/// every pass costs milliseconds; this is filled on the processor and written once.
pub struct Arena {
    pub buffer: Buffer,
    data: Vec<u8>,
    align: usize,
}

impl Arena {
    pub fn new(device: &Device, size: u64, align: usize, usage: BufferUsages) -> Self {
        let buffer = device.create_buffer(&BufferDescriptor {
            label: None,
            size,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            data: Vec::new(),
            align,
        }
    }

    /// Where `data` will be, or `None` when the submission has filled the buffer.
    pub fn push(&mut self, data: &[u8]) -> Option<u64> {
        let at = self.data.len().next_multiple_of(self.align);
        if (at + data.len()) as u64 > self.buffer.size() {
            return None;
        }
        self.data.resize(at, 0);
        self.data.extend_from_slice(data);
        Some(at as u64)
    }

    /// Call before submitting the commands that use the offsets.
    pub fn flush(&mut self, queue: &Queue) {
        if !self.data.is_empty() {
            self.data.resize(self.data.len().next_multiple_of(4), 0);
            queue.write_buffer(&self.buffer, 0, &self.data);
            self.data.clear();
        }
    }
}

pub fn float_bytes(values: impl IntoIterator<Item = f32>) -> Vec<u8> {
    values.into_iter().flat_map(f32::to_le_bytes).collect()
}

/// Reads RGBA8 textures back to memory, reusing its buffers.
#[derive(Default)]
pub struct Readback {
    /// Free to be copied into.
    spare: Option<Buffer>,
    /// Asked for and not yet collected: the buffer, its submission and the picture's size.
    pending: Option<(Buffer, SubmissionIndex, u32, u32)>,
}

impl Readback {
    /// The texture's bytes, now: waits for the graphics card.
    pub fn read(
        &mut self,
        device: &Device,
        queue: &Queue,
        tex: &Tex,
        out: &mut Vec<u8>,
    ) -> Result<(), String> {
        // Anything asked for earlier is older than this and no longer wanted.
        self.collect(device, out)?;
        self.ask(device, queue, tex);
        self.collect(device, out).map(drop)
    }

    /// The bytes asked for last time, with their size, while the card goes on to copy this
    /// picture: one picture late, and no waiting for the work just sent.
    pub fn read_next<R>(
        &mut self,
        device: &Device,
        queue: &Queue,
        tex: &Tex,
        f: impl FnOnce(&[u8], u32, u32) -> R,
    ) -> Result<Option<R>, String> {
        // The earlier picture is used up before this one is asked for, so that one buffer
        // of a whole picture serves both.
        let got = match self.pending.take() {
            Some(before) => Some(lend(device, before, &mut self.spare, f)?),
            None => None,
        };
        self.ask(device, queue, tex);
        Ok(got)
    }

    /// The texture's bytes, now, without keeping a copy of them.
    pub fn read_with<R>(
        &mut self,
        device: &Device,
        queue: &Queue,
        tex: &Tex,
        f: impl FnOnce(&[u8], u32, u32) -> R,
    ) -> Result<R, String> {
        // Anything asked for earlier is older than this and no longer wanted.
        if let Some(old) = self.pending.take() {
            lend(device, old, &mut self.spare, |_, _, _| ())?;
        }
        self.ask(device, queue, tex);
        let pending = self.pending.take().expect("just asked");
        lend(device, pending, &mut self.spare, f)
    }

    fn ask(&mut self, device: &Device, queue: &Queue, tex: &Tex) {
        let size = u64::from(row(tex.width)) * u64::from(tex.height);
        let buffer = self
            .spare
            .take()
            .filter(|b| b.size() == size)
            .unwrap_or_else(|| {
                device.create_buffer(&BufferDescriptor {
                    label: None,
                    size,
                    usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            });
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            tex.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row(tex.width)),
                    rows_per_image: Some(tex.height),
                },
            },
            tex.texture.size(),
        );
        let index = queue.submit([encoder.finish()]);
        buffer.map_async(MapMode::Read, .., |_| {});
        self.pending = Some((buffer, index, tex.width, tex.height));
    }

    fn collect(
        &mut self,
        device: &Device,
        out: &mut Vec<u8>,
    ) -> Result<Option<(u32, u32)>, String> {
        match self.pending.take() {
            Some(pending) => take(device, pending, out, &mut self.spare).map(Some),
            None => Ok(None),
        }
    }
}

fn row(width: u32) -> u32 {
    (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn take(
    device: &Device,
    pending: (Buffer, SubmissionIndex, u32, u32),
    out: &mut Vec<u8>,
    spare: &mut Option<Buffer>,
) -> Result<(u32, u32), String> {
    lend(device, pending, spare, |bytes, width, height| {
        out.clear();
        out.extend_from_slice(bytes);
        (width, height)
    })
}

/// Shows the picture's bytes where the card left them; a copy is made only when its rows
/// are padded.
fn lend<R>(
    device: &Device,
    (buffer, index, width, height): (Buffer, SubmissionIndex, u32, u32),
    spare: &mut Option<Buffer>,
    f: impl FnOnce(&[u8], u32, u32) -> R,
) -> Result<R, String> {
    device
        .poll(PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })
        .map_err(|e| e.to_string())?;
    let result = {
        let mapped = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
        let (line, padded) = ((width * 4) as usize, row(width) as usize);
        if line == padded {
            f(&mapped[..line * height as usize], width, height)
        } else {
            let mut packed = Vec::with_capacity(line * height as usize);
            for full in mapped.chunks(padded) {
                packed.extend_from_slice(&full[..line]);
            }
            f(&packed, width, height)
        }
    };
    buffer.unmap();
    *spare = Some(buffer);
    Ok(result)
}
