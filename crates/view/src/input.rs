//! Input as it arrives from a window, a control client or a test.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub command: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Press,
    Move,
    Release,
    /// The gesture ended without the user finishing it.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub phase: Phase,
    pub at: Point,
    pub modifiers: Modifiers,
}

pub const ENTER: char = '\n';
pub const ESCAPE: char = '\u{1b}';

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyPress {
    pub key: char,
    pub modifiers: Modifiers,
    /// Sent by the system while the key is held.
    pub repeat: bool,
}
