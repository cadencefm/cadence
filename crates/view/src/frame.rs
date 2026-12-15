//! One frame, described by meaning and arrangement.

use crate::layout::{Node, ScrollKey};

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
    /// The studio's chrome and the tiles inside it, split as the workspace has them.
    pub root: Node,
    /// Open overlays, outermost first.
    pub overlays: Vec<Overlay>,
    pub focused: TileId,
}

/// How the screen is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Appearance {
    pub ui_scale: UiScale,
    pub theme: ThemeName,
}

/// How large everything is drawn, 1 being the size it was designed at: from 0.85 to
/// 1.5, the range every length and line of text is laid out to hold.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct UiScale(f32);

impl UiScale {
    /// The smallest everything is drawn.
    pub const LEAST: Self = Self(0.85);
    /// The size everything was designed at.
    pub const ONE: Self = Self(1.0);
    /// The largest everything is drawn.
    pub const MOST: Self = Self(1.5);

    /// A scale, where it lies in the range.
    pub fn new(scale: f32) -> Option<Self> {
        (Self::LEAST.0..=Self::MOST.0)
            .contains(&scale)
            .then_some(Self(scale))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Default for UiScale {
    fn default() -> Self {
        Self::ONE
    }
}

/// Which of the editor's themes the screen is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeName {
    /// Slate and phosphor, for a dark room.
    #[default]
    CadenceDark,
    /// Ink-blue surfaces and neon signal, for a darker room.
    MidnightNeon,
    /// Slate type on pale surfaces, for daylight.
    StudioLight,
}

/// Something shown over the tiles, on the screen's top layer.
pub struct Overlay {
    /// Whether everything beneath is dimmed, and cannot be pointed at, while it is
    /// open.
    pub dims: bool,
    /// Laid out in the whole screen.
    pub root: Node,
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
    /// The furthest child that can be shown first: from it on, the children fill the
    /// room.
    pub furthest: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ui_scale_lies_between_its_least_and_its_most() {
        assert_eq!(UiScale::new(0.85), Some(UiScale::LEAST));
        assert_eq!(UiScale::new(1.5), Some(UiScale::MOST));
        assert_eq!(UiScale::new(1.25).map(UiScale::get), Some(1.25));
        assert_eq!(UiScale::new(0.84), None);
        assert_eq!(UiScale::new(1.51), None);
        assert_eq!(UiScale::new(f32::NAN), None);
        assert_eq!(UiScale::default(), UiScale::ONE);
    }
}
