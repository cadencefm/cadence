//! A window's surface: configured for the device when it is needed, and acquired a
//! frame at a time.

use crate::gpu::Gpu;
use crate::{Fault, Size, Unavailable};
use std::sync::Arc;

/// The formats a frame is written to a surface in, best first: bytes a screen reads
/// as sRGB. The output pass encodes them itself, so a format that would encode them
/// again is written through a view without the encoding.
const WRITTEN: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Bgra8Unorm,
    wgpu::TextureFormat::Rgba8Unorm,
];
/// How many frames the surface holds between drawing one and showing it: one drawn
/// while the one before is shown.
const FRAMES_IN_FLIGHT: u32 = 2;
/// How many times a frame is asked of the surface: once, and once more after an
/// outdated surface is configured again or a lost one made again.
const TRIES: usize = 2;

/// A frame of the surface to draw into.
pub(crate) struct Acquired {
    pub(crate) texture: wgpu::SurfaceTexture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) size: Size,
}

pub(crate) struct Window {
    source: Arc<dyn wgpu::DisplayAndWindowHandle>,
    surface: wgpu::Surface<'static>,
    size: Size,
    /// The format a frame is written to the surface in, while its configuration
    /// holds.
    configured: Option<wgpu::TextureFormat>,
}

impl Window {
    /// A window's surface, made on an instance.
    pub(crate) fn new(
        instance: &wgpu::Instance,
        source: Arc<dyn wgpu::DisplayAndWindowHandle>,
        size: Size,
    ) -> Result<Self, Unavailable> {
        let surface = instance
            .create_surface(Arc::clone(&source))
            .map_err(|why| Unavailable::NoSurface(why.to_string()))?;
        Ok(Self {
            source,
            surface,
            size,
            configured: None,
        })
    }

    pub(crate) fn surface(&self) -> &wgpu::Surface<'static> {
        &self.surface
    }

    /// Takes the window's new size, configuring for it when the next frame is drawn.
    pub(crate) fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.configured = None;
        }
    }

    /// Forgets the configuration, as a device that is opened anew needs.
    pub(crate) fn forget(&mut self) {
        self.configured = None;
    }

    /// Configures the surface for the device at the window's size, and gives the
    /// format a frame is written in.
    fn configure(&mut self, gpu: &Gpu) -> Result<wgpu::TextureFormat, Fault> {
        let largest = gpu.largest();
        if self.size.width > largest || self.size.height > largest {
            return Err(Fault::TooLarge(self.size));
        }
        let capabilities = self.surface.get_capabilities(gpu.adapter());
        let formats = &capabilities.formats;
        let plain = formats
            .iter()
            .copied()
            .find(|format| WRITTEN.contains(format));
        let encoding = || {
            formats
                .iter()
                .copied()
                .find(|format| WRITTEN.contains(&format.remove_srgb_suffix()))
        };
        let configured = plain
            .or_else(encoding)
            .ok_or(Fault::Unavailable(Unavailable::NoFormat))?;
        let written = configured.remove_srgb_suffix();
        let alpha_mode = if capabilities
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::Opaque)
        {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            wgpu::CompositeAlphaMode::Auto
        };
        self.surface.configure(
            gpu.device(),
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: configured,
                color_space: wgpu::SurfaceColorSpace::Auto,
                width: self.size.width,
                height: self.size.height,
                // Shown at the display's refresh, the one mode every surface has.
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: FRAMES_IN_FLIGHT,
                alpha_mode,
                view_formats: if written == configured {
                    Vec::new()
                } else {
                    vec![written]
                },
            },
        );
        self.configured = Some(written);
        Ok(written)
    }

    /// The next frame of the surface, configuring it first where it must be, or
    /// nothing where there is no frame to draw now: the window has no area, is
    /// hidden, or gave none in time.
    pub(crate) fn acquire(&mut self, gpu: &Gpu) -> Result<Option<Acquired>, Fault> {
        if self.size.width == 0 || self.size.height == 0 {
            return Ok(None);
        }
        for _ in 0..TRIES {
            let written = match self.configured {
                Some(written) => written,
                None => self.configure(gpu)?,
            };
            let (texture, stale) = match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(texture) => (texture, false),
                wgpu::CurrentSurfaceTexture::Suboptimal(texture) => (texture, true),
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    return Ok(None)
                }
                wgpu::CurrentSurfaceTexture::Outdated => {
                    self.configured = None;
                    continue;
                }
                wgpu::CurrentSurfaceTexture::Lost => {
                    self.surface = gpu
                        .instance()
                        .create_surface(Arc::clone(&self.source))
                        .map_err(|why| {
                            Fault::Unavailable(Unavailable::NoSurface(why.to_string()))
                        })?;
                    self.configured = None;
                    continue;
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    return Err(Fault::Refused("the surface refused to give a frame".into()))
                }
            };
            let view = texture.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(written),
                ..Default::default()
            });
            if stale {
                // Configured again for the next frame, once this one is shown.
                self.configured = None;
            }
            let size = Size {
                width: texture.texture.width(),
                height: texture.texture.height(),
            };
            return Ok(Some(Acquired {
                texture,
                view,
                format: written,
                size,
            }));
        }
        Ok(None)
    }
}
