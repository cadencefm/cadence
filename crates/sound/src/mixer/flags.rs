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

    /// These flags for the lanes and racks that are still there. A lane or a rack that
    /// is gone mutes nothing and solos nothing.
    pub fn only(&self, lane: impl Fn(LaneId) -> bool, rack: impl Fn(RackId) -> bool) -> Self {
        let lanes = |held: &BTreeSet<LaneId>| held.iter().copied().filter(|id| lane(*id)).collect();
        let racks = |held: &BTreeSet<RackId>| held.iter().copied().filter(|id| rack(*id)).collect();
        Self {
            muted_lanes: lanes(&self.muted_lanes),
            solo_lanes: lanes(&self.solo_lanes),
            muted_racks: racks(&self.muted_racks),
            solo_racks: racks(&self.solo_racks),
            master_muted: self.master_muted,
        }
    }

    /// Whether the same racks are heard under these flags as under `other`: the racks
    /// muted, the racks soloed and the master. Lanes are not asked about.
    pub fn same_racks(&self, other: &Self) -> bool {
        self.muted_racks == other.muted_racks
            && self.solo_racks == other.solo_racks
            && self.master_muted == other.master_muted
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

    /// Whether a lane is heard. A soloed lane is, though it is muted, as a rack soloed
    /// by hand is; any other lane is unless it is muted or another lane is soloed.
    pub fn lane_enabled(&self, lane: LaneId) -> bool {
        self.lane_solo(lane) || (!self.lane_muted(lane) && !self.any_lane_solo())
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;

    #[test]
    fn a_soloed_lane_is_heard_though_muted_and_silences_the_lanes_that_are_not() {
        let (one, two, three) = (id!(LaneId(1)), id!(LaneId(2)), id!(LaneId(3)));
        let mut flags = LiveFlags::default();
        flags.set_lane_muted(two, true);
        let heard = |flags: &LiveFlags| [one, two, three].map(|lane| flags.lane_enabled(lane));
        assert_eq!(heard(&flags), [true, false, true]);
        flags.set_lane_solo(two, true);
        assert_eq!(heard(&flags), [false, true, false]);
        flags.set_lane_solo(two, false);
        flags.set_lane_solo(three, true);
        assert_eq!(heard(&flags), [false, false, true]);
    }
}
