//! One frame, described by meaning and arrangement.

use crate::layout::Node;
use cadence_id::ItemId;
use cadence_model::address::Address;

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
    pub overlays: Vec<Node>,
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

/// What a control shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlView {
    pub address: Address,
    /// Where it stands, from nothing to one along its dial.
    pub normalized: f32,
    /// A hand is on it.
    pub held: bool,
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

/// What the layout found room for, reported back so that paging and scrolling match
/// what is on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    pub score_rows: u16,
    pub mixer_strips: u16,
}
