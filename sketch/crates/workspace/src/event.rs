//! Everything that can happen to the editor, as it enters the chain of
//! responders. Events are made at the edge: by a window, a controller, a
//! control client, or a key that turned out to be bound to a command. A
//! responder that accepts one acts on the session directly; nothing is sent
//! back up.

use cadence_playback::MidiEvent;
use cadence_session::song::document::Change;
use cadence_view::hit::HitMap;
use cadence_view::input::{KeyPress, PointerEvent};

use crate::command::Command;

#[derive(Clone, Copy)]
pub enum Event<'a> {
    Key(&'a KeyPress),
    /// A pointer event and the hit map of the frame it was made against.
    Pointer(&'a PointerEvent, &'a HitMap),
    Midi(&'a MidiEvent),
    /// From a key binding, the palette, a radial, a MIDI binding or a client.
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
