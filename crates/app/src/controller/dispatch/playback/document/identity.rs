//! Allocation survives undo. A live reference survives reordering and edits,
//! but expires on removal, even when undo brings the same authored ID back.
use super::{Document, Edit, HashMap, Id, Project};
use crate::generation::Generation;
use cadence_core::rack::ZoneIds;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ZoneIdentity(Generation);

#[derive(Default)]
struct RackLifetime {
    generation: Generation,
    zones: HashMap<u16, Generation>,
}

/// Which lifetimes end on this history edge, in either direction. An edit
/// batch can remove and reinsert a key without changing final membership.
#[derive(Clone, Debug)]
pub(super) enum Retirement {
    Snapshot,
    Rack(Id),
    Voice(Id),
    Zone(Id, u16),
}

impl Retirement {
    pub(super) fn for_edits(project: &Project, edits: &[Edit]) -> Vec<Self> {
        let mut retired = Vec::new();
        for edit in edits {
            match *edit {
                Edit::RemoveRack { id } => retired.push(Self::Rack(id)),
                Edit::ReplaceRackVoice { id, .. } => retired.push(Self::Voice(id)),
                Edit::RemoveRackZone { rack, zone } => retired.push(Self::Zone(rack, zone)),
                Edit::UpdateRackVoice { id, ref voice } if edits.len() > 1 => {
                    if let Some(previous) = project.voice_patch(id) {
                        for zone in previous.zones() {
                            if voice.zone(zone.id()).is_none() {
                                retired.push(Self::Zone(id, zone.id()));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        retired
    }
}

/// Only allocation history travels across a New/Open undo boundary.
#[derive(Default, Clone)]
pub(super) struct ZoneHistory(Arc<HashMap<Id, ZoneIds>>);

#[derive(Default)]
pub(super) struct Identities {
    document: Generation,
    racks: HashMap<Id, RackLifetime>,
    pub(super) history: ZoneHistory,
}

impl Identities {
    pub(super) fn new(project: &Project) -> Self {
        let mut ids = Self::default();
        ids.observe(project, &[]);
        ids
    }

    pub(super) fn observe(&mut self, project: &Project, retired: &[Retirement]) {
        for change in retired {
            match *change {
                Retirement::Snapshot => {
                    self.document.invalidate();
                    self.racks.clear();
                }
                Retirement::Rack(id) => {
                    self.racks.remove(&id);
                }
                Retirement::Voice(id) => {
                    if let Some(rack) = self.racks.get_mut(&id) {
                        rack.zones.clear();
                    }
                }
                Retirement::Zone(id, zone) => {
                    if let Some(rack) = self.racks.get_mut(&id) {
                        rack.zones.remove(&zone);
                    }
                }
            }
        }
        self.racks.retain(|&id, _| project.voice_rack(id).is_some());
        for rack in project.voice_racks() {
            let Some(patch) = rack.voice_patch() else {
                continue;
            };
            let live = self.racks.entry(rack.id).or_default();
            live.zones.retain(|&id, _| patch.zone(id).is_some());
            for zone in patch.zones() {
                live.zones.entry(zone.id()).or_default();
            }

            let mut cursor = self.history.0.get(&rack.id).copied().unwrap_or_default();
            cursor.observe(patch);
            if self.history.0.get(&rack.id) != Some(&cursor) {
                Arc::make_mut(&mut self.history.0).insert(rack.id, cursor);
            }
        }
    }
}

impl Document {
    pub(crate) fn zone_ids(&self, rack: Id) -> anyhow::Result<ZoneIds> {
        use anyhow::Context;
        self.identities
            .history
            .0
            .get(&rack)
            .copied()
            .context("Sound Rack missing")
    }

    pub(crate) fn zone_identity(&self, rack: Id, zone: u16) -> Option<ZoneIdentity> {
        let live = self.identities.racks.get(&rack)?;
        live.zones.get(&zone).cloned().map(ZoneIdentity)
    }

    pub(crate) fn rack_generation(&self, rack: Id) -> Option<Generation> {
        self.identities
            .racks
            .get(&rack)
            .map(|r| r.generation.clone())
    }

    pub(crate) fn generation(&self) -> Generation {
        self.identities.document.clone()
    }
}
