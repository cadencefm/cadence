//! A lane: one line of the arrangement, played into a rack.

use super::context::VoiceContext;
use super::item::Phase;
use cadence_id::{LaneId, NodeId, RackId};
use cadence_notation::name::Name;

/// The most launch slots a lane has.
pub const MAX_LANE_LAUNCHES: usize = 32;

pub type LaneName = Name<120>;

/// A launch slot: a node a lane can be made to play by hand while the song runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launch {
    pub node: NodeId,
    pub phase: Phase,
    /// How many steps along its clock the node is read.
    pub offset: i32,
}

impl Launch {
    /// The node as it is, on the song's clock.
    pub fn of(node: NodeId) -> Self {
        Self {
            node,
            phase: Phase::Song,
            offset: 0,
        }
    }
}

/// A lane: the rack it plays, what it sets for its own notes, and its launch slots. What
/// it plays and when is written on the sheets.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub id: LaneId,
    pub name: LaneName,
    pub rack: RackId,
    pub voice: VoiceContext,
    /// Its launch slots, in the order they are shown. A node has at most one.
    pub launch: Vec<Launch>,
}

impl Lane {
    /// A lane that sets nothing and has no launch slots.
    pub fn new(id: LaneId, name: LaneName, rack: RackId) -> Self {
        Self {
            id,
            name,
            rack,
            voice: VoiceContext::default(),
            launch: Vec::new(),
        }
    }
}
