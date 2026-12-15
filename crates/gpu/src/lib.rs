//! A display list put on a surface or into an image.
//!
//! The only crate that needs a graphics device. It is handed a display list and
//! nothing else, so it cannot ask what any shape means.

use cadence_scene::{DisplayList, Image};

/// A graphics device and what it draws to: a window's surface, or nothing but images.
pub struct Renderer {}

impl Renderer {
    /// Draws a display list to the surface, where there is one.
    pub fn present(&mut self, display: &DisplayList) {
        let _ = display;
        todo!("the renderer: quads, curves, text and bloom on a surface")
    }

    /// Draws a display list into an image.
    pub fn capture(&mut self, display: &DisplayList) -> Image {
        let _ = display;
        todo!("the renderer drawing off screen")
    }
}
