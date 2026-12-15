//! The window and the graphics device: the only part of the program that is absent
//! from a build without `gui`.

use crate::driver::{Draw, Window, WindowEvent};
use cadence_gpu::Renderer;
use cadence_scene::{DisplayList, Image};

impl Draw for Renderer {
    fn present(&mut self, display: &DisplayList) {
        Renderer::present(self, display);
    }

    fn capture(&mut self, display: &DisplayList) -> Image {
        Renderer::capture(self, display)
    }
}

/// A window of the desktop.
pub struct Desktop {}

impl Window for Desktop {
    fn events(&mut self) -> Vec<WindowEvent> {
        todo!("the desktop window: keys, pointer, resize and close as window events")
    }
}
