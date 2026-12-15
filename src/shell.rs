//! The window and the graphics device: the only part of the program that is absent
//! from a build without `gui`.

use crate::driver::{Control, Draw, Editor};
use cadence_gpu::{Fault, Renderer};
use cadence_scene::{DisplayList, Image};
use cadence_workspace::status::Unpainted;

/// A renderer outside a window draws only into images when asked; a window's renderer
/// draws through its own screen, which knows when the window can be seen.
impl Draw for Renderer {
    fn showing(&self) -> bool {
        false
    }

    fn present(&mut self, display: &DisplayList) -> Result<(), Unpainted> {
        Renderer::present(self, display).map_err(unpainted)
    }

    fn capture(&mut self, display: &DisplayList) -> Result<Image, Unpainted> {
        Renderer::capture(self, display).map_err(unpainted)
    }
}

/// A renderer's fault as the fact the driver passes on. What the device said of it
/// goes to standard error, which is as far as its words travel.
fn unpainted(fault: Fault) -> Unpainted {
    eprintln!("cadence: {fault}");
    match fault {
        Fault::Unavailable(_) => Unpainted::Unavailable,
        Fault::OutOfMemory => Unpainted::OutOfMemory,
        Fault::Refused(_) => Unpainted::Refused,
        Fault::Timeout => Unpainted::TimedOut,
        Fault::TooLarge(_) => Unpainted::TooLarge,
    }
}

/// Opens the desktop's window on an editor and takes the driver's turns from the
/// window's own loop, on the thread the desktop gives windows, until the editor is
/// quit.
pub fn run(editor: &mut Editor, control: Option<&mut dyn Control>) {
    let _ = (editor, control);
    todo!("the desktop window: its keys, pointer, scroll, pinch, resize and close as window events, a turn each time it wakes")
}
