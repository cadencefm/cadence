//! Custom `wgpu 30` + textureless `Slug` GPU rendering engine for Cadence.
//!
//! Renders `DisplayList` through 4 lightweight WGSL pipelines with zero full-res
//! offscreen targets and zero font bitmap atlases:
//! 1. Optional half-res `Rgba8Unorm` selective emissive + 2-pass separable Gaussian bloom (`bloom.wgsl`)
//! 2. Unified single-pass painter-ordered geometry (`sdf_quad.wgsl`, `scope.wgsl`, `slug.wgsl`) directly
//!    onto the swapchain surface across `base`, `base_float`, and `overlay` layers
//! 3. Hardware-additive bloom composite preserving exact Z-order occlusion on any emissive layer

use crate::display::{CurveVertex, DisplayList, DrawCmd, GlyphInstance, QuadInstance};
use crate::font::{global_slug_atlas, SlugCurve};
use crate::theme::Theme;
use anyhow::Result;
use bytemuck::{Pod, Zeroable};

/// Half-resolution bloom ping-pong target format (4 B/px; linear emissive `[0, 2]` scaled by `0.5`).
const BLOOM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Separable phosphor bloom blur step radius in half-resolution texels.
const BLOOM_BLUR_STEP_TEXELS: f32 = 1.35;

/// Spare headroom reserved in initial Slug GPU storage buffers for incremental on-demand Unicode uploads.
const SLUG_CURVES_HEADROOM: usize = 1024;
const SLUG_BANDS_HEADROOM: usize = 4096;

/// Initial per-layer vertex/instance GPU buffer capacities `(quads, curve_verts, glyphs)`.
const BASE_LAYER_CAPS: (usize, usize, usize) = (4096, 16_384, 8192);
const FLOAT_LAYER_CAPS: (usize, usize, usize) = (512, 2048, 1024);
const OVERLAY_LAYER_CAPS: (usize, usize, usize) = (512, 2048, 2048);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlobalsUniform {
    viewport: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurParamsUniform {
    texel_dir: [f32; 2],
    strength: f32,
    _pad: f32,
}

struct BloomTargets {
    width: u32,
    height: u32,
    _bloom_a_tex: wgpu::Texture,
    bloom_a_view: wgpu::TextureView,
    _bloom_b_tex: wgpu::Texture,
    bloom_b_view: wgpu::TextureView,
    blur_h_bg: wgpu::BindGroup,
    blur_v_bg: wgpu::BindGroup,
    composite_bg: wgpu::BindGroup,
}

struct BloomLayouts {
    sampler: wgpu::Sampler,
    blur_bgl: wgpu::BindGroupLayout,
    blur_h_buf: wgpu::Buffer,
    blur_v_buf: wgpu::Buffer,
    composite_buf: wgpu::Buffer,
}

struct GeometryPipelines {
    quad_pipeline: wgpu::RenderPipeline,
    scope_pipeline: wgpu::RenderPipeline,
    slug_pipeline: wgpu::RenderPipeline,
}

struct LayerBuffers {
    label: &'static str,
    quad_buf: wgpu::Buffer,
    quad_cap: usize,
    curve_buf: wgpu::Buffer,
    curve_cap: usize,
    glyph_buf: wgpu::Buffer,
    glyph_cap: usize,
}

pub struct GpuRenderer {
    width: u32,
    height: u32,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    slug_bgl: wgpu::BindGroupLayout,
    slug_curves_buf: wgpu::Buffer,
    slug_curves_cap: usize,
    slug_bands_buf: wgpu::Buffer,
    slug_bands_cap: usize,
    slug_bg: wgpu::BindGroup,
    uploaded_curves_len: usize,
    uploaded_bands_len: usize,
    gpu_alloc_count: u64,
    bloom: BloomLayouts,
    blur_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    main_pipelines: GeometryPipelines,
    emissive_pipelines: GeometryPipelines,
    base_buffers: LayerBuffers,
    base_float_buffers: LayerBuffers,
    overlay_buffers: LayerBuffers,
    bloom_targets: Option<BloomTargets>,
}

impl GpuRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence.globals"),
            size: std::mem::size_of::<GlobalsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence.globals.bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadence.globals.bg"),
            layout: &globals_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buf.as_entire_binding(),
            }],
        });

        let slug_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence.slug.bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let (
            slug_curves_buf,
            slug_curves_cap,
            slug_bands_buf,
            slug_bands_cap,
            uploaded_curves_len,
            uploaded_bands_len,
        ) = global_slug_atlas().with_buffers(|curves, bands| {
            let curves_cap = (curves.len() + SLUG_CURVES_HEADROOM).next_power_of_two();
            let bands_cap = (bands.len() + SLUG_BANDS_HEADROOM).next_power_of_two();
            let curves_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadence.slug_curves"),
                size: (curves_cap * std::mem::size_of::<SlugCurve>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bands_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadence.slug_bands"),
                size: (bands_cap * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if !curves.is_empty() {
                queue.write_buffer(&curves_buf, 0, bytemuck::cast_slice(curves));
            }
            if !bands.is_empty() {
                queue.write_buffer(&bands_buf, 0, bytemuck::cast_slice(bands));
            }
            (
                curves_buf,
                curves_cap,
                bands_buf,
                bands_cap,
                curves.len(),
                bands.len(),
            )
        });
        let slug_bg = create_slug_bind_group(device, &slug_bgl, &slug_curves_buf, &slug_bands_buf);

        let blur_h_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence.blur_h"),
            size: std::mem::size_of::<BlurParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blur_v_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence.blur_v"),
            size: std::mem::size_of::<BlurParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let composite_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence.composite"),
            size: std::mem::size_of::<BlurParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadence.linear_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence.blur.bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let quad_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence.sdf_quad"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sdf_quad.wgsl").into()),
        });
        let scope_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence.scope"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scope.wgsl").into()),
        });
        let slug_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence.slug"),
            source: wgpu::ShaderSource::Wgsl(include_str!("slug.wgsl").into()),
        });
        let bloom_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence.bloom"),
            source: wgpu::ShaderSource::Wgsl(include_str!("bloom.wgsl").into()),
        });

        let geom_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadence.geom.layout"),
            bind_group_layouts: &[Some(&globals_bgl)],
            immediate_size: 0,
        });
        let slug_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadence.slug.layout"),
            bind_group_layouts: &[Some(&globals_bgl), Some(&slug_bgl)],
            immediate_size: 0,
        });

        let main_target = [Some(wgpu::ColorTargetState {
            format: surface_format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        // Premultiplied Porter-Duff OVER on the half-res emissive target preserves exact Z-order
        // occlusion: opaque non-emissive cards and glyphs cleanly occlude glow behind them.
        let emissive_target = [Some(wgpu::ColorTargetState {
            format: BLOOM_FORMAT,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })];

        let quad_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<QuadInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x4,
                1 => Float32x4,
                2 => Float32x4,
                3 => Float32x4,
                4 => Float32x4,
            ],
        };
        let scope_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CurveVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x2,
                1 => Float32,
                2 => Float32,
                3 => Float32x4,
                4 => Float32,
            ],
        };
        let glyph_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlyphInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x2,
                1 => Float32x2,
                2 => Float32x2,
                3 => Float32x4,
                4 => Float32x4,
                5 => Uint32,
                6 => Float32,
            ],
        };

        let make_geom_pipelines =
            |label_prefix: &str, entry_point: &str, targets: &[Option<wgpu::ColorTargetState>]| {
                let quad_pipeline =
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(&format!("{label_prefix}.sdf_quad")),
                        layout: Some(&geom_layout),
                        vertex: wgpu::VertexState {
                            module: &quad_shader,
                            entry_point: Some("vs_main"),
                            compilation_options: Default::default(),
                            buffers: &[Some(quad_vertex_layout.clone())],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &quad_shader,
                            entry_point: Some(entry_point),
                            compilation_options: Default::default(),
                            targets,
                        }),
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let scope_pipeline =
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(&format!("{label_prefix}.scope")),
                        layout: Some(&geom_layout),
                        vertex: wgpu::VertexState {
                            module: &scope_shader,
                            entry_point: Some("vs_main"),
                            compilation_options: Default::default(),
                            buffers: &[Some(scope_vertex_layout.clone())],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &scope_shader,
                            entry_point: Some(entry_point),
                            compilation_options: Default::default(),
                            targets,
                        }),
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let slug_pipeline =
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(&format!("{label_prefix}.slug")),
                        layout: Some(&slug_layout),
                        vertex: wgpu::VertexState {
                            module: &slug_shader,
                            entry_point: Some("vs_main"),
                            compilation_options: Default::default(),
                            buffers: &[Some(glyph_vertex_layout.clone())],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &slug_shader,
                            entry_point: Some(entry_point),
                            compilation_options: Default::default(),
                            targets,
                        }),
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                GeometryPipelines {
                    quad_pipeline,
                    scope_pipeline,
                    slug_pipeline,
                }
            };

        let main_pipelines = make_geom_pipelines("cadence.main", "fs_main", &main_target);
        let emissive_pipelines =
            make_geom_pipelines("cadence.emissive", "fs_emissive", &emissive_target);

        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadence.blur.layout"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });
        let blur_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence.blur.pipeline"),
            layout: Some(&blur_layout),
            vertex: wgpu::VertexState {
                module: &bloom_shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &bloom_shader,
                entry_point: Some("fs_blur"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: BLOOM_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence.composite.pipeline"),
            layout: Some(&blur_layout),
            vertex: wgpu::VertexState {
                module: &bloom_shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &bloom_shader,
                entry_point: Some("fs_composite"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let base_buffers = LayerBuffers::new(
            device,
            "cadence.base",
            BASE_LAYER_CAPS.0,
            BASE_LAYER_CAPS.1,
            BASE_LAYER_CAPS.2,
        );
        let base_float_buffers = LayerBuffers::new(
            device,
            "cadence.base_float",
            FLOAT_LAYER_CAPS.0,
            FLOAT_LAYER_CAPS.1,
            FLOAT_LAYER_CAPS.2,
        );
        let overlay_buffers = LayerBuffers::new(
            device,
            "cadence.overlay",
            OVERLAY_LAYER_CAPS.0,
            OVERLAY_LAYER_CAPS.1,
            OVERLAY_LAYER_CAPS.2,
        );

        let bloom = BloomLayouts {
            sampler,
            blur_bgl,
            blur_h_buf,
            blur_v_buf,
            composite_buf,
        };

        Self {
            width,
            height,
            globals_buf,
            globals_bg,
            slug_bgl,
            slug_curves_buf,
            slug_curves_cap,
            slug_bands_buf,
            slug_bands_cap,
            slug_bg,
            uploaded_curves_len,
            uploaded_bands_len,
            gpu_alloc_count: 0,
            bloom,
            blur_pipeline,
            composite_pipeline,
            main_pipelines,
            emissive_pipelines,
            base_buffers,
            base_float_buffers,
            overlay_buffers,
            bloom_targets: None,
        }
    }

    pub fn resize(&mut self, _device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        // Release old bloom targets immediately; reallocate lazily only if bloom is active.
        self.bloom_targets = None;
    }

    pub fn bloom_targets_allocated(&self) -> bool {
        self.bloom_targets.is_some()
    }

    /// Cumulative count of dynamic GPU buffer/target reallocations since renderer creation.
    #[inline]
    pub fn gpu_alloc_count(&self) -> u64 {
        self.gpu_alloc_count
    }

    /// Incrementally upload any newly compiled on-demand Unicode glyphs from `global_slug_atlas()`
    /// without touching GPU buffers during steady-state rendering.
    fn sync_slug_buffers(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let atlas = global_slug_atlas();
        let (curves_len, bands_len) = atlas.buffer_lengths();
        if curves_len == self.uploaded_curves_len && bands_len == self.uploaded_bands_len {
            return;
        }
        atlas.with_buffers(|curves, bands| {
            let mut rebuild_bg = false;

            if curves.len() > self.slug_curves_cap {
                self.slug_curves_cap = curves.len().next_power_of_two();
                self.slug_curves_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("cadence.slug_curves"),
                    size: (self.slug_curves_cap * std::mem::size_of::<SlugCurve>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.gpu_alloc_count = self.gpu_alloc_count.saturating_add(1);
                queue.write_buffer(&self.slug_curves_buf, 0, bytemuck::cast_slice(curves));
                self.uploaded_curves_len = curves.len();
                rebuild_bg = true;
            } else if curves.len() > self.uploaded_curves_len {
                let offset_bytes =
                    (self.uploaded_curves_len * std::mem::size_of::<SlugCurve>()) as u64;
                queue.write_buffer(
                    &self.slug_curves_buf,
                    offset_bytes,
                    bytemuck::cast_slice(&curves[self.uploaded_curves_len..]),
                );
                self.uploaded_curves_len = curves.len();
            }

            if bands.len() > self.slug_bands_cap {
                self.slug_bands_cap = bands.len().next_power_of_two();
                self.slug_bands_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("cadence.slug_bands"),
                    size: (self.slug_bands_cap * std::mem::size_of::<u32>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.gpu_alloc_count = self.gpu_alloc_count.saturating_add(1);
                queue.write_buffer(&self.slug_bands_buf, 0, bytemuck::cast_slice(bands));
                self.uploaded_bands_len = bands.len();
                rebuild_bg = true;
            } else if bands.len() > self.uploaded_bands_len {
                let offset_bytes = (self.uploaded_bands_len * std::mem::size_of::<u32>()) as u64;
                queue.write_buffer(
                    &self.slug_bands_buf,
                    offset_bytes,
                    bytemuck::cast_slice(&bands[self.uploaded_bands_len..]),
                );
                self.uploaded_bands_len = bands.len();
            }

            if rebuild_bg {
                self.slug_bg = create_slug_bind_group(
                    device,
                    &self.slug_bgl,
                    &self.slug_curves_buf,
                    &self.slug_bands_buf,
                );
            }
        });
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        list: &DisplayList,
        theme: &Theme,
    ) -> Result<()> {
        let w = self.width as f32;
        let h = self.height as f32;

        // 0. Sync any lazily compiled Unicode glyphs from the shared Slug atlas (no-op in steady state).
        self.sync_slug_buffers(device, queue);

        // 1. Upload uniforms and lazily manage half-res Rgba8Unorm bloom ping-pong targets.
        let globals = GlobalsUniform {
            viewport: [w, h],
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));

        let bloom_enabled = theme.glow.bloom_strength > 0.0;
        if !bloom_enabled {
            self.bloom_targets = None;
        }
        let has_base_float = !list.base_float.is_empty();
        let has_overlay = !list.overlay.is_empty();
        let base_bloom_active = bloom_enabled && list.base.emissive_count > 0;
        let float_bloom_active =
            bloom_enabled && has_base_float && list.base_float.emissive_count > 0;
        let overlay_bloom_active = bloom_enabled && has_overlay && list.overlay.emissive_count > 0;
        let bloom_active = base_bloom_active || float_bloom_active || overlay_bloom_active;

        if bloom_active {
            let bloom_w = (self.width / 2).max(1);
            let bloom_h = (self.height / 2).max(1);
            let needs_create = self
                .bloom_targets
                .as_ref()
                .is_none_or(|t| t.width != bloom_w || t.height != bloom_h);
            if needs_create {
                self.bloom_targets = Some(self.bloom.create_targets(device, bloom_w, bloom_h));
                self.gpu_alloc_count = self.gpu_alloc_count.saturating_add(1);
            }
            let bw = bloom_w as f32;
            let bh = bloom_h as f32;
            let blur_h = BlurParamsUniform {
                texel_dir: [BLOOM_BLUR_STEP_TEXELS / bw, 0.0],
                strength: 1.0,
                _pad: 0.0,
            };
            let blur_v = BlurParamsUniform {
                texel_dir: [0.0, BLOOM_BLUR_STEP_TEXELS / bh],
                strength: 1.0,
                _pad: 0.0,
            };
            let composite = BlurParamsUniform {
                texel_dir: [0.0, 0.0],
                strength: theme.glow.bloom_strength,
                _pad: 0.0,
            };
            queue.write_buffer(&self.bloom.blur_h_buf, 0, bytemuck::bytes_of(&blur_h));
            queue.write_buffer(&self.bloom.blur_v_buf, 0, bytemuck::bytes_of(&blur_v));
            queue.write_buffer(&self.bloom.composite_buf, 0, bytemuck::bytes_of(&composite));
        }

        // 2. Upload base, base_float, and overlay geometry & glyph buffers (growing dynamically if needed).
        self.gpu_alloc_count = self
            .gpu_alloc_count
            .saturating_add(self.base_buffers.upload(device, queue, &list.base));
        if has_base_float {
            self.gpu_alloc_count =
                self.gpu_alloc_count
                    .saturating_add(self.base_float_buffers.upload(
                        device,
                        queue,
                        &list.base_float,
                    ));
        }
        if has_overlay {
            self.gpu_alloc_count = self
                .gpu_alloc_count
                .saturating_add(self.overlay_buffers.upload(device, queue, &list.overlay));
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cadence.frame_encoder"),
        });

        let bloom_targets = self.bloom_targets.as_ref();

        // Optional base bloom pre-passes run BEFORE opening `target_view`.
        if base_bloom_active {
            if let Some(bloom) = bloom_targets {
                self.encode_bloom_passes(&mut encoder, bloom, &self.base_buffers, &list.base);
            }
        }

        // Primary swapchain pass: clear canvas, draw `base` + optional base bloom, plus any
        // immediately following non-blooming layers so the common case stays single-pass.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.pass_frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(theme.surface.canvas.to_wgpu_clear()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            self.base_buffers.draw(
                &mut pass,
                &list.base,
                &self.main_pipelines,
                &self.globals_bg,
                &self.slug_bg,
                (self.width, self.height),
                (self.width, self.height),
            );
            pass.set_scissor_rect(0, 0, self.width, self.height);
            if base_bloom_active {
                if let Some(bloom) = bloom_targets {
                    pass.set_pipeline(&self.composite_pipeline);
                    pass.set_bind_group(0, &bloom.composite_bg, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            if has_base_float && !float_bloom_active {
                self.base_float_buffers.draw(
                    &mut pass,
                    &list.base_float,
                    &self.main_pipelines,
                    &self.globals_bg,
                    &self.slug_bg,
                    (self.width, self.height),
                    (self.width, self.height),
                );
            }
            if !float_bloom_active && has_overlay && !overlay_bloom_active {
                self.overlay_buffers.draw(
                    &mut pass,
                    &list.overlay,
                    &self.main_pipelines,
                    &self.globals_bg,
                    &self.slug_bg,
                    (self.width, self.height),
                    (self.width, self.height),
                );
            }
        }

        // Optional selective bloom pass for `base_float` reusing the same half-res targets.
        if float_bloom_active {
            if let Some(bloom) = bloom_targets {
                self.encode_bloom_passes(
                    &mut encoder,
                    bloom,
                    &self.base_float_buffers,
                    &list.base_float,
                );
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.pass_base_float"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            self.base_float_buffers.draw(
                &mut pass,
                &list.base_float,
                &self.main_pipelines,
                &self.globals_bg,
                &self.slug_bg,
                (self.width, self.height),
                (self.width, self.height),
            );
            pass.set_scissor_rect(0, 0, self.width, self.height);
            if let Some(bloom) = bloom_targets {
                pass.set_pipeline(&self.composite_pipeline);
                pass.set_bind_group(0, &bloom.composite_bg, &[]);
                pass.draw(0..3, 0..1);
            }
            if has_overlay && !overlay_bloom_active {
                self.overlay_buffers.draw(
                    &mut pass,
                    &list.overlay,
                    &self.main_pipelines,
                    &self.globals_bg,
                    &self.slug_bg,
                    (self.width, self.height),
                    (self.width, self.height),
                );
            }
        }

        // Optional selective bloom pass for `overlay` when a modal emits emissive highlights.
        if overlay_bloom_active {
            if let Some(bloom) = bloom_targets {
                self.encode_bloom_passes(&mut encoder, bloom, &self.overlay_buffers, &list.overlay);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.pass_overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            self.overlay_buffers.draw(
                &mut pass,
                &list.overlay,
                &self.main_pipelines,
                &self.globals_bg,
                &self.slug_bg,
                (self.width, self.height),
                (self.width, self.height),
            );
            pass.set_scissor_rect(0, 0, self.width, self.height);
            if let Some(bloom) = bloom_targets {
                pass.set_pipeline(&self.composite_pipeline);
                pass.set_bind_group(0, &bloom.composite_bg, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        queue.submit(Some(encoder.finish()));
        Ok(())
    }

    fn encode_bloom_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        bloom: &BloomTargets,
        buffers: &LayerBuffers,
        layer: &crate::display::DisplayLayer,
    ) {
        // Pass 1: Half-res selective emissive geometry & glyphs in exact painter's order (bloom_b).
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.pass_emissive"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &bloom.bloom_b_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            buffers.draw(
                &mut pass,
                layer,
                &self.emissive_pipelines,
                &self.globals_bg,
                &self.slug_bg,
                (self.width, self.height),
                (bloom.width, bloom.height),
            );
        }

        // Pass 2a: Half-res horizontal phosphor blur (bloom_b -> bloom_a).
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.pass_bloom_h"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &bloom.bloom_a_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &bloom.blur_h_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // Pass 2b: Half-res vertical phosphor blur (bloom_a -> bloom_b).
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.pass_bloom_v"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &bloom.bloom_b_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &bloom.blur_v_bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn create_slug_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    curves_buf: &wgpu::Buffer,
    bands_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cadence.slug.bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: curves_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: bands_buf.as_entire_binding(),
            },
        ],
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivePipeline {
    None,
    Quads,
    Curves,
    Glyphs,
}

impl LayerBuffers {
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        quad_cap: usize,
        curve_cap: usize,
        glyph_cap: usize,
    ) -> Self {
        let quad_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (quad_cap * std::mem::size_of::<QuadInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let curve_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (curve_cap * std::mem::size_of::<CurveVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let glyph_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (glyph_cap * std::mem::size_of::<GlyphInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            label,
            quad_buf,
            quad_cap,
            curve_buf,
            curve_cap,
            glyph_buf,
            glyph_cap,
        }
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layer: &crate::display::DisplayLayer,
    ) -> u64 {
        let mut allocs = 0u64;
        if layer.quads.len() > self.quad_cap {
            self.quad_cap = layer.quads.len().next_power_of_two();
            self.quad_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: (self.quad_cap * std::mem::size_of::<QuadInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            allocs += 1;
        }
        if !layer.quads.is_empty() {
            queue.write_buffer(&self.quad_buf, 0, bytemuck::cast_slice(&layer.quads));
        }

        if layer.curve_vertices.len() > self.curve_cap {
            self.curve_cap = layer.curve_vertices.len().next_power_of_two();
            self.curve_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: (self.curve_cap * std::mem::size_of::<CurveVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            allocs += 1;
        }
        if !layer.curve_vertices.is_empty() {
            queue.write_buffer(
                &self.curve_buf,
                0,
                bytemuck::cast_slice(&layer.curve_vertices),
            );
        }

        if layer.glyphs.len() > self.glyph_cap {
            self.glyph_cap = layer.glyphs.len().next_power_of_two();
            self.glyph_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: (self.glyph_cap * std::mem::size_of::<GlyphInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            allocs += 1;
        }
        if !layer.glyphs.is_empty() {
            queue.write_buffer(&self.glyph_buf, 0, bytemuck::cast_slice(&layer.glyphs));
        }

        allocs
    }

    #[allow(clippy::too_many_arguments)]
    fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        layer: &crate::display::DisplayLayer,
        pipelines: &'a GeometryPipelines,
        globals_bg: &'a wgpu::BindGroup,
        slug_bg: &'a wgpu::BindGroup,
        (src_w, src_h): (u32, u32),
        (dst_w, dst_h): (u32, u32),
    ) {
        if layer.commands.is_empty() {
            return;
        }
        let scale_x = dst_w as f32 / src_w.max(1) as f32;
        let scale_y = dst_h as f32 / src_h.max(1) as f32;
        let mut active = ActivePipeline::None;
        let mut last_scissor: Option<(u32, u32, u32, u32)> = None;

        for cmd in &layer.commands {
            match *cmd {
                DrawCmd::Quads(batch) => {
                    let Some(scissor) =
                        scissor_rect_scaled(batch.clip, scale_x, scale_y, dst_w, dst_h)
                    else {
                        continue;
                    };
                    if active != ActivePipeline::Quads {
                        pass.set_pipeline(&pipelines.quad_pipeline);
                        pass.set_bind_group(0, globals_bg, &[]);
                        pass.set_vertex_buffer(0, self.quad_buf.slice(..));
                        active = ActivePipeline::Quads;
                    }
                    if last_scissor != Some(scissor) {
                        pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                        last_scissor = Some(scissor);
                    }
                    pass.draw(0..6, batch.start..batch.start + batch.count);
                }
                DrawCmd::Curves(batch) => {
                    let Some(scissor) =
                        scissor_rect_scaled(batch.clip, scale_x, scale_y, dst_w, dst_h)
                    else {
                        continue;
                    };
                    if active != ActivePipeline::Curves {
                        pass.set_pipeline(&pipelines.scope_pipeline);
                        pass.set_bind_group(0, globals_bg, &[]);
                        pass.set_vertex_buffer(0, self.curve_buf.slice(..));
                        active = ActivePipeline::Curves;
                    }
                    if last_scissor != Some(scissor) {
                        pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                        last_scissor = Some(scissor);
                    }
                    pass.draw(batch.start..batch.start + batch.count, 0..1);
                }
                DrawCmd::Glyphs(batch) => {
                    let Some(scissor) =
                        scissor_rect_scaled(batch.clip, scale_x, scale_y, dst_w, dst_h)
                    else {
                        continue;
                    };
                    if active != ActivePipeline::Glyphs {
                        pass.set_pipeline(&pipelines.slug_pipeline);
                        pass.set_bind_group(0, globals_bg, &[]);
                        pass.set_bind_group(1, slug_bg, &[]);
                        pass.set_vertex_buffer(0, self.glyph_buf.slice(..));
                        active = ActivePipeline::Glyphs;
                    }
                    if last_scissor != Some(scissor) {
                        pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                        last_scissor = Some(scissor);
                    }
                    pass.draw(0..6, batch.start..batch.start + batch.count);
                }
            }
        }
    }
}

fn scissor_rect_scaled(
    clip: crate::display::Rect,
    scale_x: f32,
    scale_y: f32,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32, u32, u32)> {
    let x0 = (clip.x * scale_x).floor().clamp(0.0, max_w as f32) as u32;
    let y0 = (clip.y * scale_y).floor().clamp(0.0, max_h as f32) as u32;
    let x1 = (clip.right() * scale_x).ceil().clamp(0.0, max_w as f32) as u32;
    let y1 = (clip.bottom() * scale_y).ceil().clamp(0.0, max_h as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

impl BloomLayouts {
    fn create_targets(
        &self,
        device: &wgpu::Device,
        bloom_width: u32,
        bloom_height: u32,
    ) -> BloomTargets {
        let make_tex = |label| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: bloom_width,
                    height: bloom_height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: BLOOM_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };

        let (bloom_a_tex, bloom_a_view) = make_tex("cadence.bloom_a");
        let (bloom_b_tex, bloom_b_view) = make_tex("cadence.bloom_b");

        let make_bg = |label, view: &wgpu::TextureView, buf: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.blur_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: buf.as_entire_binding(),
                    },
                ],
            })
        };

        let blur_h_bg = make_bg("cadence.blur_h.bg", &bloom_b_view, &self.blur_h_buf);
        let blur_v_bg = make_bg("cadence.blur_v.bg", &bloom_a_view, &self.blur_v_buf);
        let composite_bg = make_bg("cadence.composite.bg", &bloom_b_view, &self.composite_buf);

        BloomTargets {
            width: bloom_width,
            height: bloom_height,
            _bloom_a_tex: bloom_a_tex,
            bloom_a_view,
            _bloom_b_tex: bloom_b_tex,
            bloom_b_view,
            blur_h_bg,
            blur_v_bg,
            composite_bg,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::{DisplayList, Rect, TextAlign};
    use cadence_app::view::FontFamily;

    #[test]
    fn scissor_rect_scaled_clamps_full_and_half_resolution_bounds() {
        assert_eq!(
            scissor_rect_scaled(Rect::new(10.2, 20.8, 100.5, 50.1), 1.0, 1.0, 200, 100),
            Some((10, 20, 101, 51))
        );
        assert_eq!(
            scissor_rect_scaled(Rect::new(10.0, 20.0, 100.0, 50.0), 0.5, 0.5, 100, 50),
            Some((5, 10, 50, 25))
        );
        let sx = 50.0 / 101.0;
        let sy = 33.0 / 67.0;
        let (x, y, w, h) = scissor_rect_scaled(Rect::new(0.0, 0.0, 101.0, 67.0), sx, sy, 50, 33)
            .expect("full viewport scissor");
        assert!(x + w <= 50 && y + h <= 33 && w == 50 && h == 33);
        assert_eq!(
            scissor_rect_scaled(Rect::new(250.0, 10.0, 50.0, 20.0), 0.5, 0.5, 100, 50),
            None
        );
        assert_eq!(
            scissor_rect_scaled(Rect::new(10.0, 10.0, 0.0, 20.0), 0.5, 0.5, 100, 50),
            None
        );
    }

    #[test]
    fn slug_text_recording_emits_unligated_glyphs_for_both_embedded_families() {
        let theme = Theme::cadence_dark();
        for family in [FontFamily::IntelOneMono, FontFamily::JetBrainsMono] {
            let mut dl = DisplayList::new(640.0, 120.0, 1.0);
            dl.set_font_family(family);
            for sample in ["-/=", "!=", "->", "=>", "<=", ">=", "</>", "..."] {
                dl.clear();
                dl.text(
                    Rect::new(10.0, 10.0, 200.0, 24.0),
                    sample,
                    12.0,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );
                assert_eq!(
                    dl.base.glyphs.len(),
                    sample.chars().count(),
                    "{family:?}: {sample:?} must emit one literal Slug glyph per character"
                );
                assert_eq!(dl.first_missing_glyph(), None);
            }
        }
    }
}
