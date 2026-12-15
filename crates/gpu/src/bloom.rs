//! The bloom: the light glowing shapes give, spread around them and added over
//! their layer.
//!
//! A layer that glows is drawn once more, each shape giving its light times its
//! glow and hiding what it covers, into a target whose texel is a share of the
//! spread, [`DEVIATION_TEXELS`] to a deviation. That light is spread by a Gaussian,
//! across and then down, and added over the layer once its shapes are painted. The
//! spread is the display list's, in points, so a frame looks the same at one pixel
//! to the point and at two.

use crate::shader::{self, Figure, SCREEN, SCREEN_CORNERS};
use crate::{Cost, Size, LIGHT};
use bytemuck::{Pod, Zeroable};

/// How many texels of the bloom one deviation of its spread spans, where a pixel is
/// no larger: enough that the Gaussian is read smoothly from texel to texel, and no
/// more, so the light is drawn and spread on as coarse a grid as it can be.
const DEVIATION_TEXELS: f32 = 2.3;
/// Where the Gaussian is cut off, in standard deviations. Under three tenths of a
/// percent of the light lies further, and what is kept is weighed to add up to all.
const REACH_DEVIATIONS: f32 = 3.0;
/// The most taps a pass of the spread reads: the centre, then pairs of texels either
/// side, each pair read at once between its two. Enough for the widest spread, at
/// [`DEVIATION_TEXELS`], out to [`REACH_DEVIATIONS`].
const TAPS: usize = 8;
/// The most texels either side of the centre [`TAPS`] read.
const TAPPED: u32 = 2 * (TAPS as u32 - 1);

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

/// The Gaussian of a deviation of `deviation` texels as taps, each a distance from
/// the centre in texels and a weight, the centre first, and how many there are. The
/// weights add up to all the light.
fn gaussian(deviation: f32) -> ([[f32; 4]; TAPS], u32) {
    let mut taps = [[0.0; 4]; TAPS];
    taps[0] = [0.0, 1.0, 0.0, 0.0];
    let reach = (REACH_DEVIATIONS * deviation).ceil();
    // A deviation that is not a number, or no more than nothing, spreads nothing.
    if reach.is_nan() || reach < 1.0 {
        return (taps, 1);
    }
    let reach = (reach as u32).min(TAPPED);
    let weight = |texel: u32| (-((texel * texel) as f32) / (2.0 * deviation * deviation)).exp();
    let mut count = 1;
    for first in (1..=reach).step_by(2) {
        let near = weight(first);
        let far = if first < reach {
            weight(first + 1)
        } else {
            0.0
        };
        let both = near + far;
        // Read between the two texels where the filter weighs them as they weigh.
        let at = first as f32 + far / both;
        taps[count] = [at, both, 0.0, 0.0];
        count += 1;
    }
    let total = taps[0][1] + 2.0 * taps[1..count].iter().map(|tap| tap[1]).sum::<f32>();
    for tap in &mut taps[..count] {
        tap[1] /= total;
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
    /// The deviation in texels and the size the kernels were last written for.
    written: Option<(f32, Size)>,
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
            &[
                ("SCREEN_CORNERS", Figure::Count(SCREEN_CORNERS)),
                ("KERNEL_TAPS", Figure::Count(TAPS as u32)),
            ],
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
            written: None,
            targets: None,
        }
    }

    /// How many of the frame's pixels a texel of the bloom spans for a spread of
    /// `reach` pixels: a share of the spread, and never less than a pixel.
    pub(crate) fn texel(reach: f32) -> f32 {
        (reach / DEVIATION_TEXELS).max(1.0)
    }

    /// Readies the targets and the spread for a frame of `frame` pixels and a spread
    /// of `reach` pixels, keeping what it has where it fits, and gives the targets'
    /// size in texels.
    pub(crate) fn fit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: Size,
        reach: f32,
        cost: &mut Cost,
    ) -> Size {
        let texel = Self::texel(reach);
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
            self.targets = Some(self.make(device, size));
            cost.made += 3;
        }
        let deviation = reach / texel;
        if self.written != Some((deviation, size)) {
            let (taps, count) = gaussian(deviation);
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
            self.written = Some((deviation, size));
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

    fn make(&self, device: &wgpu::Device, size: Size) -> Targets {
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
        for deviation in [1.5, 2.0, DEVIATION_TEXELS] {
            let (taps, count) = gaussian(deviation);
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
            let ratio = variance.sqrt() / deviation;
            assert!(ratio > 0.98 && ratio < 1.0, "{deviation}: {ratio}");
        }
    }

    #[test]
    fn the_widest_spread_is_read_out_to_its_reach() {
        assert!((REACH_DEVIATIONS * DEVIATION_TEXELS).ceil() as u32 <= TAPPED);
    }

    #[test]
    fn no_spread_leaves_the_light_where_it_was_given() {
        for deviation in [0.0, -1.0, f32::NAN] {
            let (taps, count) = gaussian(deviation);
            assert_eq!((count, taps[0]), (1, [0.0, 1.0, 0.0, 0.0]));
        }
    }

    #[test]
    fn a_texel_of_the_bloom_is_a_share_of_its_spread_and_never_less_than_a_pixel() {
        assert!((Bloom::texel(4.6) - 2.0).abs() < 1e-6);
        assert_eq!(Bloom::texel(0.5), 1.0);
        assert_eq!(Bloom::texel(0.0), 1.0);
    }
}
