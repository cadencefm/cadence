//! What is where.
//!
//! Whatever lays a frame out writes one entry for each shape that can be pointed at.
//! A lens reads them to learn what the pointer is over. An entry carries what the
//! shape is and the geometry needed to turn pointer travel into musical distance. It
//! carries no instruction.

use crate::frame::TileId;
use crate::input::Point;
use crate::layout::{Axis, ScrollKey};
use crate::score::Window;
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
    /// A scroll, in whichever lens or overlay laid it out.
    Scroll(Option<TileId>, ScrollHit),
}

impl Target {
    /// The tile it was drawn in, where it was drawn in one.
    pub fn tile(&self) -> Option<TileId> {
        match *self {
            Self::Score(tile, _) | Self::Control(tile, _) | Self::Scroll(tile, _) => tile,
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
    /// The ground under the lanes, where no lane lies.
    Timeline(TimeAxis),
}

/// How a timeline lies across the screen: one owner for turning song steps into
/// points and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeAxis {
    /// Where the timeline starts across the screen.
    pub left: f32,
    /// How wide it is.
    pub width: f32,
    /// The stretch of the song it shows.
    pub window: Window,
    /// How far a wheel turns, with command held, to show half or twice as many steps.
    pub zoom_travel: f32,
}

impl TimeAxis {
    /// How wide a step is.
    pub fn points_per_step(&self) -> f32 {
        (f64::from(self.width) / self.window.steps()) as f32
    }

    /// Where a song step, or a point within one, lies across the screen. A step
    /// outside the window lies outside the timeline.
    pub fn x(&self, step: f64) -> f32 {
        let from_left = (step - self.window.first()) * f64::from(self.width) / self.window.steps();
        self.left + from_left as f32
    }

    /// The song step a point across the screen lies over, with how far into it. A
    /// timeline with no width lies over its first step alone.
    pub fn step(&self, x: f32) -> f64 {
        self.window.first() + self.steps(x - self.left)
    }

    /// How many steps a distance across the screen covers: none on a timeline with no
    /// width.
    pub fn steps(&self, points: f32) -> f64 {
        if self.width > 0.0 {
            f64::from(points) * self.window.steps() / f64::from(self.width)
        } else {
            0.0
        }
    }

    /// The same timeline showing another stretch of the song.
    #[must_use]
    pub fn showing(self, window: Window) -> Self {
        Self { window, ..self }
    }
}

/// Part of a scroll: what it shows, where the wheel turns it, or its bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollHit {
    pub key: ScrollKey,
    /// The way its children follow one another.
    pub along: Axis,
    pub part: ScrollPart,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollPart {
    /// The room its children show in.
    Room {
        /// How long the first child shown is along the scroll, with the gap after it:
        /// how far a wheel turns to bring one more child in.
        child: f32,
    },
    /// The thumb, which shows how much of the scroll is shown and where.
    Thumb {
        /// How far the thumb travels from showing the first child first to showing
        /// the furthest first.
        travel: f32,
    },
    /// The track the thumb lies in, on one side of the thumb.
    Track(Toward),
}

/// Which way along a scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    /// Toward the first child.
    Start,
    /// Toward the last.
    End,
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
        self.under(point).next()
    }

    /// Every shape at a point, the topmost first.
    pub fn under(&self, point: Point) -> impl Iterator<Item = &Entry> {
        let topmost = self.entries.iter().rev();
        topmost.filter(move |entry| entry.shape.contains(point))
    }

    /// Every shape, in the order painted.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
}
