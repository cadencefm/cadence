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

/// How far something moves, in points: to the right and down are positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub x: f32,
    pub y: f32,
}

/// A wheel turned, or two fingers moved together, over a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub at: Point,
    /// How far what is under the pointer is asked to move. A wheel's notch is as far
    /// as the system says a line is; the system has already turned it the way the user
    /// set scrolling to go.
    pub by: Offset,
    pub modifiers: Modifiers,
}

/// Two fingers spread or closed over a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    pub at: Point,
    /// What is under the fingers is asked to grow by this ratio: above 1 as they
    /// spread, below 1 as they close.
    pub by: f32,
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
