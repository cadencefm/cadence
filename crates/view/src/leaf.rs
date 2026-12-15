//! What each kind of leaf shows, by meaning: never a length or a colour.

use crate::layout::{Align, TextSize};
use cadence_model::address::Address;

/// What a text is set in: a role the theme gives a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Primary,
    Secondary,
    Muted,
}

/// One line of text and how it is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub text: String,
    pub size: TextSize,
    pub ink: Ink,
    /// Set in the bold face.
    pub strong: bool,
    /// Where the line lies across its room.
    pub align: Align,
}

impl Label {
    /// Body text in the primary ink, from the start of its room.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            size: TextSize::Body,
            ink: Ink::Primary,
            strong: false,
            align: Align::Start,
        }
    }

    pub fn size(mut self, size: TextSize) -> Self {
        self.size = size;
        self
    }

    pub fn ink(mut self, ink: Ink) -> Self {
        self.ink = ink;
        self
    }

    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
}

/// What a control shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlView {
    pub address: Address,
    /// Where it stands, from nothing to one along its dial.
    pub normalized: f32,
    /// A hand is on it.
    pub held: bool,
}

/// A level, from nothing to one along the meter's scale. Past one is over the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    pub level: f32,
}
