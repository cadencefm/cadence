//! One frame, described by meaning and arrangement. No coordinates and no
//! colours: the scene decides those.

use cadence_model::ParamRef;

use crate::layout::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileId(pub u32);

pub struct Frame {
    pub appearance: Appearance,
    pub chrome: Chrome,
    /// The tiles, split as the workspace has them.
    pub root: Node,
    /// Open overlays, outermost first.
    pub overlays: Vec<Node>,
    pub focused: TileId,
}

#[derive(Clone, Copy)]
pub struct Appearance {
    pub ui_scale: f32,
    pub light: bool,
}

pub struct Chrome {
    pub playing: bool,
    pub status: Option<String>,
}

/// What a control widget shows.
pub struct ControlView {
    pub param: ParamRef,
    pub normalized: f32,
    /// A hand is on it.
    pub held: bool,
}

/// What the score timeline shows.
pub struct ScoreCanvas {
    pub placements: Vec<PlacementView>,
    pub steps_per_screen: f32,
}

pub struct PlacementView {
    pub placement: u64,
    pub start_step: u32,
    pub selected: bool,
}

/// What the layout measured, reported back so paging and scrolling match
/// what is on screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Measured {
    pub score_rows: u16,
    pub mixer_strips: u16,
}
