//! Everything that can happen to the editor, as it enters the chain of responders.
//!
//! Events are made at the edge: by a window, a controller, a control client, or a key
//! that turned out to be bound to a command.

use crate::command::Command;
use cadence_playback::link::ControllerEvent;
use cadence_session::song::document::Change;
use cadence_view::hit::HitMap;
use cadence_view::input::{KeyPress, Pinch, PointerEvent, Scroll};

#[derive(Clone, Copy)]
pub enum Event<'a> {
    Key(&'a KeyPress),
    /// A pointer event and the hit map of the frame it was made against.
    Pointer(&'a PointerEvent, &'a HitMap),
    /// A scroll and the hit map of the frame it was made against.
    Scroll(&'a Scroll, &'a HitMap),
    /// A pinch and the hit map of the frame it was made against.
    Pinch(&'a Pinch, &'a HitMap),
    Controller(&'a ControllerEvent),
    /// From a key binding, the palette, a radial, a controller binding or a client.
    Command(Command),
    /// A client asks to change the song directly.
    Change(&'a Change),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    /// The event stops here.
    Consumed,
    /// Not mine: offer it to the next responder.
    Pass,
}
