//! Live mute and solo flags for lanes, racks and the master.

use super::StripRef;
use cadence_id::{LaneId, RackId};
use std::collections::BTreeSet;

/// Live mute and solo flags for lanes, racks and the master.
///
/// Saved with the project as you left them, never undone, never a song revision.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveFlags {
    pub muted_lanes: BTreeSet<LaneId>,
    pub solo_lanes: BTreeSet<LaneId>,
    pub muted_racks: BTreeSet<RackId>,
    pub solo_racks: BTreeSet<RackId>,
    pub master_muted: bool,
}

impl LiveFlags {
    pub fn is_empty(&self) -> bool {
        self.muted_lanes.is_empty()
            && self.solo_lanes.is_empty()
            && self.muted_racks.is_empty()
            && self.solo_racks.is_empty()
            && !self.master_muted
    }

    pub fn lane_muted(&self, lane: LaneId) -> bool {
        self.muted_lanes.contains(&lane)
    }

    pub fn lane_solo(&self, lane: LaneId) -> bool {
        self.solo_lanes.contains(&lane)
    }

    pub fn any_lane_solo(&self) -> bool {
        !self.solo_lanes.is_empty()
    }

    pub fn lane_enabled(&self, lane: LaneId) -> bool {
        !self.lane_muted(lane) && (!self.any_lane_solo() || self.lane_solo(lane))
    }

    pub fn set_lane_muted(&mut self, lane: LaneId, muted: bool) {
        if muted {
            self.muted_lanes.insert(lane);
        } else {
            self.muted_lanes.remove(&lane);
        }
    }

    pub fn set_lane_solo(&mut self, lane: LaneId, solo: bool) {
        if solo {
            self.solo_lanes.insert(lane);
        } else {
            self.solo_lanes.remove(&lane);
        }
    }

    pub fn strip_muted(&self, strip: StripRef) -> bool {
        match strip {
            StripRef::Master => self.master_muted,
            StripRef::Rack(id) => self.muted_racks.contains(&id),
        }
    }

    /// Whether a rack is soloed. The master is not a rack and has no solo.
    pub fn rack_solo(&self, rack: RackId) -> bool {
        self.solo_racks.contains(&rack)
    }

    pub fn set_strip_muted(&mut self, strip: StripRef, muted: bool) {
        match strip {
            StripRef::Master => self.master_muted = muted,
            StripRef::Rack(id) if muted => {
                self.muted_racks.insert(id);
            }
            StripRef::Rack(id) => {
                self.muted_racks.remove(&id);
            }
        }
    }

    pub fn set_rack_solo(&mut self, rack: RackId, solo: bool) {
        if solo {
            self.solo_racks.insert(rack);
        } else {
            self.solo_racks.remove(&rack);
        }
    }

    pub fn mixer_compatible(&self, other: &Self) -> bool {
        self.muted_racks == other.muted_racks
            && self.solo_racks == other.solo_racks
            && self.master_muted == other.master_muted
    }
}
