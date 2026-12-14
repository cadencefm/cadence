//! When a change made while the song plays is heard.

use cadence_id::NodeId;

/// The most bars a launch waits for.
pub const MAX_BOUNDARY_BARS: u32 = 64;

/// The most steps after a boundary a change may come and still land on it.
pub const MAX_LATE_TOLERANCE: u32 = 4;

/// Where a change lands on the playing clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Now,
    Beat,
    Bar,
    /// The next bar that is a multiple of `count`.
    Bars {
        count: u32,
    },
    /// The next step where this node comes round.
    Cycle {
        node: NodeId,
    },
}

/// When an edit to the song is heard while it plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditTiming {
    /// On the next step.
    #[default]
    Now,
    /// Where a launch would land.
    Launch,
}

/// A song's timing for what is done to it by hand while it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveTiming {
    pub launch: Boundary,
    pub edits: EditTiming,
    /// A change made within this many steps after a boundary lands on it.
    pub late_tolerance_steps: u32,
}

impl Default for LiveTiming {
    fn default() -> Self {
        Self {
            launch: Boundary::Bar,
            edits: EditTiming::Now,
            late_tolerance_steps: 1,
        }
    }
}
