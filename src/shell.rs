//! The window and the graphics device: the only part of the program that is absent
//! from a build without `gui`.

use crate::driver::{Control, Draw, Editor, Failure};
use cadence_gpu::Renderer;
use cadence_scene::{DisplayList, Image};

impl Draw for Renderer {
    fn present(&mut self, display: &DisplayList) -> Result<(), Failure> {
        Ok(Renderer::present(self, display)?)
    }

    fn capture(&mut self, display: &DisplayList) -> Result<Image, Failure> {
        Ok(Renderer::capture(self, display)?)
    }
}

/// Opens the desktop's window on an editor and takes the driver's turns from the
/// window's own loop, on the thread the desktop gives windows, until the editor is
/// quit.
pub fn run(editor: &mut Editor, control: Option<&mut dyn Control>) {
    let _ = (editor, control);
    todo!("the desktop window: its keys, pointer, scroll, pinch, resize and close as window events, a turn each time it wakes")
}
