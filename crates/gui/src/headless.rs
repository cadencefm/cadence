//! Offscreen `wgpu` GPU rendering harness for automated verification across every deck.
//!
//! Renders real `FrameView` scenes through the exact same `sdf_quad.wgsl`, `scope.wgsl`,
//! `slug.wgsl`, and `bloom.wgsl` pipelines used by the live window, reading back RGBA8 pixels
//! to assert zero WGSL/validation errors and non-empty rasterized output.
use crate::decks::populate_display_list;
use crate::display::DisplayList;
use crate::gpu::GpuRenderer;
use crate::theme::{Color, Theme};
use anyhow::{Context, Result};
use cadence_app::view::FrameView;
use std::sync::{Arc, Mutex};

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const MIN_GPU_TARGET_DIM_PX: u32 = 64;
const DISTINCT_PIXEL_DELTA_THRESHOLD: i16 = 4;

/// Fraction of RGBA8 pixels whose RGB differs from `canvas` by more than 4/255.
pub fn distinct_pixel_ratio(rgba: &[u8], canvas: Color) -> f32 {
    let total = rgba.len() / 4;
    if total == 0 {
        return 0.0;
    }
    let non_bg = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| {
            (i16::from(px[0]) - i16::from(canvas.r)).abs() > DISTINCT_PIXEL_DELTA_THRESHOLD
                || (i16::from(px[1]) - i16::from(canvas.g)).abs() > DISTINCT_PIXEL_DELTA_THRESHOLD
                || (i16::from(px[2]) - i16::from(canvas.b)).abs() > DISTINCT_PIXEL_DELTA_THRESHOLD
        })
        .count();
    non_bg as f32 / total as f32
}

/// Save an RGBA8 framebuffer `(width * height * 4)` to a PNG file atomically, creating parent directories.
pub fn save_rgba8_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating PNG directory {}", parent.display()))?;
    }
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .with_context(|| format!("RGBA8 buffer size mismatch for {width}x{height}"))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("screenshot.png");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}", std::process::id()));
    img.save_with_format(&tmp_path, image::ImageFormat::Png)
        .with_context(|| format!("saving temporary PNG {}", tmp_path.display()))?;
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err).with_context(|| format!("renaming PNG into {}", path.display()));
    }
    Ok(())
}

/// An open device with the queue that feeds it.
struct HeadlessDevice {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

/// The device that every headless renderer in this process draws with.
///
/// Vulkan lets threads open and close devices at the same time, but loader 1.4.341 frees its
/// driver and device records while calls on other threads still read them. Opening one device and
/// keeping it means nothing is freed while a renderer is working. If the system takes the device
/// away, headless rendering fails until the process restarts.
fn shared_device() -> Result<Arc<HeadlessDevice>> {
    static OPEN: Mutex<Option<Arc<HeadlessDevice>>> = Mutex::new(None);
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(shared) = open.as_ref() {
        return Ok(Arc::clone(shared));
    }
    let shared = Arc::new(pollster::block_on(open_device())?);
    Ok(Arc::clone(open.insert(shared)))
}

async fn open_device() -> Result<HeadlessDevice> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await
        .context("No GPU adapter available for headless wgpu rendering")?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .context("Failed to request wgpu device")?;
    Ok(HeadlessDevice { device, queue })
}

/// An offscreen renderer with its own target and buffers, drawing with the process's one device.
pub struct HeadlessGpu {
    shared: Arc<HeadlessDevice>,
    renderer: GpuRenderer,
    display_list: DisplayList,
    width: u32,
    height: u32,
    target_tex: wgpu::Texture,
    target_view: wgpu::TextureView,
}

impl HeadlessGpu {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let width = width.max(MIN_GPU_TARGET_DIM_PX);
        let height = height.max(MIN_GPU_TARGET_DIM_PX);
        let shared = shared_device()?;
        let HeadlessDevice { device, queue } = &*shared;

        let (target_tex, target_view) = create_offscreen_target(device, width, height);
        let renderer = GpuRenderer::new(device, queue, OFFSCREEN_FORMAT, width, height);
        let display_list = DisplayList::new(width as f32, height as f32, 1.0);

        Ok(Self {
            shared,
            renderer,
            display_list,
            width,
            height,
            target_tex,
            target_view,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// True when half-resolution bloom ping-pong targets are currently allocated on the GPU.
    pub fn bloom_targets_allocated(&self) -> bool {
        self.renderer.bloom_targets_allocated()
    }

    /// Cumulative count of dynamic GPU buffer/target reallocations performed by the renderer.
    pub fn gpu_alloc_count(&self) -> u64 {
        self.renderer.gpu_alloc_count()
    }

    /// Resize the offscreen render target and renderer bloom textures in place (no-op if unchanged).
    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(MIN_GPU_TARGET_DIM_PX);
        let height = height.max(MIN_GPU_TARGET_DIM_PX);
        if self.width == width && self.height == height {
            return;
        }
        let (target_tex, target_view) = create_offscreen_target(&self.shared.device, width, height);
        self.renderer.resize(&self.shared.device, width, height);
        self.target_tex = target_tex;
        self.target_view = target_view;
        self.width = width;
        self.height = height;
    }

    /// Render `frame` into RGBA8 `(width * height * 4)` without test-only glyph assertions.
    pub fn render_frame_rgba8(&mut self, frame: &FrameView, theme: &Theme) -> Result<Vec<u8>> {
        let scaled_theme = populate_display_list(
            &mut self.display_list,
            frame,
            self.width as f32,
            self.height as f32,
            1.0,
            theme,
        );
        self.renderer.render(
            &self.shared.device,
            &self.shared.queue,
            &self.target_view,
            &self.display_list,
            &scaled_theme,
        )?;
        self.readback_rgba8()
    }

    /// Populate the reusable `DisplayList`, verify balanced `push_clip`/`pop_clip` (`clip_depth() == 1`),
    /// non-empty base layer, and zero missing embedded-font glyphs, then render into RGBA8 `(width * height * 4)`.
    pub fn render_rgba8(&mut self, frame: &FrameView, theme: &Theme) -> Result<Vec<u8>> {
        let scaled_theme = populate_display_list(
            &mut self.display_list,
            frame,
            self.width as f32,
            self.height as f32,
            1.0,
            theme,
        );
        assert_eq!(
            self.display_list.clip_depth(),
            1,
            "unbalanced DisplayList push_clip/pop_clip stack"
        );
        anyhow::ensure!(
            self.display_list.current_clip() == self.display_list.viewport,
            "unbalanced DisplayList push_clip/pop_clip viewport"
        );
        anyhow::ensure!(
            !self.display_list.base.quads.is_empty()
                && !self.display_list.base.glyphs.is_empty()
                && !self.display_list.base.commands.is_empty(),
            "DisplayList base layer must contain quads, Slug glyphs, and draw commands"
        );
        if let Some((ch, run)) = self.display_list.first_missing_glyph() {
            anyhow::bail!(
                "emitted missing glyph '{ch}' (U+{:04X}) in {run:?}",
                ch as u32
            );
        }
        self.renderer.render(
            &self.shared.device,
            &self.shared.queue,
            &self.target_view,
            &self.display_list,
            &scaled_theme,
        )?;
        self.readback_rgba8()
    }

    /// Render an arbitrary `DisplayList` directly into RGBA8 pixels `(width * height * 4)`.
    pub fn render_display_list_rgba8(
        &mut self,
        dl: &DisplayList,
        theme: &Theme,
    ) -> Result<Vec<u8>> {
        assert_eq!(
            dl.clip_depth(),
            1,
            "unbalanced DisplayList push_clip/pop_clip stack"
        );
        anyhow::ensure!(
            dl.current_clip() == dl.viewport,
            "unbalanced DisplayList push_clip/pop_clip viewport"
        );
        self.renderer.render(
            &self.shared.device,
            &self.shared.queue,
            &self.target_view,
            dl,
            theme,
        )?;
        self.readback_rgba8()
    }

    /// Return the first `(char, text)` in `dl` that mapped to a missing `.notdef` glyph
    /// in the embedded font, or `None` when every emitted glyph is natively covered.
    pub fn first_missing_glyph(
        &mut self,
        dl: &DisplayList,
        _theme: &Theme,
    ) -> Option<(char, String)> {
        dl.first_missing_glyph().map(|(ch, s)| (ch, s.to_owned()))
    }

    fn readback_rgba8(&self) -> Result<Vec<u8>> {
        readback_texture_rgba8(
            &self.shared.device,
            &self.shared.queue,
            &self.target_tex,
            self.width,
            self.height,
            OFFSCREEN_FORMAT,
        )
    }
}

pub(crate) fn readback_texture_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> Result<Vec<u8>> {
    let bytes_per_row = align_up(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cadence.offscreen_readback"),
        size: u64::from(bytes_per_row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cadence.offscreen_copy"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().context("Waiting for GPU readback")??;

    let data = slice
        .get_mapped_range()
        .context("Mapping GPU readback range")?;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height as usize {
        let start = row * bytes_per_row as usize;
        let end = start + (width * 4) as usize;
        pixels.extend_from_slice(&data[start..end]);
    }
    drop(data);
    readback.unmap();

    if matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    ) {
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    Ok(pixels)
}

fn create_offscreen_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    create_offscreen_target_with_format(device, width, height, OFFSCREEN_FORMAT)
}

pub(crate) fn create_offscreen_target_with_format(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let target_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadence.offscreen_target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());
    (target_tex, target_view)
}

fn align_up(value: u32, align: u32) -> u32 {
    value.div_ceil(align) * align
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderers_opened_on_different_threads_draw_with_one_device() {
        let opened: Result<Vec<_>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| HeadlessGpu::new(MIN_GPU_TARGET_DIM_PX, 96)))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let renderers = match opened {
            Ok(renderers) => renderers,
            Err(error) => {
                eprintln!("Skipping GPU render. {error:#}");
                return;
            }
        };
        for renderer in &renderers[1..] {
            assert!(Arc::ptr_eq(&renderer.shared, &renderers[0].shared));
        }
    }
}
