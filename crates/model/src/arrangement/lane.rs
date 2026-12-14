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

/// One change to a lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Rename(LaneName),
    /// Has it play into another rack.
    Rack(RackId),
    /// Adds a launch slot after the others, or changes how the slot the lane has for
    /// the node is read.
    Launch(Launch),
    /// Takes the launch slot for a node away.
    Unlaunch(NodeId),
}

/// A lane asked to give up a launch slot it does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotLaunched(pub NodeId);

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

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), NotLaunched> {
        match edit {
            Edit::Rename(name) => self.name = name,
            Edit::Rack(rack) => self.rack = rack,
            Edit::Launch(launch) => {
                let held = self.launch.iter_mut().find(|held| held.node == launch.node);
                match held {
                    Some(held) => *held = launch,
                    None => self.launch.push(launch),
                }
            }
            Edit::Unlaunch(node) => {
                let at = self.launch.iter().position(|held| held.node == node);
                self.launch.remove(at.ok_or(NotLaunched(node))?);
            }
        }
        Ok(())
    }
}
