//! The renderer: frame + faces + mask + stack in, a texture (and bytes) out.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex, PoisonError},
};

use open_camera_effect_core::{
    cube::Cube,
    framing::{Framing, FramingError, Mapping},
    pack2::{Anchor, Blend, Layer, Origin, Stack, StackItem, StyleKind, Trigger},
    picture::{PictureAuto, PictureSettings, PictureValues},
};
use open_camera_face::{Face, Mask};

use crate::{
    art,
    gpu::{self, FORMAT, Readback, Tex, float_bytes},
    library::Library,
    pipes::{Mesh, Pipes},
    scene::{self, Head, SpriteShape, Vertex, Warp},
    text,
    trigger::Follow,
};

/// A camera frame, RGB8.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub rgb: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// What to draw on it.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub faces: &'a [Face],
    /// Needed by background effects only.
    pub mask: Option<&'a Mask>,
    pub stack: &'a Stack,
    pub framing: &'a Framing,
    pub picture: &'a PictureSettings,
    /// Seconds on a steadily rising clock.
    pub time: f64,
}

#[derive(Debug)]
pub enum RenderError {
    Frame,
    Framing(FramingError),
    Gpu(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frame => write!(f, "frame size does not match its buffer"),
            Self::Framing(e) => write!(f, "framing: {e:?}"),
            Self::Gpu(message) => write!(f, "graphics: {message}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// A picture being worked on: two textures to swap between, plus helpers of the same size.
struct Canvas {
    pair: [Tex; 2],
    current: usize,
    /// Quarter size, for blurring; made when an effect first blurs.
    small: OnceCell<[Tex; 2]>,
    /// Made when something is first drawn on a head.
    depth: OnceCell<Tex>,
}

impl Canvas {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let full = || gpu::texture(device, width, height, FORMAT, 1);
        Self {
            pair: [full(), full()],
            current: 0,
            small: OnceCell::new(),
            depth: OnceCell::new(),
        }
    }

    fn small(&self, device: &wgpu::Device) -> &[Tex; 2] {
        let (w, h) = self.size();
        self.small
            .get_or_init(|| [0, 1].map(|_| gpu::texture(device, w / 4, h / 4, FORMAT, 1)))
    }

    fn depth(&self, device: &wgpu::Device) -> &Tex {
        let (w, h) = self.size();
        self.depth
            .get_or_init(|| gpu::texture(device, w, h, gpu::DEPTH, 1))
    }

    fn size(&self) -> (u32, u32) {
        (self.pair[0].width, self.pair[0].height)
    }

    fn now(&self) -> &Tex {
        &self.pair[self.current]
    }

    fn next(&self) -> &Tex {
        &self.pair[1 - self.current]
    }
}

/// What a layer needs to know about the picture it is applied to.
struct Context {
    heads: Vec<Head>,
    /// Canvas pixel -> camera pixel.
    to_source: [f32; 6],
    content: [f32; 4],
    source: (f32, f32),
    time: f64,
    /// Set for stills and previews, where nobody opens their mouth on cue.
    force_trigger: bool,
    /// Something bent or flipped the picture, so it no longer lies over the one before any
    /// effect.
    moved: bool,
}

/// The order layers are drawn in, whatever effect they belong to.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// The new background.
    Room,
    /// What dims or tints it.
    Behind,
    /// Everything worn and every look.
    Worn,
    /// Art and words on the picture itself.
    Screen,
}

const PHASES: [Phase; 4] = [Phase::Room, Phase::Behind, Phase::Worn, Phase::Screen];

impl Phase {
    fn of(layer: &Layer, background: bool) -> Self {
        match layer {
            _ if layer.on_screen() => Self::Screen,
            Layer::BackgroundTone { .. } => Self::Behind,
            _ if background => Self::Room,
            _ => Self::Worn,
        }
    }
}

/// Where a thing of `size` sits when held to an edge or corner: x, y, width, height.
fn anchored(anchor: Anchor, [w, h]: [f32; 2], margin: f32, [wf, hf]: [f32; 2]) -> [f32; 4] {
    use Anchor::*;
    let x = match anchor {
        Left | TopLeft | BottomLeft => margin,
        Right | TopRight | BottomRight => wf - w - margin,
        _ => (wf - w) / 2.0,
    };
    let y = match anchor {
        Top | TopLeft | TopRight => margin,
        Bottom | BottomLeft | BottomRight => hf - h - margin,
        _ => (hf - h) / 2.0,
    };
    [x, y, w, h]
}

struct Placed {
    /// Where each tile is: x, y, width, height in the atlas.
    cells: Vec<[u32; 4]>,
}

/// The small previews, one texture holding a grid.
pub struct Thumbnails<'a> {
    pub texture: &'a wgpu::Texture,
    pub view: &'a wgpu::TextureView,
    /// x, y, width, height of each requested effect, in the order asked for.
    pub cells: &'a [[u32; 4]],
}

/// One upload of the camera picture for several renderers of the same device.
/// Call [`SharedFrame::next`] whenever there is a new picture.
#[derive(Clone, Default)]
pub struct SharedFrame(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    /// Where the bytes last written were, and their size.
    key: Option<(usize, u32, u32)>,
    rgba: Option<Arc<Tex>>,
    packed: Option<Arc<Tex>>,
}

impl SharedFrame {
    /// A new picture has arrived: the next render uploads it.
    pub fn next(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).key = None;
    }
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipes: Pipes,
    adapter: String,

    source: Option<Arc<Tex>>,
    frame: SharedFrame,
    shared: bool,
    /// Packed bytes just written, to be spread into `source` by this render.
    unpack: Option<Arc<Tex>>,
    mask: Tex,
    empty: Tex,
    empty_lut: wgpu::TextureView,
    main: Option<Canvas>,
    output: Option<Tex>,
    /// The framed, adjusted picture before any effect (for thumbnails of backgrounds).
    base: Option<Tex>,
    /// The picture being faded away from, and how much of it still shows.
    held: Option<Tex>,
    fade: f32,

    art: HashMap<(String, u32), Tex>,
    luts: HashMap<u64, wgpu::TextureView>,
    /// Colour tables from files, by the table's address; holding it keeps the address its own.
    cubes: HashMap<usize, (Arc<Cube>, wgpu::TextureView)>,
    /// Name tags as drawn, by what they say and how.
    words: HashMap<u64, Tex>,
    /// The library that `art` was filled from.
    library_stamp: u64,
    /// Per face and trigger.
    triggers: HashMap<(u32, Trigger), Follow>,
    auto: PictureAuto,
    values: PictureValues,
    last_time: Option<f64>,

    mapping: Option<Mapping>,
    framed_heads: Vec<Head>,
    final_heads: Vec<Head>,
    source_size: (f32, f32),
    mask_valid: bool,
    last_stack: Stack,
    time: f64,

    tile_width: u32,
    tile: Option<Canvas>,
    tile_base: Option<[Tex; 2]>,
    atlas: Option<Tex>,
    placed: Placed,
    ids: Vec<String>,
    next_tile: usize,

    uniforms: RefCell<gpu::Arena>,
    vertices: RefCell<gpu::Arena>,
    readback: Readback,
    rgba: Vec<u8>,
}

const ATLAS_COLUMNS: u32 = 6;

impl Renderer {
    /// Shares the caller's device, so the app can show the output texture directly.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let pipes = Pipes::new(&device);
        let mask = gpu::texture(&device, 1, 1, wgpu::TextureFormat::R8Unorm, 1);
        let empty = gpu::texture(&device, 1, 1, FORMAT, 1);
        let empty_lut = lut_texture(&device, &queue, FORMAT, 2, &[0; 32]);
        let align = device.limits().min_uniform_buffer_offset_alignment as usize;
        let uniforms = gpu::Arena::new(&device, 1 << 20, align, wgpu::BufferUsages::UNIFORM);
        let vertices = gpu::Arena::new(&device, 4 << 20, 4, wgpu::BufferUsages::VERTEX);
        Self {
            uniforms: RefCell::new(uniforms),
            vertices: RefCell::new(vertices),
            adapter: format!("{:?}", device.adapter_info()),
            device,
            queue,
            pipes,
            source: None,
            frame: SharedFrame::default(),
            shared: false,
            unpack: None,
            mask,
            empty,
            empty_lut,
            main: None,
            output: None,
            base: None,
            held: None,
            fade: 0.0,
            art: HashMap::new(),
            luts: HashMap::new(),
            cubes: HashMap::new(),
            words: HashMap::new(),
            library_stamp: 0,
            triggers: HashMap::new(),
            auto: PictureAuto::default(),
            values: PictureValues::default(),
            last_time: None,
            mapping: None,
            framed_heads: Vec::new(),
            final_heads: Vec::new(),
            source_size: (1.0, 1.0),
            mask_valid: false,
            last_stack: Stack::default(),
            time: 0.0,
            tile_width: 200,
            tile: None,
            tile_base: None,
            atlas: None,
            placed: Placed { cells: Vec::new() },
            ids: Vec::new(),
            next_tile: 0,
            readback: Readback::default(),
            rgba: Vec::new(),
        }
    }

    /// Its own device on the fastest adapter; no window needed.
    pub fn headless() -> Result<Self, RenderError> {
        let fail = |e: &dyn std::fmt::Display| RenderError::Gpu(e.to_string());
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| fail(&e))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| fail(&e))?;
        Ok(Self::new(device, queue))
    }

    /// The device and queue drawn with, for a second renderer on the same card.
    pub fn device(&self) -> (wgpu::Device, wgpu::Queue) {
        (self.device.clone(), self.queue.clone())
    }

    /// Name and backend of the graphics adapter.
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    /// The last frame was dim or backlit, so a face would be worth finding to expose for.
    pub fn wants_face(&self) -> bool {
        self.auto.wants_face()
    }

    /// The picture values applied to the last frame, automatic ones included.
    pub fn picture_values(&self) -> PictureValues {
        self.values
    }

    /// The last rendered picture (`Rgba8Unorm`). Its size follows the framing.
    pub fn output(&self) -> Option<(&wgpu::Texture, &wgpu::TextureView)> {
        self.output.as_ref().map(|t| (&t.texture, &t.view))
    }

    /// RGBA bytes of the last rendered picture, with its size. For the camera output.
    pub fn read_rgba(&mut self) -> Result<(&[u8], u32, u32), RenderError> {
        let output = self.output.as_ref().ok_or(RenderError::Frame)?;
        self.readback
            .read(&self.device, &self.queue, output, &mut self.rgba)
            .map_err(RenderError::Gpu)?;
        Ok((&self.rgba, output.width, output.height))
    }

    /// The last picture's RGBA bytes shown to `f` where the card put them, with no copy kept.
    pub fn read_rgba_with<R>(
        &mut self,
        f: impl FnOnce(&[u8], u32, u32) -> R,
    ) -> Result<R, RenderError> {
        let output = self.output.as_ref().ok_or(RenderError::Frame)?;
        self.readback
            .read_with(&self.device, &self.queue, output, f)
            .map_err(RenderError::Gpu)
    }

    /// Like [`Renderer::read_rgba_with`] without waiting for the card: `f` gets the picture
    /// rendered before the one asked for now, or is not called the first time.
    pub fn read_rgba_next_with<R>(
        &mut self,
        f: impl FnOnce(&[u8], u32, u32) -> R,
    ) -> Result<Option<R>, RenderError> {
        let output = self.output.as_ref().ok_or(RenderError::Frame)?;
        self.readback
            .read_next(&self.device, &self.queue, output, f)
            .map_err(RenderError::Gpu)
    }

    /// Uses `frame`'s upload of the camera picture instead of one of its own.
    pub fn share_frame(&mut self, frame: SharedFrame) {
        self.frame = frame;
        self.shared = true;
    }

    pub fn render(
        &mut self,
        library: &Library,
        frame: &Frame,
        scene: &Scene,
    ) -> Result<(), RenderError> {
        self.follow(library);
        let (sw, sh) = (frame.width, frame.height);
        let limit = self.device.limits().max_texture_dimension_2d;
        if sw == 0
            || sh == 0
            || sw > limit
            || sh > limit
            || frame.rgb.len() != sw as usize * sh as usize * 3
        {
            return Err(RenderError::Frame);
        }
        let mapping = scene
            .framing
            .resolve(sw, sh)
            .map_err(RenderError::Framing)?;
        let dt = self
            .last_time
            .map_or(1.0 / 30.0, |last| (scene.time - last).max(0.0) as f32);
        self.last_time = Some(scene.time);
        self.time = scene.time;
        // The first face, if any, is what the exposure is set for.
        self.auto.meter_on(scene.faces.first().map(|face| {
            face.landmarks.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[l, t, r, b], p| [l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1])],
            )
        }));
        self.values = self.auto.update(frame.rgb, sw, sh, scene.picture, dt);

        self.upload(frame, scene.mask);
        let (width, height) = (mapping.width, mapping.height);
        if self
            .main
            .as_ref()
            .is_none_or(|c| c.size() != (width, height))
        {
            self.main = Some(Canvas::new(&self.device, width, height));
            self.output = Some(gpu::texture(&self.device, width, height, FORMAT, 1));
            self.base = Some(gpu::texture(&self.device, width, height, FORMAT, 1));
        }
        let mirrored = mapping.mirrored();
        let scale = mapping.scale();
        self.framed_heads = scene
            .faces
            .iter()
            .filter(|f| f.landmarks.len() >= 468)
            .map(|face| {
                Head::new(face, mirrored, |p| {
                    let [x, y] = mapping.output_of(p[0], p[1]);
                    [x, y, p[2] * scale]
                })
            })
            .collect();
        self.follow_triggers(dt);

        let mut context = Context {
            heads: self.framed_heads.clone(),
            to_source: mapping.to_source,
            content: mapping.content,
            source: (sw as f32, sh as f32),
            time: scene.time,
            force_trigger: false,
            moved: false,
        };
        let mut canvas = self.main.take().expect("made above");
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        if let Some(packed) = self.unpack.take() {
            let source = self.source.as_ref().expect("uploaded");
            self.full(
                &mut encoder,
                &self.pipes.unpack,
                source,
                &packed,
                None,
                None,
                &[],
            );
        }

        // Framing.
        let mut u = frame_uniforms(&context);
        canvas.current = 0;
        let source = self.source.take().expect("uploaded");
        self.full(
            &mut encoder,
            &self.pipes.frame,
            canvas.now(),
            &source,
            None,
            None,
            &u,
        );
        self.source = Some(source);

        // Picture adjustments.
        let v = self.values;
        if !v.is_neutral() {
            u = vec![
                v.temperature,
                v.tint,
                v.exposure,
                v.contrast,
                v.highlights,
                v.shadows,
                v.saturation,
                v.sharpness,
                v.noise_reduction,
            ];
            self.pass(&mut encoder, &mut canvas, |p| &p.picture, None, None, &u);
        }
        gpu::copy(
            &mut encoder,
            canvas.now(),
            self.base.as_ref().expect("made above"),
        );

        // Effects: a background first, then what dims it, then the rest in the user's order,
        // and last what lies on the picture itself.
        for phase in PHASES {
            for item in &scene.stack.items {
                self.effect(
                    &mut encoder,
                    &mut canvas,
                    library,
                    item,
                    &mut context,
                    phase,
                );
            }
        }
        let output = self.output.as_ref().expect("made above");
        match &self.held {
            // A picture of another size is not faded from: it would have to be stretched.
            Some(held) if (held.width, held.height) == (width, height) => self.full(
                &mut encoder,
                &self.pipes.fade,
                output,
                canvas.now(),
                Some(&held.view),
                None,
                &[self.fade],
            ),
            _ => gpu::copy(&mut encoder, canvas.now(), output),
        }
        self.submit(encoder);
        self.main = Some(canvas);
        self.final_heads = context.heads;
        self.mapping = Some(mapping);
        self.source_size = context.source;
        self.last_stack.clone_from(scene.stack);
        Ok(())
    }

    /// Drops what was made from another library: a name may mean another file now.
    fn follow(&mut self, library: &Library) {
        if self.library_stamp != library.stamp {
            self.library_stamp = library.stamp;
            self.art.retain(|k, _| k.0.starts_with('#'));
            self.cubes.clear();
            self.placed.cells.clear();
            self.ids.clear();
        }
    }

    fn cube(&mut self, cube: &Arc<Cube>) -> wgpu::TextureView {
        let key = Arc::as_ptr(cube) as usize;
        if let Some((_, view)) = self.cubes.get(&key) {
            return view.clone();
        }
        // A megabyte each at most; a long list of them must not all stay.
        if self.cubes.len() >= 16 {
            self.cubes.clear();
        }
        let format = wgpu::TextureFormat::Rgb10a2Unorm;
        let data: Vec<u8> = cube.texels.iter().flat_map(|t| t.to_le_bytes()).collect();
        let n = cube.size;
        let view = if cube.one_d {
            let tex = gpu::texture(&self.device, n, 1, format, 1);
            gpu::write(&self.queue, &tex.texture, 0, n, 1, 4, &data);
            tex.view
        } else {
            lut_texture(&self.device, &self.queue, format, n, &data)
        };
        self.cubes.insert(key, (cube.clone(), view.clone()));
        view
    }

    fn submit(&mut self, encoder: wgpu::CommandEncoder) {
        self.uniforms.get_mut().flush(&self.queue);
        self.vertices.get_mut().flush(&self.queue);
        self.queue.submit([encoder.finish()]);
    }

    /// Puts the camera picture on the card, unless a renderer sharing it already has.
    ///
    /// The bytes go up packed, three a pixel, and a pass spreads them: no copy of the picture
    /// is built on the processor, and the card's staging memory holds a quarter less.
    fn write_frame(&mut self, frame: &Frame) {
        let (w, h) = (frame.width, frame.height);
        let mut held = self.frame.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held
            .rgba
            .as_ref()
            .is_none_or(|t| (t.width, t.height) != (w, h))
        {
            *held = Held {
                rgba: Some(Arc::new(gpu::texture(&self.device, w, h, FORMAT, 1))),
                ..Held::default()
            };
        }
        self.source = held.rgba.clone();
        self.unpack = None;
        let key = (frame.rgb.as_ptr() as usize, w, h);
        if self.shared && held.key == Some(key) {
            return;
        }
        held.key = Some(key);
        if w.is_multiple_of(4) {
            let packed = held
                .packed
                .get_or_insert_with(|| {
                    Arc::new(gpu::texture(&self.device, w / 4 * 3, h, FORMAT, 1))
                })
                .clone();
            gpu::write(&self.queue, &packed.texture, 0, w / 4 * 3, h, 4, frame.rgb);
            self.unpack = Some(packed);
        } else {
            // Rows that are not a whole number of packed texels are widened here instead.
            let source = self.source.as_ref().expect("made above");
            let mut pixels = vec![255; w as usize * h as usize * 4];
            for (out, rgb) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(frame.rgb.as_chunks::<3>().0)
            {
                out[..3].copy_from_slice(rgb);
            }
            gpu::write(&self.queue, &source.texture, 0, w, h, 4, &pixels);
        }
    }

    fn upload(&mut self, frame: &Frame, mask: Option<&Mask>) {
        self.write_frame(frame);

        self.mask_valid = false;
        if let Some(mask) = mask
            && mask.width > 0
            && mask.data.len() == (mask.width * mask.height) as usize
        {
            if (self.mask.width, self.mask.height) != (mask.width, mask.height) {
                self.mask = gpu::texture(
                    &self.device,
                    mask.width,
                    mask.height,
                    wgpu::TextureFormat::R8Unorm,
                    1,
                );
            }
            gpu::write(
                &self.queue,
                &self.mask.texture,
                0,
                mask.width,
                mask.height,
                1,
                &mask.data,
            );
            self.mask_valid = true;
        }
    }

    fn follow_triggers(&mut self, dt: f32) {
        for head in &self.framed_heads {
            for trigger in Trigger::ALL {
                let follow = self.triggers.entry((head.id, trigger)).or_default();
                follow.step(trigger, head.value(trigger), dt);
            }
        }
    }

    fn bind(
        &self,
        input: &wgpu::TextureView,
        aux: Option<&wgpu::TextureView>,
        lut: Option<&wgpu::TextureView>,
        picture: Option<&wgpu::TextureView>,
        uniforms: &[f32],
    ) -> (wgpu::BindGroup, u32) {
        let mut data = [0.0f32; 96];
        data[..uniforms.len()].copy_from_slice(uniforms);
        let mut arena = self.uniforms.borrow_mut();
        // A full arena means thousands of passes in one submission; reuse the first slot then.
        let offset = arena.push(&float_bytes(data)).unwrap_or(0) as u32;
        let view = |binding, v| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        };
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipes.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &arena.buffer,
                        offset: 0,
                        size: std::num::NonZeroU64::new(384),
                    }),
                },
                view(1, input),
                view(2, aux.unwrap_or(&self.empty.view)),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.pipes.sampler),
                },
                view(4, lut.unwrap_or(&self.empty_lut)),
                view(5, picture.unwrap_or(&self.empty.view)),
            ],
        });
        (group, offset)
    }

    /// One full-screen draw into `target`.
    #[allow(clippy::too_many_arguments)]
    fn full(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        target: &Tex,
        input: &Tex,
        aux: Option<&wgpu::TextureView>,
        lut: Option<&wgpu::TextureView>,
        uniforms: &[f32],
    ) {
        let bind = self.bind(&input.view, aux, lut, None, uniforms);
        draw_full(encoder, pipeline, &target.view, &bind, None);
    }

    /// One full-screen pass over the canvas, then swap.
    fn pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &mut Canvas,
        pipeline: impl Fn(&Pipes) -> &wgpu::RenderPipeline,
        aux: Option<&wgpu::TextureView>,
        lut: Option<&wgpu::TextureView>,
        uniforms: &[f32],
    ) {
        self.full(
            encoder,
            pipeline(&self.pipes),
            canvas.next(),
            canvas.now(),
            aux,
            lut,
            uniforms,
        );
        canvas.current = 1 - canvas.current;
    }

    /// Two-way blur of `small[0]`; the result ends in `small[0]` again.
    fn blur(&self, encoder: &mut wgpu::CommandEncoder, canvas: &Canvas, radius_px: f32) {
        let [a, b] = canvas.small(&self.device);
        let step = (radius_px / 6.0).max(0.5);
        for (from, to, direction) in [(a, b, [step, 0.0]), (b, a, [0.0, step])] {
            let u = [
                direction[0] / a.width as f32,
                direction[1] / a.height as f32,
            ];
            self.full(encoder, &self.pipes.blur, to, from, None, None, &u);
        }
    }

    /// Draws triangles that follow a head on top of the canvas.
    #[allow(clippy::too_many_arguments)]
    fn mesh(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &Canvas,
        kind: Mesh,
        art: Option<&wgpu::TextureView>,
        vertices: &[Vertex],
        clear_depth: bool,
    ) {
        self.mesh_with(
            encoder,
            canvas,
            kind,
            art,
            None,
            [0.0; 8],
            vertices,
            clear_depth,
        );
    }

    /// [`Renderer::mesh`] with a second picture and places in it, for face paint.
    #[allow(clippy::too_many_arguments)]
    fn mesh_with(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &Canvas,
        kind: Mesh,
        art: Option<&wgpu::TextureView>,
        aux: Option<&wgpu::TextureView>,
        places: [f32; 8],
        vertices: &[Vertex],
        clear_depth: bool,
    ) {
        if vertices.is_empty() {
            return;
        }
        let (w, h) = canvas.size();
        let range = 8.0 * w.max(h) as f32;
        let [a, b, c, d, e, f, g, h_] = places;
        let bind = self.bind(
            art.unwrap_or(&self.empty.view),
            aux,
            None,
            None,
            &[w as f32, h as f32, range, 0.0, a, b, c, d, e, f, g, h_],
        );
        let data = float_bytes(vertices.iter().flat_map(|v| {
            let [x, y, z] = v.position;
            [x, y, z, v.uv[0], v.uv[1], v.alpha]
        }));
        let mut arena = self.vertices.borrow_mut();
        let Some(at) = arena.push(&data) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &canvas.now().view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &canvas.depth(&self.device).view,
                depth_ops: Some(wgpu::Operations {
                    load: if clear_depth {
                        wgpu::LoadOp::Clear(1.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(self.pipes.mesh(&self.device, kind));
        pass.set_bind_group(0, &bind.0, &[bind.1]);
        pass.set_vertex_buffer(0, arena.buffer.slice(at..at + data.len() as u64));
        pass.draw(0..vertices.len() as u32, 0..1);
    }

    /// Lets go of art not named in `keep`, for a renderer that draws each effect once.
    pub fn keep_art(&mut self, keep: &[&str]) {
        self.art
            .retain(|(name, _), _| name.starts_with('#') || keep.contains(&name.as_str()));
    }

    /// Makes sure the named art is on the card. `side`: longer side in pixels.
    fn load_art(&mut self, library: &Library, name: &str, side: u32) -> bool {
        let key = (name.to_owned(), side);
        if self.art.contains_key(&key) {
            return true;
        }
        let Some(Ok(art)) = library
            .art(name)
            .map(|data| art::rasterize(name, data, side))
        else {
            return false;
        };
        let tex = gpu::texture(
            &self.device,
            art.width,
            art.height,
            FORMAT,
            art.levels.len() as u32,
        );
        let (mut w, mut h) = (art.width, art.height);
        for (level, data) in art.levels.iter().enumerate() {
            gpu::write(&self.queue, &tex.texture, level as u32, w, h, 4, data);
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        self.art.insert(key, tex);
        true
    }

    /// A plain colour as a tiny picture, so it is composed like any other background.
    fn load_colour(&mut self, color: [f32; 3]) -> (String, u32) {
        let [r, g, b] = color.map(|v| v.clamp(0.0, 255.0).round() as u8);
        // No art name has a '#', so this cannot collide with one.
        let key = (format!("#{r:02x}{g:02x}{b:02x}"), 0);
        if !self.art.contains_key(&key) {
            // A dragged slider makes many; only the current ones need to stay.
            if self.art.keys().filter(|k| k.0.starts_with('#')).count() > 16 {
                self.art.retain(|k, _| !k.0.starts_with('#'));
            }
            let tex = gpu::texture(&self.device, 4, 4, FORMAT, 1);
            let pixels = [r, g, b, 255].repeat(16);
            gpu::write(&self.queue, &tex.texture, 0, 4, 4, 4, &pixels);
            self.art.insert(key.clone(), tex);
        }
        key
    }

    /// Keeps the last picture, to fade from it with [`Renderer::set_fade`].
    pub fn hold(&mut self) {
        let Some(output) = &self.output else { return };
        let held = gpu::texture(&self.device, output.width, output.height, FORMAT, 1);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        gpu::copy(&mut encoder, output, &held);
        self.queue.submit([encoder.finish()]);
        self.held = Some(held);
    }

    /// How much of the held picture shows in the next renders, from 1 to 0 (which lets go).
    pub fn set_fade(&mut self, amount: f32) {
        self.fade = amount.clamp(0.0, 1.0);
        if self.fade <= 0.0 {
            self.held = None;
        }
    }

    fn lut(&mut self, layer: &Layer) -> Option<wgpu::TextureView> {
        let Layer::Look {
            shadows,
            highlights,
            gamma,
            contrast,
            saturation,
        } = *layer
        else {
            return None;
        };
        let mut hasher = DefaultHasher::new();
        for v in shadows
            .iter()
            .chain(&highlights)
            .chain(&[gamma, contrast, saturation])
        {
            v.to_bits().hash(&mut hasher);
        }
        let key = hasher.finish();
        if let Some(view) = self.luts.get(&key) {
            return Some(view.clone());
        }
        if self.luts.len() > 64 {
            self.luts.clear();
        }
        const N: usize = 33;
        let mut data = Vec::with_capacity(N * N * N * 4);
        for b in 0..N {
            for g in 0..N {
                for r in 0..N {
                    let input = [r, g, b].map(|i| i as f32 / (N - 1) as f32);
                    let mut c = input.map(|v| v.powf(1.0 / gamma.max(0.05)));
                    for i in 0..3 {
                        let dark = (1.0 - c[i]) * (1.0 - c[i]);
                        c[i] = c[i] * (1.0 + (highlights[i] - 1.0) * c[i]) + shadows[i] * dark;
                        c[i] = (c[i] - 0.5) * contrast + 0.5;
                    }
                    let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                    for v in c {
                        data.push(
                            ((luma + (v - luma) * saturation).clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                        );
                    }
                    data.push(255);
                }
            }
        }
        let view = lut_texture(&self.device, &self.queue, FORMAT, N as u32, &data);
        self.luts.insert(key, view.clone());
        Some(view)
    }

    fn effect(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &mut Canvas,
        library: &Library,
        item: &StackItem,
        context: &mut Context,
        phase: Phase,
    ) {
        let strength = item.strength.clamp(0.0, 1.0);
        if !item.enabled || strength <= 0.0 {
            return;
        }
        let Some(effect) = library.get(&item.effect) else {
            return;
        };
        let background = effect.is_background();
        let mut layers = effect.resolved(&item.params);
        layers.retain(|l| Phase::of(l, background) == phase);
        if let Some(own) = &item.text {
            for layer in &mut layers {
                if let Layer::Text { text, .. } = layer {
                    text.clone_from(&own.0);
                }
            }
        }
        // Sprites of one effect share one depth picture of the heads.
        let mut head_depth_ready = false;
        for layer in &layers {
            self.layer(
                encoder,
                canvas,
                library,
                layer,
                strength,
                context,
                &mut head_depth_ready,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layer(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &mut Canvas,
        library: &Library,
        layer: &Layer,
        strength: f32,
        context: &mut Context,
        head_depth_ready: &mut bool,
    ) {
        let (w, h) = canvas.size();
        let (wf, hf) = (w as f32, h as f32);
        // Art is drawn large for the output and small for thumbnails.
        let art_side = if w > 640 { 1024 } else { 256 };
        // A whole room is slow to draw large; a thumbnail does not need it.
        let backdrop_side = if w > 320 { art_side.max(512) * 2 } else { 512 };
        match layer {
            Layer::Color { settings } => {
                let u = [
                    settings.brightness.clamp(-1.0, 1.0) * 255.0,
                    settings.contrast.clamp(0.0, 3.0),
                    settings.saturation.clamp(0.0, 2.0),
                    f32::from(u8::from(settings.monochrome)),
                    f32::from(u8::from(settings.mirror)),
                    strength,
                ];
                self.pass(encoder, canvas, |p| &p.color, None, None, &u);
                if settings.mirror && strength >= 0.5 {
                    mirror_context(context, wf);
                }
            }
            Layer::Look { .. } => {
                let lut = self.lut(layer);
                self.pass(
                    encoder,
                    canvas,
                    |p| &p.look,
                    None,
                    lut.as_ref(),
                    &[strength],
                );
            }
            Layer::Lut { file, amount } => {
                let Some(cube) = library.lut(file) else {
                    return;
                };
                let cube = cube.clone();
                let view = self.cube(&cube);
                let mut u = [0.0; 12];
                u[0] = amount * strength;
                u[1] = f32::from(u8::from(cube.one_d));
                u[2] = cube.size as f32;
                for c in 0..3 {
                    u[4 + c] = cube.domain_min[c];
                    u[8 + c] = 1.0 / (cube.domain_max[c] - cube.domain_min[c]);
                }
                if cube.one_d {
                    self.pass(encoder, canvas, |p| &p.cube, Some(&view), None, &u);
                } else {
                    self.pass(encoder, canvas, |p| &p.cube, None, Some(&view), &u);
                }
            }
            Layer::Style {
                kind,
                amount,
                size,
                dark,
                light,
            } => {
                let scale = hf / 720.0;
                let [dr, dg, db] = dark.map(|v| v / 255.0);
                let [lr, lg, lb] = light.map(|v| v / 255.0);
                let u = [
                    *kind as u8 as f32,
                    amount * strength,
                    (size * scale).max(1.0),
                    (context.time % 1000.0) as f32,
                    dr,
                    dg,
                    db,
                    scale,
                    lr,
                    lg,
                    lb,
                ];
                self.pass(encoder, canvas, |p| &p.style, None, None, &u);
                context.moved |= matches!(kind, StyleKind::Mirror | StyleKind::Kaleidoscope);
            }
            Layer::Vignette { amount, radius } => {
                let u = [amount * strength, *radius];
                self.pass(encoder, canvas, |p| &p.vignette, None, None, &u);
            }
            Layer::Grain { amount, size } => {
                let u = [
                    amount * strength,
                    size * hf / 720.0,
                    (context.time % 1000.0) as f32,
                ];
                self.pass(encoder, canvas, |p| &p.grain, None, None, &u);
            }
            Layer::Bloom { amount, threshold } => {
                let [a, _] = canvas.small(&self.device);
                let u = [a.width as f32, a.height as f32, *threshold];
                self.full(encoder, &self.pipes.bright, a, canvas.now(), None, None, &u);
                self.blur(encoder, canvas, a.height as f32 * 0.06);
                let glow = canvas.small(&self.device)[0].view.clone();
                let u = [amount * strength];
                self.pass(encoder, canvas, |p| &p.bloom, Some(&glow), None, &u);
            }
            Layer::Warp {
                kind,
                amount,
                radius,
            } => {
                let warps: Vec<Warp> = context
                    .heads
                    .iter()
                    .flat_map(|head| scene::warps(head, *kind, amount * strength, *radius))
                    .collect();
                if warps.is_empty() {
                    return;
                }
                let mut u = vec![0.0; 68];
                for (i, warp) in warps.iter().take(8).enumerate() {
                    u[i * 8..i * 8 + 7].copy_from_slice(&[
                        warp.centre[0],
                        warp.centre[1],
                        warp.radius,
                        warp.amount,
                        warp.kind as f32,
                        warp.axis[0],
                        warp.axis[1],
                    ]);
                }
                u[64] = warps.len().min(8) as f32;
                u[65] = f32::from(u8::from(self.mask_valid));
                u.resize(68, 0.0);
                u.extend(&frame_uniforms(context)[..12]);
                let mask = self.mask.view.clone();
                self.pass(encoder, canvas, |p| &p.warp, Some(&mask), None, &u);
                context.moved = true;
                // What is drawn later follows the moved face.
                for head in &mut context.heads {
                    let mouth = head.mouth;
                    for point in &mut head.points {
                        let mut p = [point[0], point[1]];
                        for warp in &warps {
                            p = warp.forward(p);
                        }
                        (point[0], point[1]) = (p[0], p[1]);
                    }
                    head.mouth = mouth;
                }
            }
            Layer::BackgroundBlur { radius } => {
                if !self.mask_valid {
                    return;
                }
                let [a, _] = canvas.small(&self.device);
                let mut u = frame_uniforms(context);
                u.resize(16, 0.0);
                u.extend([a.width as f32, a.height as f32, wf, hf]);
                let bind = self.bind(&canvas.now().view, Some(&self.mask.view), None, None, &u);
                draw_full(encoder, &self.pipes.backdrop, &a.view, &bind, None);
                let px = radius * a.height as f32;
                self.blur(encoder, canvas, px);
                self.blur(encoder, canvas, px * 0.6);
                self.compose(encoder, canvas, context, None, strength);
            }
            Layer::BackgroundColor { color } => {
                if !self.mask_valid {
                    return;
                }
                let key = self.load_colour(*color);
                self.compose(encoder, canvas, context, Some(&key), strength);
            }
            Layer::BackgroundImage { art } => {
                if !self.mask_valid || !self.load_art(library, art, backdrop_side) {
                    return;
                }
                let key = (art.clone(), backdrop_side);
                self.compose(encoder, canvas, context, Some(&key), strength);
            }
            Layer::Sprite {
                art,
                landmark,
                offset,
                size,
                yaw,
                pitch,
                roll,
                bend,
                flip,
            } => {
                if context.heads.is_empty() || !self.load_art(library, art, art_side) {
                    return;
                }
                if !*head_depth_ready {
                    let mut vertices = Vec::new();
                    for head in &context.heads {
                        scene::occluder(head, &mut vertices);
                    }
                    self.mesh(encoder, canvas, Mesh::Occluder, None, &vertices, true);
                    *head_depth_ready = true;
                }
                let shape = SpriteShape {
                    landmark: usize::from(*landmark),
                    offset: *offset,
                    size: *size,
                    yaw: *yaw,
                    pitch: *pitch,
                    roll: *roll,
                    bend: *bend,
                    flip: *flip,
                };
                let mut vertices = Vec::new();
                for head in &context.heads {
                    scene::sprite(head, &shape, strength, &mut vertices);
                }
                let view = self.art[&(art.clone(), art_side)].view.clone();
                self.mesh(encoder, canvas, Mesh::Over, Some(&view), &vertices, false);
            }
            Layer::Paint {
                art,
                opacity,
                blend,
            } => {
                let side = art_side * 2;
                if context.heads.is_empty() || !self.load_art(library, art, side) {
                    return;
                }
                let view = self.art[&(art.clone(), side)].view.clone();
                let kind = match blend {
                    Blend::Normal => Mesh::PaintOver,
                    Blend::Multiply => Mesh::PaintMultiply,
                    Blend::SoftLight => Mesh::SoftLight,
                };
                let base = self.base.as_ref().map(|t| t.view.clone());
                // A thumbnail's picture is another size than the one the hair is read from, and
                // after a warp or a mirror the two no longer lie over each other.
                let base = base.filter(|_| {
                    !context.moved
                        && self
                            .base
                            .as_ref()
                            .is_some_and(|t| (t.width, t.height) == (w, h))
                });
                // The face's own depth, so the far cheek does not show through the nose.
                for head in &context.heads {
                    let mut vertices = Vec::new();
                    scene::paint(head, opacity * strength, &mut vertices);
                    self.mesh(encoder, canvas, Mesh::Occluder, None, &vertices, true);
                    // Cheek, cheek, bridge of the nose.
                    let [a, b, c] = [50, 280, 6].map(|i| head.points[i]);
                    let places = [a[0], a[1], b[0], b[1], c[0], c[1], 0.0, 0.0];
                    let kind = match (&base, kind) {
                        // Soft light is worked out from the picture as it is now.
                        (_, Mesh::SoftLight) => kind,
                        (None, Mesh::PaintOver) => Mesh::Over,
                        (None, _) => Mesh::Multiply,
                        _ => kind,
                    };
                    let under = if kind == Mesh::SoftLight {
                        gpu::copy(encoder, canvas.now(), canvas.next());
                        Some(canvas.next().view.clone())
                    } else {
                        base.clone()
                    };
                    self.mesh_with(
                        encoder,
                        canvas,
                        kind,
                        Some(&view),
                        under.as_ref(),
                        places,
                        &vertices,
                        false,
                    );
                }
                *head_depth_ready = false;
            }
            Layer::Overlay {
                art,
                anchor,
                size,
                margin,
                opacity,
            } => {
                // Its shape first, then drawn as large as it will be shown.
                if !self.load_art(library, art, 64) {
                    return;
                }
                let small = &self.art[&(art.clone(), 64)];
                let shape = small.width as f32 / small.height as f32;
                let [x, y, qw, qh] = match anchor {
                    Anchor::Full => [0.0, 0.0, wf, hf],
                    _ => anchored(
                        *anchor,
                        [size * hf * shape, size * hf],
                        margin * hf,
                        [wf, hf],
                    ),
                };
                let side = (qw.max(qh).ceil() as u32).next_multiple_of(128).min(2048);
                if qw < 1.0 || qh < 1.0 || !self.load_art(library, art, side) {
                    return;
                }
                let view = self.art[&(art.clone(), side)].view.clone();
                let mut vertices = Vec::new();
                scene::rectangle([x, y, qw, qh], opacity * strength, &mut vertices);
                self.mesh(encoder, canvas, Mesh::Free, Some(&view), &vertices, false);
                *head_depth_ready = false;
            }
            Layer::Text {
                text,
                anchor,
                size,
                margin,
                color,
                plate,
            } => {
                let px = (size * hf).round() as u32;
                let most = (wf - 2.0 * margin * hf).max(16.0) as u32;
                let mut hasher = DefaultHasher::new();
                (text.as_str(), px, most, *anchor as u8).hash(&mut hasher);
                for v in color.iter().chain(plate) {
                    v.to_bits().hash(&mut hasher);
                }
                let key = hasher.finish();
                if !self.words.contains_key(&key) {
                    let Some(drawn) = text::words(text, px, most, *anchor, *color, *plate) else {
                        return;
                    };
                    let limit = self.device.limits().max_texture_dimension_2d;
                    if drawn.width > limit || drawn.height > limit {
                        return;
                    }
                    // A field being typed in makes many; only the current ones need to stay.
                    if self.words.len() >= 16 {
                        self.words.clear();
                    }
                    let tex = gpu::texture(&self.device, drawn.width, drawn.height, FORMAT, 1);
                    gpu::write(
                        &self.queue,
                        &tex.texture,
                        0,
                        drawn.width,
                        drawn.height,
                        4,
                        &drawn.rgba,
                    );
                    self.words.insert(key, tex);
                }
                let tex = &self.words[&key];
                let [x, y, qw, qh] = match anchor {
                    Anchor::Full => anchored(
                        Anchor::Center,
                        [tex.width as f32, tex.height as f32],
                        0.0,
                        [wf, hf],
                    ),
                    _ => anchored(
                        *anchor,
                        [tex.width as f32, tex.height as f32],
                        margin * hf,
                        [wf, hf],
                    ),
                };
                let view = tex.view.clone();
                let mut vertices = Vec::new();
                // On whole pixels, so the letters stay sharp.
                scene::rectangle([x.round(), y.round(), qw, qh], strength, &mut vertices);
                self.mesh(encoder, canvas, Mesh::Free, Some(&view), &vertices, false);
                *head_depth_ready = false;
            }
            Layer::BackgroundTone {
                dim,
                saturation,
                tint,
                amount,
            } => {
                if !self.mask_valid {
                    return;
                }
                let mut u = frame_uniforms(context);
                let [r, g, b] = tint.map(|v| v / 255.0);
                u.extend([*dim, *saturation, *amount, strength, r, g, b]);
                let mask = self.mask.view.clone();
                self.pass(
                    encoder,
                    canvas,
                    |p| p.tone(&self.device),
                    Some(&mask),
                    None,
                    &u,
                );
            }
            Layer::FaceLight {
                strength: light,
                warmth,
                side,
            } => {
                if !self.mask_valid || context.heads.is_empty() {
                    return;
                }
                let mut u = frame_uniforms(context);
                let faces = context.heads.len().min(4);
                u.extend([light * strength, *warmth, *side, faces as f32]);
                for head in context.heads.iter().take(faces) {
                    u.extend(scene::face_ellipse(head));
                }
                let mask = self.mask.view.clone();
                self.pass(
                    encoder,
                    canvas,
                    |p| p.light(&self.device),
                    Some(&mask),
                    None,
                    &u,
                );
            }
            Layer::Particles {
                art,
                trigger,
                count,
                size,
                fall,
                spread,
                life,
                origin,
                upright,
                behind,
            } => {
                if !self.load_art(library, art, 128) {
                    return;
                }
                let level = |head: &Head| {
                    if context.force_trigger || *trigger == Trigger::Always {
                        1.0
                    } else {
                        self.triggers
                            .get(&(head.id, *trigger))
                            .map_or(0.0, |t| t.level)
                    }
                };
                let spec = |level: f32| Emission {
                    count: (*count).min(200),
                    size: *size,
                    fall: *fall,
                    spread: *spread,
                    life: life.max(0.1),
                    alpha: level * strength,
                    time: context.time,
                    upright: *upright,
                };
                // Those of the picture, and those that are always on with no face to come
                // from, are sized as if a face stood at the usual distance.
                let of_frame = matches!(
                    origin,
                    Some(Origin::Frame | Origin::FrameTop | Origin::FrameBottom)
                );
                let nobody = context.heads.is_empty() && *trigger == Trigger::Always;
                let mut vertices = Vec::new();
                if of_frame || nobody {
                    let on = context.heads.first().map_or(
                        f32::from(u8::from(nobody || *trigger == Trigger::Always)),
                        level,
                    );
                    if on >= 0.02 {
                        let from = if of_frame {
                            origin.unwrap_or(Origin::Frame)
                        } else {
                            Origin::Frame
                        };
                        let width = hf * 0.3;
                        let edge = size * width;
                        emit(
                            width,
                            |_, [x, y]| match from {
                                Origin::FrameTop => [x * wf, -edge],
                                Origin::FrameBottom => [x * wf, hf + edge],
                                _ => [x * wf, y * hf],
                            },
                            &spec(on),
                            &mut vertices,
                        );
                    }
                } else {
                    for head in &context.heads {
                        let on = level(head);
                        if on >= 0.02 {
                            emit(
                                head.frame.width,
                                |i, _| particle_origin(head, *origin, *trigger, i),
                                &spec(on),
                                &mut vertices,
                            );
                        }
                    }
                }
                let view = self.art[&(art.clone(), 128)].view.clone();
                if *behind && self.mask_valid {
                    let [a, b, c, d, e, f] = context.to_source;
                    let places = [a, b, c, d, e, f, context.source.0, context.source.1];
                    let mask = self.mask.view.clone();
                    self.mesh_with(
                        encoder,
                        canvas,
                        Mesh::Behind,
                        Some(&view),
                        Some(&mask),
                        places,
                        &vertices,
                        false,
                    );
                } else {
                    self.mesh(encoder, canvas, Mesh::Free, Some(&view), &vertices, false);
                }
            }
        }
    }

    fn compose(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &mut Canvas,
        context: &Context,
        image: Option<&(String, u32)>,
        strength: f32,
    ) {
        let art = image.map(|key| &self.art[key]);
        let picture = art.map_or_else(|| &canvas.small(&self.device)[0], |t| t);
        let mut u = frame_uniforms(context);
        u.extend([
            strength,
            f32::from(u8::from(image.is_none())),
            picture.width as f32,
            picture.height as f32,
        ]);
        let bind = self.bind(
            &canvas.now().view,
            Some(&self.mask.view),
            None,
            Some(&picture.view),
            &u,
        );
        draw_full(
            encoder,
            &self.pipes.compose,
            &canvas.next().view,
            &bind,
            None,
        );
        canvas.current = 1 - canvas.current;
    }

    /// Width of one thumbnail in pixels; the height follows the output's shape.
    pub fn set_thumbnail_width(&mut self, width: u32) {
        self.tile_width = width.clamp(32, 640);
    }

    /// Which thumbnail is drawn next, by its place in the list.
    pub fn draw_thumbnail_next(&mut self, index: usize) {
        self.next_tile = index;
    }

    /// Previews of each effect added to the current stack, on the last rendered picture.
    ///
    /// Call after [`Renderer::render`]. At most `budget` tiles are redrawn per call, in turn;
    /// the others keep their last picture, which is empty when the list just changed.
    pub fn thumbnails(
        &mut self,
        library: &Library,
        effects: &[&str],
        budget: usize,
    ) -> Result<Thumbnails<'_>, RenderError> {
        let (Some(mapping), Some(output)) = (self.mapping, self.output.as_ref()) else {
            return Err(RenderError::Frame);
        };
        // Room for every pass of the thumbnails drawn at once and their head geometry, made only by a
        // renderer that draws thumbnails.
        let room = (budget.min(effects.len()) as u64 * (1 << 20)).clamp(4 << 20, 24 << 20);
        if self.vertices.get_mut().buffer.size() < room {
            let align = self.device.limits().min_uniform_buffer_offset_alignment as usize;
            let uniform = wgpu::BufferUsages::UNIFORM;
            self.uniforms = RefCell::new(gpu::Arena::new(&self.device, 2 << 20, align, uniform));
            let vertex = wgpu::BufferUsages::VERTEX;
            self.vertices = RefCell::new(gpu::Arena::new(&self.device, room, 4, vertex));
        }
        let tw = self.tile_width;
        let th = ((tw as f32 * mapping.height as f32 / mapping.width as f32).round() as u32)
            .clamp(8, 1280);
        // Wider when it would be taller than every graphics card allows.
        let count = effects.len().max(1) as u32;
        let columns = ATLAS_COLUMNS.max((count * th).div_ceil(8000)).min(count);
        let rows = (effects.len().max(1) as u32).div_ceil(columns);
        let resized = self.tile.as_ref().is_none_or(|c| c.size() != (tw, th));
        if resized {
            self.tile = Some(Canvas::new(&self.device, tw, th));
            self.tile_base = Some([
                gpu::texture(&self.device, tw, th, FORMAT, 1),
                gpu::texture(&self.device, tw, th, FORMAT, 1),
            ]);
        }
        let changed = resized
            || self.ids.len() != effects.len()
            || self.ids.iter().zip(effects).any(|(a, b)| a != b);
        if changed {
            let (aw, ah) = (columns * tw, rows * th);
            if aw > self.device.limits().max_texture_dimension_2d
                || ah > self.device.limits().max_texture_dimension_2d
            {
                return Err(RenderError::Gpu("too many thumbnails".to_owned()));
            }
            self.atlas = Some(gpu::texture(&self.device, aw, ah, FORMAT, 1));
            self.placed.cells = (0..effects.len() as u32)
                .map(|i| [i % columns * tw, i / columns * th, tw, th])
                .collect();
            self.ids = effects.iter().map(|s| (*s).to_owned()).collect();
            self.next_tile %= effects.len().max(1);
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let bases = self.tile_base.take().expect("made above");
        let size = [tw as f32, th as f32];
        self.full(
            &mut encoder,
            &self.pipes.shrink,
            &bases[0],
            output,
            None,
            None,
            &size,
        );
        let base = self.base.as_ref().expect("made with output");
        self.full(
            &mut encoder,
            &self.pipes.shrink,
            &bases[1],
            base,
            None,
            None,
            &size,
        );

        // Tile pixels -> camera pixels.
        let k = [
            mapping.width as f32 / tw as f32,
            mapping.height as f32 / th as f32,
        ];
        let [a, b, c, d, e, f] = mapping.to_source;
        let to_source = [a * k[0], b * k[1], c, d * k[0], e * k[1], f];
        let content = [
            mapping.content[0] / k[0],
            mapping.content[1] / k[1],
            mapping.content[2] / k[0],
            mapping.content[3] / k[1],
        ];
        let shrink = |heads: &[Head]| -> Vec<Head> {
            heads
                .iter()
                .map(|head| {
                    let mut head = head.clone();
                    for p in &mut head.points {
                        *p = [p[0] / k[0], p[1] / k[1], p[2] / k[0]];
                    }
                    head.frame.width /= k[0];
                    head
                })
                .collect()
        };

        let stack = self.last_stack.clone();
        let mut canvas = self.tile.take().expect("made above");
        let count = effects.len();
        let todo = budget.min(count);
        for step in 0..todo {
            let index = (self.next_tile + step) % count;
            let item = StackItem::new(effects[index]);
            let background = library.is_background(&item.effect);
            let mut context = Context {
                heads: shrink(if background {
                    &self.framed_heads
                } else {
                    &self.final_heads
                }),
                to_source,
                content,
                source: self.source_size,
                time: self.time,
                force_trigger: true,
                moved: false,
            };
            canvas.current = 0;
            gpu::copy(&mut encoder, &bases[usize::from(background)], canvas.now());
            // A background goes under the rest of the stack, in place of its own one.
            let others: Vec<&StackItem> = stack
                .items
                .iter()
                .filter(|o| background && !library.is_background(&o.effect))
                .collect();
            for phase in PHASES {
                for one in std::iter::once(&item).chain(others.iter().copied()) {
                    self.effect(&mut encoder, &mut canvas, library, one, &mut context, phase);
                }
            }
            let [x, y, ..] = self.placed.cells[index];
            let atlas = self.atlas.as_ref().expect("made above");
            encoder.copy_texture_to_texture(
                canvas.now().texture.as_image_copy(),
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    ..atlas.texture.as_image_copy()
                },
                canvas.now().texture.size(),
            );
        }
        if count > 0 {
            self.next_tile = (self.next_tile + todo) % count;
        }
        self.submit(encoder);
        self.tile = Some(canvas);
        self.tile_base = Some(bases);
        let atlas = self.atlas.as_ref().expect("made above");
        Ok(Thumbnails {
            texture: &atlas.texture,
            view: &atlas.view,
            cells: &self.placed.cells,
        })
    }

    /// RGBA bytes of the thumbnail atlas with its size.
    pub fn read_thumbnails(&mut self) -> Result<(&[u8], u32, u32), RenderError> {
        let atlas = self.atlas.as_ref().ok_or(RenderError::Frame)?;
        self.readback
            .read(&self.device, &self.queue, atlas, &mut self.rgba)
            .map_err(RenderError::Gpu)?;
        Ok((&self.rgba, atlas.width, atlas.height))
    }

    /// Waits until the card has finished everything sent to it (for timing).
    pub fn wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

fn frame_uniforms(context: &Context) -> Vec<f32> {
    let [a, b, c, d, e, f] = context.to_source;
    let mut u = vec![
        a,
        b,
        c,
        0.0,
        d,
        e,
        f,
        0.0,
        context.source.0,
        context.source.1,
        0.0,
        0.0,
    ];
    u.extend(context.content);
    u
}

/// After a picture flip inside the stack, faces and the mask mapping flip with it.
fn mirror_context(context: &mut Context, width: f32) {
    let [a, b, c, d, e, f] = context.to_source;
    context.to_source = [-a, b, a * width + c, -d, e, d * width + f];
    context.content[0] = width - context.content[0] - context.content[2];
    context.moved = true;
    let mirrored = context.to_source_mirrored();
    for head in &mut context.heads {
        for p in &mut head.points {
            p[0] = width - p[0];
        }
        head.frame = open_camera_face::head_frame(&head.points, mirrored);
    }
}

impl Context {
    fn to_source_mirrored(&self) -> bool {
        let [a, b, _, d, e, _] = self.to_source;
        a * e - b * d < 0.0
    }
}

struct Emission {
    count: u16,
    size: f32,
    fall: f32,
    spread: f32,
    life: f32,
    alpha: f32,
    time: f64,
    upright: bool,
}

/// Where particle `i` of a face starts: the place asked for, or where the trigger happens.
fn particle_origin(head: &Head, origin: Option<Origin>, trigger: Trigger, i: u32) -> [f32; 2] {
    // Out of the mouth, the two eyes, the mouth's two corners, the two brows or the top of
    // the head.
    let (a, b) = match (origin, trigger, i % 2) {
        (Some(Origin::Eyes), _, 0) | (None, Trigger::Blink, 0) => (33, 133),
        (Some(Origin::Eyes), _, _) | (None, Trigger::Blink, _) => (362, 263),
        (Some(Origin::HeadTop), _, _) | (None, Trigger::Tilt, _) => (10, 10),
        (Some(_), _, _) | (None, Trigger::MouthOpen | Trigger::Always, _) => (13, 14),
        (None, Trigger::Smile, 0) => (61, 61),
        (None, Trigger::Smile, _) => (291, 291),
        (None, Trigger::BrowsUp, 0) => (105, 105),
        (None, Trigger::BrowsUp, _) => (334, 334),
    };
    head.mid(a, b)
}

/// Particles have no memory: where each one is follows from the time alone. `width` is a
/// face width in pixels; `from` gives each one's start, told two numbers of its own.
fn emit(width: f32, from: impl Fn(u32, [f32; 2]) -> [f32; 2], e: &Emission, out: &mut Vec<Vertex>) {
    let random = |i: u32, salt: u32| {
        let mut h = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        ((h ^ (h >> 13)) & 0xFFFF) as f32 / 65535.0
    };
    for i in 0..u32::from(e.count) {
        let phase = ((e.time / f64::from(e.life)).fract() as f32 + random(i, 1)).fract();
        let age = phase * e.life;
        let origin = from(i, [random(i, 8), random(i, 9)]);
        let side = (random(i, 2) - 0.5) * e.spread * (age + 0.15) * 2.0;
        let sway = (phase * 9.0 + random(i, 3) * 6.3).sin() * 0.04;
        let drop = e.fall * age + (random(i, 4) - 0.5) * 0.12;
        let centre = [origin[0] + (side + sway) * width, origin[1] + drop * width];
        let fade = (phase * 14.0).min(1.0) * ((1.0 - phase) * 3.0).min(1.0);
        let scale = 0.6 + random(i, 5) * 0.8;
        let turn = (random(i, 6) - 0.5) * 1.2 + (phase - 0.5) * (random(i, 7) - 0.5) * 3.0;
        scene::billboard(
            centre,
            e.size * width * scale * (0.7 + phase * 0.7),
            if e.upright { 0.0 } else { turn },
            e.alpha * fade,
            out,
        );
    }
}

fn draw_full(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    target: &wgpu::TextureView,
    bind: &(wgpu::BindGroup, u32),
    clear: Option<wgpu::Color>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear.unwrap_or(wgpu::Color::BLACK)),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind.0, &[bind.1]);
    pass.draw(0..3, 0..1);
}

fn lut_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    n: u32,
    data: &[u8],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: n,
        height: n,
        depth_or_array_layers: n,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(n * 4),
            rows_per_image: Some(n),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upright_particles_keep_their_sides_straight() {
        let drawn = |upright| {
            let spec = Emission {
                count: 20,
                size: 0.2,
                fall: 1.0,
                spread: 0.0,
                life: 1.0,
                alpha: 1.0,
                time: 0.37,
                upright,
            };
            let mut out = Vec::new();
            emit(100.0, |_, _| [50.0, 50.0], &spec, &mut out);
            out
        };
        // The first two corners of a square share their left side.
        let straight = |v: &[Vertex]| {
            v.chunks(6)
                .all(|s| (s[0].position[0] - s[1].position[0]).abs() < 1e-3)
        };
        assert!(straight(&drawn(true)));
        assert!(!straight(&drawn(false)));
    }
}
