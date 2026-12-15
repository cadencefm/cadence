//! What each kind of leaf shows, by meaning: never a length or a colour.

use crate::hit::ChromeHit;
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

/// One of the colours lanes are told apart by, counted round as often as it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hue(pub u64);

/// Something pressed to act at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub text: String,
    /// The size its text is set at, in the bold face.
    pub size: TextSize,
    pub press: ChromeHit,
    /// What it does is happening now.
    pub on: bool,
}

/// What a control shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlView {
    pub address: Address,
    /// Where it stands, from nothing to one along its dial.
    pub normalized: f32,
    /// Its value, written as its parameter writes it.
    pub text: String,
    /// Its dial is centred: it reads out from the middle.
    pub bipolar: bool,
    /// A hand is on it.
    pub held: bool,
}

/// A level, from nothing to one along the meter's scale. Past one is over the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    pub level: f32,
}
