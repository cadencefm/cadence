//! What is where.
//!
//! Whatever lays a frame out writes one entry for each shape that can be pointed at.
//! A lens reads them to learn what the pointer is over. An entry carries what the
//! shape is and the geometry needed to turn pointer travel into musical distance. It
//! carries no instruction.

use crate::frame::TileId;
use crate::input::Point;
use cadence_id::{ItemId, LaneId};
use cadence_model::address::Address;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(self, point: Point) -> bool {
        (self.x..self.x + self.w).contains(&point.x) && (self.y..self.y + self.h).contains(&point.y)
    }

    /// What both rectangles cover. Where they do not meet it has no width or no
    /// height, and so contains nothing.
    #[must_use]
    pub fn meet(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self {
            x,
            y,
            w: (right - x).max(0.0),
            h: (bottom - y).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Chrome(ChromeHit),
    /// Part of the Score, in the tile it was drawn in.
    Score(Option<TileId>, ScoreHit),
    /// A control, in whichever lens or overlay drew it.
    Control(Option<TileId>, ControlHit),
}

impl Target {
    /// The tile it was drawn in, where it was drawn in one.
    pub fn tile(&self) -> Option<TileId> {
        match *self {
            Self::Score(tile, _) | Self::Control(tile, _) => tile,
            Self::Chrome(ChromeHit::TileHeader(tile)) => Some(tile),
            Self::Chrome(ChromeHit::Play) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeHit {
    Play,
    TileHeader(TileId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScoreHit {
    /// Where an item shows.
    Item { item: ItemId, axis: TimeAxis },
    /// A lane where nothing shows.
    Lane { lane: LaneId, axis: TimeAxis },
    /// The bar ruler above the lanes.
    Ruler(TimeAxis),
}

/// How a timeline lies across the screen: one owner for turning song steps into
/// points and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeAxis {
    /// Where the window's first step starts across the screen.
    pub left: f32,
    pub first_step: u32,
    pub points_per_step: f32,
}

impl TimeAxis {
    /// Where a song step starts across the screen. A step before the first lies left
    /// of the timeline.
    pub fn x(&self, step: i64) -> f32 {
        let steps = step - i64::from(self.first_step);
        self.left + steps as f32 * self.points_per_step
    }

    /// The song step a point across the screen lies over, with how far into it.
    pub fn step(&self, x: f32) -> f64 {
        let steps = f64::from((x - self.left) / self.points_per_step);
        f64::from(self.first_step) + steps
    }

    /// How many steps a distance across the screen covers.
    pub fn steps(&self, points: f32) -> f32 {
        points / self.points_per_step
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlHit {
    pub address: Address,
    pub normalized: f32,
    /// Pointer travel from one end of the control to the other.
    pub travel_points: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub shape: Rect,
    pub target: Target,
}

#[derive(Default)]
pub struct HitMap {
    entries: Vec<Entry>,
}

impl HitMap {
    /// Adds a shape painted over every one added before it.
    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    /// The topmost shape at a point.
    pub fn at(&self, point: Point) -> Option<&Entry> {
        let mut topmost = self.entries.iter().rev();
        topmost.find(|entry| entry.shape.contains(point))
    }

    /// Every shape, in the order painted.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
}
