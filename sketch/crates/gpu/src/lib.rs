//! A display list put on a surface or into an image. The only crate that
//! needs a graphics device.

use cadence_scene::DisplayList;

pub struct Renderer;
pub struct Image;

impl Renderer {
    pub fn present(&mut self, _display: &DisplayList) {}
    pub fn capture(&mut self, _display: &DisplayList) -> Image {
        Image
    }
}
