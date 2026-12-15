//! What the device draws shapes with: for each kind a pipeline that paints and one
//! that gives the bloom its light, the kind's instances, and what its fragments read.

use crate::buffer::Grown;
use crate::kind::Kind;
use crate::outline::Outlines;
use crate::plan::{Batch, Plan};
use crate::shader::{self, Figure, SHAPE, SHAPE_CORNERS};
use crate::{Cost, Size, LIGHT};
use bytemuck::{Pod, Zeroable};

/// What a pass draws of each shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// The shape as it is seen.
    Paint,
    /// The light it gives the bloom.
    Glow,
}

impl Look {
    const ALL: [Self; 2] = [Self::Paint, Self::Glow];

    const fn index(self) -> usize {
        self as usize
    }

    const fn entry(self) -> &'static str {
        match self {
            Self::Paint => "paint",
            Self::Glow => "glow",
        }
    }
}

/// Where a target lies in the frame, as every shape's shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct Placing {
    /// How many of the frame's pixels the target spans, across and down.
    pub(crate) extent: [f32; 2],
    /// How many of the frame's pixels a texel of the target spans.
    pub(crate) texel: f32,
    /// How many of the frame's pixels a point spans.
    pub(crate) point: f32,
}

/// A placing as the device holds it, written only when it changes.
struct Placed {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    held: Option<Placing>,
}

pub(crate) struct Shapes {
    placed: [Placed; 2],
    pipelines: [[wgpu::RenderPipeline; 2]; Kind::COUNT],
    storage: [Option<wgpu::BindGroupLayout>; Kind::COUNT],
    groups: [Option<wgpu::BindGroup>; Kind::COUNT],
    instances: [Grown; Kind::COUNT],
    points: Grown,
    strokes: Grown,
    curves: Grown,
    bands: Grown,
    /// How many bytes of curves and of bands the device already holds.
    sent: [usize; 2],
}

impl Shapes {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let placing = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence.placing"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let placed = Look::ALL.map(|_| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadence.placing"),
                size: size_of::<Placing>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadence.placing"),
                layout: &placing,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            Placed {
                buffer,
                group,
                held: None,
            }
        });
        let storage = Kind::ALL.map(|kind| {
            let spec = kind.spec();
            (spec.storage > 0).then(|| {
                let entries: Vec<_> = (0..spec.storage)
                    .map(|binding| wgpu::BindGroupLayoutEntry {
                        binding,
                        visibility: spec.storage_stages,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    })
                    .collect();
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(spec.label),
                    entries: &entries,
                })
            })
        });
        let pipelines =
            Kind::ALL.map(|kind| pipelines(device, kind, &placing, storage[kind.index()].as_ref()));
        let mut shapes = Self {
            placed,
            pipelines,
            storage,
            groups: Kind::ALL.map(|_| None),
            instances: Kind::ALL
                .map(|kind| Grown::new(device, kind.spec().label, wgpu::BufferUsages::VERTEX)),
            points: Grown::new(device, "cadence.points", wgpu::BufferUsages::STORAGE),
            strokes: Grown::new(device, "cadence.strokes", wgpu::BufferUsages::STORAGE),
            curves: Grown::new(device, "cadence.curves", wgpu::BufferUsages::STORAGE),
            bands: Grown::new(device, "cadence.bands", wgpu::BufferUsages::STORAGE),
            sent: [0; 2],
        };
        shapes.bind(device, Kind::Stroke);
        shapes.bind(device, Kind::Glyph);
        shapes
    }

    /// Sets where a look's target lies, telling the device only when it changed.
    pub(crate) fn place(&mut self, queue: &wgpu::Queue, look: Look, placing: Placing) {
        let placed = &mut self.placed[look.index()];
        if placed.held != Some(placing) {
            queue.write_buffer(&placed.buffer, 0, bytemuck::bytes_of(&placing));
            placed.held = Some(placing);
        }
    }

    /// Hands the device a frame's instances and points, and the outlines it has not
    /// yet been given.
    pub(crate) fn send(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: &Plan,
        outlines: &Outlines,
        cost: &mut Cost,
    ) {
        for kind in Kind::ALL {
            let bytes = plan.instances(kind);
            cost.sent += bytes.len() as u64;
            cost.made += u32::from(self.instances[kind.index()].write(device, queue, bytes));
        }
        let points = plan.points();
        cost.sent += points.len() as u64;
        let points_made = self.points.write(device, queue, points);
        cost.made += u32::from(points_made);
        let strokes = plan.strokes();
        cost.sent += strokes.len() as u64;
        let strokes_made = self.strokes.write(device, queue, strokes);
        cost.made += u32::from(strokes_made);
        if points_made || strokes_made {
            self.bind(device, Kind::Stroke);
        }
        let mut made = false;
        for (at, (buffer, bytes)) in [
            (
                &mut self.curves,
                bytemuck::cast_slice::<_, u8>(outlines.curves()),
            ),
            (
                &mut self.bands,
                bytemuck::cast_slice::<_, u8>(outlines.bands()),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if buffer.fit(device, bytes.len() as u64) {
                made = true;
                cost.made += 1;
                self.sent[at] = 0;
            }
            let fresh = &bytes[self.sent[at]..];
            if !fresh.is_empty() {
                queue.write_buffer(buffer.buffer(), self.sent[at] as u64, fresh);
                cost.sent += fresh.len() as u64;
                cost.outlines += fresh.len() as u64;
                self.sent[at] = bytes.len();
            }
        }
        if made {
            self.bind(device, Kind::Glyph);
        }
    }

    /// Draws batches in order, each under its scissor in a target whose texel spans
    /// `texel` of the frame's pixels, and gives how many draws it took.
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        batches: &[Batch],
        look: Look,
        texel: f32,
        target: Size,
    ) -> u32 {
        pass.set_bind_group(0, &self.placed[look.index()].group, &[]);
        let mut bound = None;
        let mut draws = 0;
        for batch in batches {
            let Some(scissor) = batch.scissor.in_texels(texel, target) else {
                continue;
            };
            let kind = batch.kind.index();
            if bound != Some(batch.kind) {
                pass.set_pipeline(&self.pipelines[kind][look.index()]);
                pass.set_vertex_buffer(0, self.instances[kind].buffer().slice(..));
                if let Some(group) = &self.groups[kind] {
                    pass.set_bind_group(1, group, &[]);
                }
                bound = Some(batch.kind);
            }
            pass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
            pass.draw(0..SHAPE_CORNERS, batch.instances.clone());
            draws += 1;
        }
        draws
    }

    /// Binds what a kind's fragments read, as the buffers now are.
    fn bind(&mut self, device: &wgpu::Device, kind: Kind) {
        let Some(layout) = &self.storage[kind.index()] else {
            return;
        };
        let buffers: &[&Grown] = match kind {
            Kind::Quad => &[],
            Kind::Stroke => &[&self.points, &self.strokes],
            Kind::Glyph => &[&self.curves, &self.bands],
        };
        let entries: Vec<_> = (0..)
            .zip(buffers)
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding,
                resource: buffer.buffer().as_entire_binding(),
            })
            .collect();
        self.groups[kind.index()] = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(kind.spec().label),
            layout,
            entries: &entries,
        }));
    }
}

/// A kind's pipeline for each look.
fn pipelines(
    device: &wgpu::Device,
    kind: Kind,
    placing: &wgpu::BindGroupLayout,
    storage: Option<&wgpu::BindGroupLayout>,
) -> [wgpu::RenderPipeline; 2] {
    let spec = kind.spec();
    let mut figures = Vec::with_capacity(spec.figures.len() + 1);
    figures.push(("SHAPE_CORNERS", Figure::Count(SHAPE_CORNERS)));
    figures.extend_from_slice(spec.figures);
    let module = shader::module(device, spec.label, &figures, &[SHAPE, spec.source]);
    let layouts = [Some(placing), storage];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(spec.label),
        bind_group_layouts: if storage.is_some() {
            &layouts
        } else {
            &layouts[..1]
        },
        immediate_size: 0,
    });
    let buffers = [Some(wgpu::VertexBufferLayout {
        array_stride: spec.stride,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: spec.attributes,
    })];
    Look::ALL.map(|look| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(spec.label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("place"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(look.entry()),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: LIGHT,
                    // Light is premultiplied: a shape adds its own and hides what it
                    // covers of what is beneath.
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    })
}
