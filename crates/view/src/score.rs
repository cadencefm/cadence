//! What the Score's timeline shows, in musical units: steps of the song, bars and
//! lanes. Whatever paints it maps them to the room it is given.

use crate::leaf::Hue;
use cadence_id::{ItemId, LaneId};
use std::num::NonZeroU32;

/// The stretch of the song shown across a timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// The step at the left edge.
    pub first_step: u32,
    /// How many steps there is room for across.
    pub steps: NonZeroU32,
}

impl Window {
    /// The step after the last one shown.
    pub fn until(&self) -> u64 {
        u64::from(self.first_step) + u64::from(self.steps.get())
    }
}

/// One bar of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Counted from one.
    pub number: u32,
    /// Its first step.
    pub start: u32,
    /// How many steps it holds.
    pub steps: u32,
    /// How many steps each of its beats holds.
    pub beat: u32,
}

/// Where a timeline is in the song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Time {
    pub window: Window,
    /// The bars that lie in the window, at least in part, in order.
    pub bars: Vec<Bar>,
    /// The step after the song's last.
    pub end: u32,
    /// The step playing, while the song plays.
    pub playhead: Option<u32>,
}

/// Bars numbered along a timeline, where a pointer seeks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruler(pub Time);

/// The ground of a timeline: its bars, beats and steps, the song's end and the
/// playhead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline(pub Time);

/// One lane and what shows on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneView {
    pub lane: LaneId,
    pub hue: Hue,
    pub window: Window,
    /// What shows on the lane in the window, in order.
    pub items: Vec<ItemView>,
}

/// A stretch of a lane where an item shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemView {
    pub item: ItemId,
    /// The first song step of the stretch.
    pub from: u32,
    /// The song step after its last.
    pub until: u32,
    pub name: String,
    pub selected: bool,
    /// The item silences the lane rather than playing.
    pub silence: bool,
}
