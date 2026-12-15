//! The bloom: the light glowing shapes give, spread around them and added over
//! their layer.
//!
//! A layer that glows is drawn once more, each shape giving its light times its
//! glow and hiding what it covers, into a target whose texel spans [`TEXEL_POINTS`].
//! That light is spread by a Gaussian, across and then down, and added over the
//! layer once its shapes are painted. The spread is the same in points at every
//! scale, so a frame looks the same at one pixel to the point and at two.

use crate::shader::{self, Figure, SCREEN, SCREEN_CORNERS};
use crate::{Cost, Size, LIGHT};
use bytemuck::{Pod, Zeroable};

/// How many points one texel of the bloom spans. Light spread over several points
/// needs no finer grid, and on a screen of two pixels to the point the bloom is
/// drawn at a quarter of the frame's texels.
pub(crate) const TEXEL_POINTS: f32 = 1.0;
/// How far a glowing shape's light spreads: the standard deviation of the Gaussian
/// it is spread by, in points.
const SPREAD_POINTS: f32 = 2.3;
/// Where the Gaussian is cut off, in standard deviations. Under three tenths of a
/// percent of the light lies further, and what is kept is weighed to add up to all.
const REACH_DEVIATIONS: f32 = 3.0;
/// The most taps a pass of the spread reads: the centre, then pairs of texels either
/// side, each pair read at once between its two.
const TAPS: usize = 8;

/// A spread along one axis, as its shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Kernel {
    /// How far one texel lies along the axis, in the source's coordinates.
    step: [f32; 2],
    taps: u32,
    unused: u32,
    /// Each tap's distance from the centre in texels, and its weight.
    kernel: [[f32; 4]; TAPS],
}

/// Where the bloom lies under the frame, as the pass that adds it reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Reach {
    /// The bloom's coordinates per pixel of the frame.
    scale: [f32; 2],
    unused: [f32; 2],
}

/// The Gaussian's taps, each a distance from the centre in texels and a weight, the
/// centre first, and how many there are.
fn gaussian() -> ([[f32; 4]; TAPS], u32) {
    let deviation = SPREAD_POINTS / TEXEL_POINTS;
    let reach = (REACH_DEVIATIONS * deviation).ceil() as u32;
    let weight = |texel: u32| (-((texel * texel) as f32) / (2.0 * deviation * deviation)).exp();
    let total = weight(0) + 2.0 * (1..=reach).map(weight).sum::<f32>();
    let mut taps = [[0.0; 4]; TAPS];
    taps[0] = [0.0, weight(0) / total, 0.0, 0.0];
    let mut count = 1;
    for first in (1..=reach).step_by(2) {
        if count == TAPS {
            break;
        }
        let (near, far) = (
            weight(first),
            if first < reach {
                weight(first + 1)
            } else {
                0.0
            },
        );
        let both = near + far;
        // Read between the two texels where the filter weighs them as they weigh.
        let at = (first as f32 * near + (first + 1) as f32 * far) / both;
        taps[count] = [at, both / total, 0.0, 0.0];
        count += 1;
    }
    (taps, count as u32)
}

/// The three targets a bloom is made in, for one size.
struct Targets {
    size: Size,
    /// The light the shapes give.
    light: wgpu::TextureView,
    /// Each bind group reads one target: the light spread across, that spread
    /// down, and the result added over the frame.
    across: wgpu::BindGroup,
    down: wgpu::BindGroup,
    add: wgpu::BindGroup,
    across_view: wgpu::TextureView,
    result_view: wgpu::TextureView,
}

pub(crate) struct Bloom {
    layout: wgpu::BindGroupLayout,
    spread: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    kernels: [wgpu::Buffer; 2],
    reach: wgpu::Buffer,
    held: Option<Reach>,
    targets: Option<Targets>,
}

impl Bloom {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence.bloom"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(2, uniform),
                entry(3, uniform),
            ],
        });
        let module = shader::module(
            device,
            "cadence.bloom",
            &[("KERNEL_TAPS", Figure::Count(TAPS as u32))],
            &[SCREEN, include_str!("shaders/bloom.wgsl")],
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadence.bloom"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cadence.bloom"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("cover"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: LIGHT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let adding = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let spread = pipeline("spread", None);
        let add = pipeline(
            "add",
            Some(wgpu::BlendState {
                color: adding,
                alpha: adding,
            }),
        );
        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            layout,
            spread,
            add,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("cadence.bloom"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            kernels: [
                buffer("cadence.bloom.across", size_of::<Kernel>()),
                buffer("cadence.bloom.down", size_of::<Kernel>()),
            ],
            reach: buffer("cadence.bloom.reach", size_of::<Reach>()),
            held: None,
            targets: None,
        }
    }

    /// How many of the frame's pixels a texel of the bloom spans at a scale.
    pub(crate) fn texel(pixels_per_point: f32) -> f32 {
        pixels_per_point * TEXEL_POINTS
    }

    /// Readies the targets for a frame of `frame` pixels, keeping those it has when
    /// they fit, and gives their size in texels.
    pub(crate) fn fit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: Size,
        pixels_per_point: f32,
        cost: &mut Cost,
    ) -> Size {
        let texel = Self::texel(pixels_per_point);
        let texels = |pixels: u32| ((pixels as f32 / texel).ceil() as u32).max(1);
        let size = Size {
            width: texels(frame.width),
            height: texels(frame.height),
        };
        if self
            .targets
            .as_ref()
            .is_none_or(|targets| targets.size != size)
        {
            self.targets = Some(self.make(device, queue, size));
            cost.made += 3;
        }
        let reach = Reach {
            scale: [
                1.0 / (size.width as f32 * texel),
                1.0 / (size.height as f32 * texel),
            ],
            unused: [0.0; 2],
        };
        if self.held != Some(reach) {
            queue.write_buffer(&self.reach, 0, bytemuck::bytes_of(&reach));
            self.held = Some(reach);
        }
        size
    }

    /// Where the shapes give their light: cleared, then drawn into in painter's order.
    pub(crate) fn light(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|targets| &targets.light)
    }

    /// Spreads the light across and then down, and gives how many passes it took.
    pub(crate) fn spread(&self, encoder: &mut wgpu::CommandEncoder) -> u32 {
        let Some(targets) = &self.targets else {
            return 0;
        };
        let passes = [
            (&targets.across, &targets.across_view),
            (&targets.down, &targets.result_view),
        ];
        for (group, view) in passes {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence.bloom.spread"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.spread);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..SCREEN_CORNERS, 0..1);
        }
        passes.len() as u32
    }

    /// Adds the spread light over the frame a pass is drawing.
    pub(crate) fn add(&self, pass: &mut wgpu::RenderPass<'_>, frame: Size) {
        let Some(targets) = &self.targets else {
            return;
        };
        pass.set_scissor_rect(0, 0, frame.width, frame.height);
        pass.set_pipeline(&self.add);
        pass.set_bind_group(0, &targets.add, &[]);
        pass.draw(0..SCREEN_CORNERS, 0..1);
    }

    fn make(&self, device: &wgpu::Device, queue: &wgpu::Queue, size: Size) -> Targets {
        let view = |label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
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
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let light = view("cadence.bloom.light");
        let across_view = view("cadence.bloom.across");
        let result_view = view("cadence.bloom.result");
        let (taps, count) = gaussian();
        let steps = [
            [1.0 / size.width as f32, 0.0],
            [0.0, 1.0 / size.height as f32],
        ];
        for (buffer, step) in self.kernels.iter().zip(steps) {
            let kernel = Kernel {
                step,
                taps: count,
                unused: 0,
                kernel: taps,
            };
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(&kernel));
        }
        let group = |source: &wgpu::TextureView, kernel: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadence.bloom"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: kernel.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.reach.as_entire_binding(),
                    },
                ],
            })
        };
        let [across_kernel, down_kernel] = &self.kernels;
        Targets {
            size,
            across: group(&light, across_kernel),
            down: group(&across_view, down_kernel),
            add: group(&result_view, across_kernel),
            light,
            across_view,
            result_view,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spread_keeps_all_the_light_and_spreads_it_as_far_as_named() {
        let (taps, count) = gaussian();
        let count = count as usize;
        assert!(count <= TAPS);
        let total = taps[0][1] + 2.0 * taps[1..count].iter().map(|tap| tap[1]).sum::<f32>();
        assert!((total - 1.0).abs() < 1e-6, "{total}");
        // A tap between two texels reads each as near as it is to it, so the
        // texels' own weights, and with them the spread's deviation, come back.
        let mut variance = 0.0;
        for (pair, tap) in taps[1..count].iter().enumerate() {
            let near = (2 * pair + 1) as f32;
            let [at, weight, ..] = *tap;
            assert!((near..=near + 1.0).contains(&at), "{at}");
            let (on_near, on_far) = (weight * (near + 1.0 - at), weight * (at - near));
            variance += 2.0 * (on_near * near * near + on_far * (near + 1.0) * (near + 1.0));
        }
        let ratio = variance.sqrt() / (SPREAD_POINTS / TEXEL_POINTS);
        assert!(ratio > 0.98 && ratio < 1.0, "{ratio}");
    }
}
