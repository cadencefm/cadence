//! What is where. The scene writes one entry per interactive shape as it
//! lays the frame out; lenses read them to learn what the pointer is over.
//! An entry carries identity and the geometry needed to turn pointer travel
//! into musical distance. It carries no instruction.

use cadence_model::ParamRef;

use crate::frame::TileId;
use crate::input::Point;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Chrome(ChromeHit),
    Score(TileId, ScoreHit),
    /// A control widget, in whichever lens drew it.
    Control(TileId, ControlHit),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChromeHit {
    Play,
    TileHeader(TileId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScoreHit {
    Placement {
        placement: u64,
        start_step: u32,
        points_per_step: f32,
    },
    Ruler {
        points_per_step: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlHit {
    pub param: ParamRef,
    pub normalized: f32,
    /// Pointer travel from one end of the control to the other.
    pub travel_points: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub shape: Rect,
    pub target: Target,
}

#[derive(Default)]
pub struct HitMap {
    entries: Vec<Entry>,
}

impl HitMap {
    /// Later entries are painted over earlier ones.
    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    pub fn at(&self, point: Point) -> Option<&Entry> {
        self.entries.iter().rev().find(|entry| {
            let r = entry.shape;
            point.x >= r.x && point.x < r.x + r.w && point.y >= r.y && point.y < r.y + r.h
        })
    }
}

impl Target {
    pub fn tile(&self) -> Option<TileId> {
        match *self {
            Self::Score(tile, _) | Self::Control(tile, _) => Some(tile),
            Self::Chrome(ChromeHit::TileHeader(tile)) => Some(tile),
            Self::Chrome(ChromeHit::Play) => None,
        }
    }
}
