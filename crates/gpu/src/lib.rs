//! A display list put on a surface or into an image.
//!
//! The only crate that needs a graphics device. It is handed a display list and
//! nothing else, so it cannot ask what any shape means.
//!
//! # How a frame is drawn
//!
//! Each kind of shape is drawn directly from its geometry at whatever scale: a quad
//! by its signed distance with exact box-filtered straight edges; a stroke by each
//! texel's distance from the nearest segment in its processor-computed neighbour
//! window (wrapping around closed seams, while a translucent stroke crossing itself
//! further along its length than its window can still overlap at the crossing); and
//! a glyph by the Slug method from the quadratic curves of its outline, with four
//! midpoint rays per axis below 50 texels per em and one above, adjusted for
//! perceived weight by the text's luminance, with no rasterised glyph image kept.
//! Shapes are painted in light, linear and premultiplied, into a frame of half
//! floats; a colour becomes light in one place and light becomes sRGB bytes in one
//! other, so a flat colour comes out as the bytes it was written with.
//!
//! Each layer is one pass, painted over the one before, its shapes in their order
//! and batched where neighbours are of one kind under one clip. Where something on
//! the base or the float glows, that layer is drawn once more as the light its
//! shapes give, each glowing shape giving its colour times its glow and every shape
//! hiding what it covers; the light is spread by a Gaussian as far as the list's
//! bloom reaches, across and then down, and added over the layer. A glowing shape's
//! light spreads past its clip. The overlay never blooms. One last pass writes the
//! frame out.
//!
//! # What a frame costs
//!
//! - Passes: one for each layer that holds anything, the base always; three more
//!   for each of the base and the float where something on it glows; one to write
//!   the frame out. A draw for each batch, and one for each pass over the whole
//!   target.
//! - Bytes sent to the device: 104 for each quad, 64 for each glyph, 16 for each
//!   segment of a line or of the room beneath it, 48 for each stroke part, 8 for
//!   each point of a line, and the outlines and bands of glyphs drawn for the first
//!   time. Nothing else is sent once the size and scale hold.
//! - Memory: what the renderer keeps is refilled each frame and grows, doubling,
//!   only when a frame needs more; it is never shrunk. A frame no larger than one
//!   before allocates nothing of the renderer's own, and makes no buffer or texture.
//!   [`Renderer::cost`] says what the last frame took. The graphics library stages
//!   each upload and records each frame's commands in memory of its own.
//! - Pipelines are made when the renderer is, glyph outlines when a glyph is first
//!   drawn, and neither ever again.
//! - Captures alone allocate of the renderer's own: the image they return, and the
//!   means of waiting for it.
//!
//! On an Apple M5 Pro, a frame of 5,000 quads, 20,000 glyphs and 200 strokes of 256
//! points, at 1440 by 900 points and two pixels to the point, with something
//! glowing on the base and the float, takes 5 to 7 ms more to capture than a frame
//! of nothing (6 to 8 ms against about 1 ms, reading the image back included, over
//! runs); planning it takes 0.3 ms of that on the processor, and the lines most of
//! the rest on the device. `cargo run --release -p cadence-gpu --example frame_cost` measures it.
//!
//! # When the device fails
//!
//! Nothing the device or the window can refuse stops the program. A renderer that
//! cannot be made says why as [`Unavailable`]; a frame that cannot be drawn says why
//! as [`Fault`]. Their [`fmt::Display`] wording is for a developer's log, never for
//! the screen. A lost device is opened again, with everything made on it, and the
//! frame drawn on the new one; a surface that is outdated or lost is configured or
//! made again; a window that is hidden or has no area is not drawn to.

mod bloom;
mod buffer;
mod color;
mod gpu;
mod kind;
mod kit;
mod outline;
mod output;
mod plan;
mod shader;
mod shapes;
mod window;

#[cfg(test)]
mod tests;

use cadence_scene::text::{Face, Family};
use cadence_scene::{DisplayList, Image};
use gpu::Gpu;
use kit::{Drawing, Kit};
use outline::Outlines;
use plan::Plan;
use std::fmt;
use std::sync::Arc;
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};
use window::Window;

/// The format a frame's light is painted in: linear, premultiplied half floats.
const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// How many pixels a point spans: more than nothing and a number.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Scale(f32);

impl Scale {
    /// A pixel to the point.
    pub const ONE: Self = Self(1.0);

    /// A scale of `pixels_per_point`, where that is more than nothing and a number.
    pub fn new(pixels_per_point: f32) -> Option<Self> {
        (pixels_per_point.is_finite() && pixels_per_point > 0.0).then_some(Self(pixels_per_point))
    }

    pub fn pixels_per_point(self) -> f32 {
        self.0
    }
}

/// A size in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// What the last frame took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// Render passes recorded.
    pub passes: u32,
    /// Draws recorded.
    pub draws: u32,
    /// Bytes sent to the device.
    pub sent: u64,
    /// Of those, the bytes of glyph outlines and bands drawn for the first time.
    pub outlines: u64,
    /// Buffers and textures made because those kept were too small or of another
    /// size.
    pub made: u32,
}

/// Why a renderer cannot be made, or can no longer draw.
///
/// Its [`fmt::Display`] wording is for a developer's log, never for the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Unavailable {
    /// There is no graphics adapter to draw with.
    NoAdapter(String),
    /// The adapter would not open a device.
    NoDevice(String),
    /// The window gives no surface to draw to.
    NoSurface(String),
    /// The surface takes none of the formats a frame is written in.
    NoFormat,
    /// A face's font could not be read.
    Font(Family, Face),
    /// The device refused to make what a frame is drawn with.
    Refused(String),
}

/// Why a frame was not drawn.
///
/// Its [`fmt::Display`] wording is for a developer's log, never for the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// The device or the surface was lost and none could be had in its place.
    Unavailable(Unavailable),
    /// The device ran out of memory.
    OutOfMemory,
    /// The device refused the frame's work.
    Refused(String),
    /// The device did not finish drawing in time.
    Timeout,
    /// The frame is larger than the device can draw.
    TooLarge(Size),
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(why) => write!(f, "no graphics adapter: {why}"),
            Self::NoDevice(why) => write!(f, "the graphics adapter would not open a device: {why}"),
            Self::NoSurface(why) => write!(f, "the window gives no surface: {why}"),
            Self::NoFormat => {
                f.write_str("the window's surface takes no format a frame is written in")
            }
            Self::Font(family, face) => {
                let family = match family {
                    Family::IntelOne => "Intel One Mono",
                    Family::JetBrains => "JetBrains Mono",
                };
                let face = match face {
                    Face::Regular => "regular",
                    Face::Bold => "bold",
                };
                write!(f, "the {family} {face} font could not be read")
            }
            Self::Refused(why) => {
                write!(f, "the graphics device refused to make the renderer: {why}")
            }
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(why) => write!(f, "{why}"),
            Self::OutOfMemory => f.write_str("the graphics device ran out of memory"),
            Self::Refused(why) => write!(f, "the graphics device refused the frame: {why}"),
            Self::Timeout => f.write_str("the graphics device did not finish the frame in time"),
            Self::TooLarge(size) => write!(
                f,
                "a frame of {} by {} pixels is larger than the graphics device draws",
                size.width, size.height
            ),
        }
    }
}

impl std::error::Error for Unavailable {}
impl std::error::Error for Fault {}

/// A graphics device and what it draws to: a window's surface, or nothing but images.
pub struct Renderer {
    scale: Scale,
    outlines: Outlines,
    plan: Plan,
    gpu: Gpu,
    kit: Kit,
    window: Option<Window>,
    cost: Cost,
}

impl Renderer {
    /// A renderer that draws images alone.
    pub fn offscreen(scale: Scale) -> Result<Self, Unavailable> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let gpu = Gpu::new(instance, None)?;
        Self::made(gpu, None, scale)
    }

    /// A renderer that draws to a window `size` pixels in size, and to images.
    pub fn on_window<W>(window: W, size: Size, scale: Scale) -> Result<Self, Unavailable>
    where
        W: HasWindowHandle + HasDisplayHandle + fmt::Debug + Send + Sync + 'static,
    {
        let window = Arc::new(window);
        let display = Box::new(Arc::clone(&window));
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(display));
        let window = Window::new(&instance, window, size)?;
        let gpu = Gpu::new(instance, Some(window.surface()))?;
        Self::made(gpu, Some(window), scale)
    }

    fn made(gpu: Gpu, window: Option<Window>, scale: Scale) -> Result<Self, Unavailable> {
        Ok(Self {
            scale,
            outlines: Outlines::new()?,
            plan: Plan::default(),
            kit: Kit::new(&gpu)?,
            gpu,
            window,
            cost: Cost::default(),
        })
    }

    pub fn scale(&self) -> Scale {
        self.scale
    }

    /// Draws at another scale from the next frame on.
    pub fn set_scale(&mut self, scale: Scale) {
        self.scale = scale;
    }

    /// Takes the window's new size in pixels, drawing at it from the next frame on.
    pub fn resize(&mut self, size: Size) {
        if let Some(window) = &mut self.window {
            window.resize(size);
        }
    }

    /// What the last frame took.
    pub fn cost(&self) -> Cost {
        self.cost
    }

    /// Draws a display list to the window, where there is one with any area to show
    /// it.
    pub fn present(&mut self, display: &DisplayList) -> Result<(), Fault> {
        self.recovering(|renderer| renderer.present_once(display))
    }

    /// Draws a display list into an image the size of its viewport at the
    /// renderer's scale: the picture a window of that size would show.
    pub fn capture(&mut self, display: &DisplayList) -> Result<Image, Fault> {
        self.cost = Cost::default();
        let viewport = display.viewport();
        let size = Size {
            width: plan::pixels(viewport.width, self.scale.0),
            height: plan::pixels(viewport.height, self.scale.0),
        };
        if size.width == 0 || size.height == 0 {
            return Ok(Image {
                width: size.width,
                height: size.height,
                rgba: Vec::new(),
            });
        }
        self.recovering(|renderer| renderer.capture_once(display, size))
    }

    fn present_once(&mut self, display: &DisplayList) -> Result<(), Fault> {
        self.cost = Cost::default();
        let Some(window) = &mut self.window else {
            return Ok(());
        };
        let watch = self.gpu.watch();
        let acquired = window.acquire(&self.gpu)?;
        let Some(acquired) = acquired else {
            return watch.verdict();
        };
        self.kit.prepare(&self.gpu, acquired.format);
        let pixels_per_point = self.scale.0;
        self.plan
            .make(display, pixels_per_point, acquired.size, &mut self.outlines);
        let drawing = Drawing {
            plan: &self.plan,
            outlines: &self.outlines,
            size: acquired.size,
            pixels_per_point,
        };
        let encoder = self.kit.record(
            &self.gpu,
            drawing,
            &acquired.view,
            acquired.format,
            &mut self.cost,
        );
        self.gpu.queue().submit([encoder.finish()]);
        self.gpu.queue().present(acquired.texture);
        watch.verdict()
    }

    fn capture_once(&mut self, display: &DisplayList, size: Size) -> Result<Image, Fault> {
        self.cost = Cost::default();
        let largest = self.gpu.largest();
        if size.width > largest || size.height > largest {
            return Err(Fault::TooLarge(size));
        }
        let watch = self.gpu.watch();
        let pixels_per_point = self.scale.0;
        self.plan
            .make(display, pixels_per_point, size, &mut self.outlines);
        let drawing = Drawing {
            plan: &self.plan,
            outlines: &self.outlines,
            size,
            pixels_per_point,
        };
        let image = self.kit.capture(&self.gpu, drawing, &mut self.cost);
        watch.verdict()?;
        image
    }

    /// Does a piece of work on the device, opening it again first where it was lost,
    /// and once more where it was lost doing the work.
    fn recovering<T>(
        &mut self,
        mut work: impl FnMut(&mut Self) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        if self.gpu.is_lost() {
            self.reopen()?;
        }
        match work(self) {
            Err(_) if self.gpu.is_lost() => {
                self.reopen()?;
                work(self)
            }
            done => done,
        }
    }

    /// Opens a device in place of a lost one, and makes everything again on it.
    fn reopen(&mut self) -> Result<(), Fault> {
        let surface = self.window.as_ref().map(Window::surface);
        let gpu = Gpu::new(self.gpu.instance().clone(), surface).map_err(Fault::Unavailable)?;
        self.kit = Kit::new(&gpu).map_err(Fault::Unavailable)?;
        self.gpu = gpu;
        if let Some(window) = &mut self.window {
            window.forget();
        }
        Ok(())
    }

    /// Ends the device's life, as a lost device's ends.
    #[cfg(test)]
    fn lose_device(&self) {
        self.gpu.lose();
    }
}
