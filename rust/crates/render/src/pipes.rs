//! All pipelines, built once.

use std::cell::OnceCell;

use wgpu::*;

use crate::gpu::{DEPTH, FORMAT};

/// How a geometry pass treats colour and depth.
#[derive(Clone, Copy, PartialEq)]
pub enum Mesh {
    /// Writes depth only.
    Occluder,
    /// Premultiplied art, hidden where the head is in front.
    Over,
    Multiply,
    /// Premultiplied art on top of everything.
    Free,
    /// Face paint, over or multiplied, that keeps off hair.
    PaintOver,
    PaintMultiply,
    /// Face paint in soft light.
    SoftLight,
    /// Art kept behind the person.
    Behind,
}

pub struct Pipes {
    pub layout: BindGroupLayout,
    pub sampler: Sampler,
    pub frame: RenderPipeline,
    pub unpack: RenderPipeline,
    pub color: RenderPipeline,
    pub picture: RenderPipeline,
    pub look: RenderPipeline,
    pub vignette: RenderPipeline,
    pub grain: RenderPipeline,
    pub shrink: RenderPipeline,
    pub bright: RenderPipeline,
    pub backdrop: RenderPipeline,
    pub blur: RenderPipeline,
    pub bloom: RenderPipeline,
    pub compose: RenderPipeline,
    pub warp: RenderPipeline,
    pub cube: RenderPipeline,
    pub style: RenderPipeline,
    pub fade: RenderPipeline,
    /// Made when first worn: a layer nobody wears costs nothing, not even a compile.
    tone: OnceCell<RenderPipeline>,
    light: OnceCell<RenderPipeline>,
    paint_over: OnceCell<RenderPipeline>,
    paint_multiply: OnceCell<RenderPipeline>,
    soft_light: OnceCell<RenderPipeline>,
    behind: OnceCell<RenderPipeline>,
    module: ShaderModule,
    pipeline_layout: PipelineLayout,
    pub occluder: RenderPipeline,
    pub over: RenderPipeline,
    pub multiply: RenderPipeline,
    pub free: RenderPipeline,
}

impl Pipes {
    pub fn new(device: &Device) -> Self {
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("open-camera"),
            source: ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let texture = |binding, dimension| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: dimension,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1, TextureViewDimension::D2),
                texture(2, TextureViewDimension::D2),
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                texture(4, TextureViewDimension::D3),
                texture(5, TextureViewDimension::D2),
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..SamplerDescriptor::default()
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let build = |vs: &str, fs: &str, blend, write, depth, mesh| {
            pipeline(
                device,
                (&module, &pipeline_layout),
                (vs, fs),
                blend,
                write,
                depth,
                mesh,
            )
        };
        let full = |fs: &str| build("vs_full", fs, None, ColorWrites::ALL, None, false);
        let multiply = multiply_blend();
        let over = BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let geometry =
            |blend, write, depth| build("vs_mesh", "fs_sprite", blend, write, Some(depth), true);
        Self {
            frame: full("fs_frame"),
            unpack: full("fs_unpack"),
            color: full("fs_color"),
            picture: full("fs_picture"),
            look: full("fs_look"),
            vignette: full("fs_vignette"),
            grain: full("fs_grain"),
            shrink: full("fs_shrink"),
            bright: full("fs_bright"),
            backdrop: full("fs_backdrop"),
            blur: full("fs_blur"),
            bloom: full("fs_bloom"),
            compose: full("fs_compose"),
            warp: full("fs_warp"),
            cube: full("fs_cube"),
            style: full("fs_style"),
            fade: full("fs_fade"),
            tone: OnceCell::new(),
            light: OnceCell::new(),
            paint_over: OnceCell::new(),
            paint_multiply: OnceCell::new(),
            soft_light: OnceCell::new(),
            behind: OnceCell::new(),
            occluder: geometry(None, ColorWrites::empty(), (true, CompareFunction::Less)),
            over: geometry(
                Some(over),
                ColorWrites::ALL,
                (false, CompareFunction::LessEqual),
            ),
            multiply: geometry(
                Some(multiply),
                ColorWrites::ALL,
                (false, CompareFunction::LessEqual),
            ),
            free: geometry(
                Some(over),
                ColorWrites::ALL,
                (false, CompareFunction::Always),
            ),
            layout,
            sampler,
            module,
            pipeline_layout,
        }
    }

    fn lazy<'a>(
        &self,
        cell: &'a OnceCell<RenderPipeline>,
        device: &Device,
        (vs, fs): (&str, &str),
        blend: Option<BlendState>,
        depth: Option<(bool, CompareFunction)>,
    ) -> &'a RenderPipeline {
        cell.get_or_init(|| {
            pipeline(
                device,
                (&self.module, &self.pipeline_layout),
                (vs, fs),
                blend,
                ColorWrites::ALL,
                depth,
                depth.is_some(),
            )
        })
    }

    pub fn tone(&self, device: &Device) -> &RenderPipeline {
        self.lazy(&self.tone, device, ("vs_full", "fs_tone"), None, None)
    }

    pub fn light(&self, device: &Device) -> &RenderPipeline {
        self.lazy(&self.light, device, ("vs_full", "fs_light"), None, None)
    }

    fn paint<'a>(
        &self,
        cell: &'a OnceCell<RenderPipeline>,
        device: &Device,
        blend: BlendState,
    ) -> &'a RenderPipeline {
        let depth = Some((false, CompareFunction::LessEqual));
        self.lazy(cell, device, ("vs_mesh", "fs_paint"), Some(blend), depth)
    }

    pub fn mesh(&self, device: &Device, mesh: Mesh) -> &RenderPipeline {
        match mesh {
            Mesh::Occluder => &self.occluder,
            Mesh::Over => &self.over,
            Mesh::Multiply => &self.multiply,
            Mesh::Free => &self.free,
            Mesh::PaintOver => self.paint(
                &self.paint_over,
                device,
                BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            ),
            Mesh::PaintMultiply => self.paint(&self.paint_multiply, device, multiply_blend()),
            Mesh::SoftLight => self.lazy(
                &self.soft_light,
                device,
                ("vs_mesh", "fs_soft"),
                Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                Some((false, CompareFunction::LessEqual)),
            ),
            Mesh::Behind => self.lazy(
                &self.behind,
                device,
                ("vs_mesh", "fs_behind"),
                Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                Some((false, CompareFunction::Always)),
            ),
        }
    }
}

fn multiply_blend() -> BlendState {
    BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::Dst,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::Zero,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
    }
}

fn pipeline(
    device: &Device,
    (module, layout): (&ShaderModule, &PipelineLayout),
    (vs, fs): (&str, &str),
    blend: Option<BlendState>,
    write: ColorWrites,
    depth: Option<(bool, CompareFunction)>,
    mesh: bool,
) -> RenderPipeline {
    let attributes = vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32];
    let buffers = [Some(VertexBufferLayout {
        array_stride: 24,
        step_mode: VertexStepMode::Vertex,
        attributes: &attributes,
    })];
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(fs),
        layout: Some(layout),
        vertex: VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: if mesh { &buffers } else { &[] },
        },
        primitive: PrimitiveState::default(),
        depth_stencil: depth.map(|(write, compare)| DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(write),
            depth_compare: Some(compare),
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        }),
        multisample: MultisampleState::default(),
        fragment: Some(FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(ColorTargetState {
                format: FORMAT,
                blend,
                write_mask: write,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
