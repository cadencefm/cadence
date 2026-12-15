//! Everything a frame is drawn with, made on one device, and the drawing of a frame.

use crate::bloom::Bloom;
use crate::gpu::Gpu;
use crate::outline::Outlines;
use crate::output::Output;
use crate::plan::{Plan, LAYERS};
use crate::shapes::{Look, Placing, Shapes};
use crate::{Cost, Fault, Size, Unavailable};
use cadence_scene::Image;
use std::time::Duration;

/// The format an image is captured in: its bytes are the image's.
const CAPTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// What lies beneath every layer: no light, hiding everything.
const CANVAS: wgpu::Color = wgpu::Color::BLACK;
/// How long a capture waits for the device to finish drawing it.
const PATIENCE: Duration = Duration::from_secs(10);
/// Bytes to a pixel of a captured image.
const PIXEL_BYTES: u32 = 4;

/// A frame to draw: its plan, the outlines its text reads, its size in pixels and
/// how many of them a point spans.
#[derive(Clone, Copy)]
pub(crate) struct Drawing<'frame> {
    pub(crate) plan: &'frame Plan,
    pub(crate) outlines: &'frame Outlines,
    pub(crate) size: Size,
    pub(crate) pixels_per_point: f32,
}

pub(crate) struct Kit {
    shapes: Shapes,
    bloom: Bloom,
    output: Output,
    readback: Option<Readback>,
}

impl Kit {
    pub(crate) fn new(gpu: &Gpu) -> Result<Self, Unavailable> {
        let watch = gpu.watch();
        let device = gpu.device();
        let mut output = Output::new(device);
        output.prepare(device, CAPTURE);
        let kit = Self {
            shapes: Shapes::new(device),
            bloom: Bloom::new(device),
            output,
            readback: None,
        };
        watch
            .verdict()
            .map_err(|fault| Unavailable::Refused(fault.to_string()))?;
        Ok(kit)
    }

    /// Readies a pipeline writing frames to a surface in `format`.
    pub(crate) fn prepare(&mut self, gpu: &Gpu, format: wgpu::TextureFormat) {
        self.output.prepare(gpu.device(), format);
    }

    /// Records a frame into `target`, written in `format`.
    pub(crate) fn record(
        &mut self,
        gpu: &Gpu,
        drawing: Drawing<'_>,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        cost: &mut Cost,
    ) -> wgpu::CommandEncoder {
        let Drawing {
            plan,
            outlines,
            size: frame,
            pixels_per_point,
        } = drawing;
        let (device, queue) = (gpu.device(), gpu.queue());
        self.shapes.send(device, queue, plan, outlines, cost);
        self.output.fit(device, frame, cost);
        self.shapes.place(
            queue,
            Look::Paint,
            Placing {
                extent: [frame.width as f32, frame.height as f32],
                texel: 1.0,
                point: pixels_per_point,
            },
        );
        let texel = Bloom::texel(pixels_per_point);
        let mut bloom = Size::default();
        if (0..LAYERS).any(|at| plan.glows(at)) {
            bloom = self.bloom.fit(device, queue, frame, pixels_per_point, cost);
            self.shapes.place(
                queue,
                Look::Glow,
                Placing {
                    extent: [bloom.width as f32 * texel, bloom.height as f32 * texel],
                    texel,
                    point: pixels_per_point,
                },
            );
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cadence.frame"),
        });
        let Some(light) = self.output.light() else {
            return encoder;
        };
        for at in 0..LAYERS {
            let batches = plan.layer(at);
            // The base is painted whatever it holds, for it lays the canvas down.
            if at > 0 && batches.is_empty() {
                continue;
            }
            let glows = plan.glows(at);
            if let (true, Some(bloom_light)) = (glows, self.bloom.light()) {
                let mut pass = begin(
                    &mut encoder,
                    bloom_light,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
                cost.draws += self
                    .shapes
                    .draw(&mut pass, batches, Look::Glow, texel, bloom);
                drop(pass);
                // Each pass the light is spread in is one draw over the whole target.
                let spread = self.bloom.spread(&mut encoder);
                cost.passes += 1 + spread;
                cost.draws += spread;
            }
            let load = if at == 0 {
                wgpu::LoadOp::Clear(CANVAS)
            } else {
                wgpu::LoadOp::Load
            };
            let mut pass = begin(&mut encoder, light, load);
            cost.draws += self
                .shapes
                .draw(&mut pass, batches, Look::Paint, 1.0, frame);
            if glows {
                self.bloom.add(&mut pass, frame);
                cost.draws += 1;
            }
            cost.passes += 1;
        }
        if self.output.write(&mut encoder, target, format) {
            cost.passes += 1;
            cost.draws += 1;
        }
        encoder
    }

    /// Draws a frame into an image.
    pub(crate) fn capture(
        &mut self,
        gpu: &Gpu,
        drawing: Drawing<'_>,
        cost: &mut Cost,
    ) -> Result<Image, Fault> {
        let frame = drawing.size;
        // Taken while it is used and put back once read, so a capture that fails
        // leaves none behind that might be mapped still.
        let readback = match self.readback.take() {
            Some(readback) if readback.size == frame => readback,
            _ => {
                cost.made += 2;
                Readback::new(gpu.device(), frame)
            }
        };
        let mut encoder = self.record(gpu, drawing, &readback.view, CAPTURE, cost);
        readback.copy(&mut encoder);
        let index = gpu.queue().submit([encoder.finish()]);
        let image = readback.read(gpu, index)?;
        self.readback = Some(readback);
        Ok(image)
    }
}

fn begin<'encoder>(
    encoder: &'encoder mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'encoder> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("cadence.layer"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// An image drawn on the device and the buffer it is read back through.
struct Readback {
    size: Size,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    buffer: wgpu::Buffer,
    /// Bytes to a row in the buffer, as the device lays rows out.
    row: u32,
}

impl Readback {
    fn new(device: &wgpu::Device, size: Size) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadence.capture"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CAPTURE,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let row = (size.width * PIXEL_BYTES).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence.capture"),
            size: u64::from(row) * u64::from(size.height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            size,
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            buffer,
            row,
        }
    }

    fn copy(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.row),
                    rows_per_image: None,
                },
            },
            extent(self.size),
        );
    }

    /// Waits for the submission that drew the image, and reads it.
    fn read(&self, gpu: &Gpu, index: wgpu::SubmissionIndex) -> Result<Image, Fault> {
        let slice = self.buffer.slice(..);
        let (send, receive) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |mapped| {
            // The receiver waits below; were it gone, there would be no one to tell.
            let _ = send.send(mapped);
        });
        gpu.device()
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: Some(PATIENCE),
            })
            .map_err(|why| match why {
                wgpu::PollError::Timeout => Fault::Timeout,
                other => Fault::Refused(other.to_string()),
            })?;
        match receive.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(Fault::Refused(why.to_string())),
            Err(_) => return Err(Fault::Timeout),
        }
        let width = (self.size.width * PIXEL_BYTES) as usize;
        let mut rgba = Vec::with_capacity(width * self.size.height as usize);
        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|why| Fault::Refused(why.to_string()))?;
            for row in mapped.chunks(self.row as usize) {
                rgba.extend_from_slice(&row[..width]);
            }
        }
        self.buffer.unmap();
        Ok(Image {
            width: self.size.width,
            height: self.size.height,
            rgba,
        })
    }
}

fn extent(size: Size) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
    }
}
