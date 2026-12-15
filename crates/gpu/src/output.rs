//! The frame's light, and the pass that writes it out as sRGB bytes.

use crate::color::srgb;
use crate::shader::{self, Figure, SCREEN, SCREEN_CORNERS};
use crate::{Cost, Size, LIGHT};

/// The light a frame is painted in, for one size.
struct Frame {
    size: Size,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

pub(crate) struct Output {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    /// The pipeline writing each format written so far.
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    frame: Option<Frame>,
}

impl Output {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence.output"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadence.output"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = shader::module(
            device,
            "cadence.output",
            &[
                ("SCREEN_CORNERS", Figure::Count(SCREEN_CORNERS)),
                ("SRGB_LINEAR_KNEE", Figure::Real(srgb::LINEAR_KNEE)),
                ("SRGB_SLOPE", Figure::Real(srgb::SLOPE)),
                ("SRGB_GAMMA", Figure::Real(srgb::GAMMA)),
                ("SRGB_OFFSET", Figure::Real(srgb::OFFSET)),
            ],
            &[SCREEN, include_str!("shaders/output.wgsl")],
        );
        Self {
            layout,
            pipeline_layout,
            module,
            pipelines: Vec::new(),
            frame: None,
        }
    }

    /// Readies a pipeline that writes `format`, if there is none yet.
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.pipelines.iter().any(|(written, _)| *written == format) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence.output"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some("cover"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("encode"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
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
        self.pipelines.push((format, pipeline));
    }

    /// Readies the light a frame of `size` is painted in, kept while the size holds.
    pub(crate) fn fit(&mut self, device: &wgpu::Device, size: Size, cost: &mut Cost) {
        if self.frame.as_ref().is_none_or(|frame| frame.size != size) {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("cadence.frame"),
                    size: wgpu::Extent3d {
                        width: size.width,
                        height: size.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: LIGHT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadence.frame"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            cost.made += 1;
            self.frame = Some(Frame { size, view, group });
        }
    }

    /// The light the frame is painted in, once it is readied.
    pub(crate) fn light(&self) -> Option<&wgpu::TextureView> {
        self.frame.as_ref().map(|frame| &frame.view)
    }

    /// Writes the frame's light into `target`, as `format` holds it, and says
    /// whether it could: the frame is readied and the format prepared.
    pub(crate) fn write(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) -> bool {
        let pipeline = self
            .pipelines
            .iter()
            .find(|(written, _)| *written == format);
        let (Some(frame), Some((_, pipeline))) = (&self.frame, pipeline) else {
            return false;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadence.output"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &frame.group, &[]);
        pass.draw(0..SCREEN_CORNERS, 0..1);
        true
    }
}
