//! One frame, described by meaning and arrangement.

use crate::layout::{Node, ScrollKey};
use cadence_id::ItemId;

/// Tells one tile of the workspace from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileId(u32);

impl TileId {
    pub const fn new(number: u32) -> Self {
        Self(number)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

pub struct Frame {
    pub appearance: Appearance,
    pub chrome: Chrome,
    /// The tiles, split as the workspace has them.
    pub root: Node,
    /// Open overlays, outermost first.
    pub overlays: Vec<Overlay>,
    pub focused: TileId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    /// How large everything is drawn, 1 being the size it was designed at.
    pub ui_scale: f32,
    pub light: bool,
}

/// What surrounds the tiles.
pub struct Chrome {
    pub playing: bool,
    /// The one line of feedback.
    pub status: Option<String>,
}

/// Something shown over the tiles, on the screen's top layer.
pub struct Overlay {
    /// Whether everything beneath is dimmed, and cannot be pointed at, while it is
    /// open.
    pub dims: bool,
    /// Laid out in the whole screen.
    pub root: Node,
}

/// What the score's timeline shows.
pub struct ScoreCanvas {
    pub items: Vec<ItemView>,
    pub steps_per_screen: f32,
}

pub struct ItemView {
    pub item: ItemId,
    pub start_step: u32,
    pub selected: bool,
}

/// What a scroll found room for, reported back so that paging and scrolling match
/// what is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scrolled {
    /// The tile it was laid out in, where it was laid out in one.
    pub tile: Option<TileId>,
    pub key: ScrollKey,
    /// The child shown first: the one asked for, or an earlier one where the children
    /// from there on do not fill the room.
    pub first: u32,
    /// How many children from the first were shown whole.
    pub whole: u32,
    /// How many children there are.
    pub total: u32,
}
