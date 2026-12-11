//! Live mute and solo performance flags for arrangement lanes and Sound Racks.

use super::RackRef;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

fn is_false(value: &bool) -> bool {
    !*value
}

/// Live mute and solo flags for lanes and Sound Racks.
///
/// Saved with the project as you left them, never undone, never a song revision.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveFlags {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub muted_lanes: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub solo_lanes: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub muted_racks: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub solo_racks: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "is_false")]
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

    pub fn lane_muted(&self, lane: u64) -> bool {
        self.muted_lanes.contains(&lane)
    }

    pub fn lane_solo(&self, lane: u64) -> bool {
        self.solo_lanes.contains(&lane)
    }

    pub fn any_lane_solo(&self) -> bool {
        !self.solo_lanes.is_empty()
    }

    pub fn lane_enabled(&self, lane: u64) -> bool {
        !self.lane_muted(lane) && (!self.any_lane_solo() || self.lane_solo(lane))
    }

    pub fn set_lane_muted(&mut self, lane: u64, muted: bool) {
        if muted {
            self.muted_lanes.insert(lane);
        } else {
            self.muted_lanes.remove(&lane);
        }
    }

    pub fn set_lane_solo(&mut self, lane: u64, solo: bool) {
        if solo {
            self.solo_lanes.insert(lane);
        } else {
            self.solo_lanes.remove(&lane);
        }
    }

    pub fn rack_muted(&self, rack: RackRef) -> bool {
        match rack {
            RackRef::Master => self.master_muted,
            RackRef::Rack(id) => self.muted_racks.contains(&id),
        }
    }

    pub fn rack_solo(&self, rack: RackRef) -> bool {
        match rack {
            RackRef::Rack(id) => self.solo_racks.contains(&id),
            RackRef::Master => false,
        }
    }

    pub fn set_rack_muted(&mut self, rack: RackRef, muted: bool) -> Result<()> {
        match rack {
            RackRef::Master => self.master_muted = muted,
            RackRef::Rack(id) => {
                if muted {
                    self.muted_racks.insert(id);
                } else {
                    self.muted_racks.remove(&id);
                }
            }
        }
        Ok(())
    }

    pub fn set_rack_solo(&mut self, rack: RackRef, solo: bool) -> Result<()> {
        match rack {
            RackRef::Master => bail!("Master cannot be soloed"),
            RackRef::Rack(id) => {
                if solo {
                    self.solo_racks.insert(id);
                } else {
                    self.solo_racks.remove(&id);
                }
            }
        }
        Ok(())
    }

    pub fn mixer_compatible(&self, other: &Self) -> bool {
        self.muted_racks == other.muted_racks
            && self.solo_racks == other.solo_racks
            && self.master_muted == other.master_muted
    }
}
