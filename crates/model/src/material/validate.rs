//! Project structural validation, node type/period signature checks, and dependency queries.

use super::{
    ConductorSlots, ContextMode, Id, Item, Lane, NodeBody, NodeOverrideScope, NodeType, Project,
    TransformOp, ValueUnit, VoiceSlots, ARP_RATE, CHANCE_PROBABILITY, DEGREE_OFFSET,
    EVERY_INTERVAL, MAX_COMBINE_INPUTS, MAX_DEPTH, MAX_DERIVED_OFFSET, MAX_GLOBAL_MODULATIONS,
    MAX_LANES, MAX_LITERAL_STEPS, MAX_NAME_LEN, MAX_NODES, MAX_PLACEMENTS, MAX_SECTIONS,
    MAX_SECTION_INSTANCES, RATCHET_COUNT, SHIFT_STEPS, SWING_AMOUNT, TIME_SCALE_FACTOR,
    TRANSPOSE_SEMITONES, VELOCITY_SCALE, VERSION,
};
use crate::macros::MAX_PROJECT_MACROS;
use crate::material::{ArpMode, PhaseMode};
use crate::params::ParamRef;
use anyhow::{ensure, Context, Result};
use cadence_music::event::{StepChange, StepCondition};
use cadence_sound::mixer::LiveFlags;
use cadence_sound::mixer::ValueMode;
use cadence_sound::mixer::{validate_rack_graph, EffectKind, Rack, RackRef, RackRole, MAX_RACKS};
use std::collections::{HashMap, HashSet};

impl Project {

    pub fn dependencies(&self, id: Id) -> Result<Vec<Id>> {
        Ok(self.node(id).context("Node does not exist")?.body.sources())
    }

    /// Everything placed above the song: the items of every section and the overrides of
    /// every instance.
    pub fn sheet_items(&self) -> impl Iterator<Item = &Item> {
        self.sections
            .iter()
            .flat_map(|section| section.items.iter())
            .chain(
                self.instances
                    .iter()
                    .flat_map(|instance| instance.overrides.iter()),
            )
    }

    /// Every node `lane` plays or can launch: placed on the song, placed by a section or
    /// one of its instances, or listed in `lane.launch`.
    pub fn lane_nodes<'a>(&'a self, lane: &'a Lane) -> impl Iterator<Item = Id> + 'a {
        lane.placements
            .iter()
            .map(|placement| placement.node)
            .chain(lane.launch.iter().map(|entry| entry.node))
            .chain(
                self.sheet_items()
                    .filter(move |item| item.lane() == lane.id)
                    .filter_map(|item| item.as_play().map(|p| p.node)),
            )
    }

    /// How many items lie on `lane`, on every sheet: the song's and those of every
    /// section and instance.
    pub fn placements_on(&self, lane: &Lane) -> usize {
        lane.placements.len()
            + self
                .sheet_items()
                .filter(|item| item.lane() == lane.id)
                .count()
    }

    /// The IDs of every placement (on Song, Section, or Instance) playing a node accepted by `plays`.
    pub fn placements_playing(&self, plays: impl Fn(Id) -> bool) -> Vec<Id> {
        self.lanes
            .iter()
            .flat_map(|lane| lane.placements.iter().map(|p| (p.id, p.node)))
            .chain(
                self.sheet_items()
                    .filter_map(|item| item.as_play().map(|p| (p.id, p.node))),
            )
            .filter(|(_, node)| plays(*node))
            .map(|(id, _)| id)
            .collect()
    }

    /// Repeat period of `node_id` when every active reachable node in its subgraph is strictly
    /// periodic (no active `Chance`, `Arp(Random)`, or `NoteEvent.probability < 1.0`).
    /// Returns `None` when any active reachable node depends on unwrapped clock time or is missing.
    pub fn strictly_periodic_period(&self, node_id: Id) -> Option<u64> {
        self.node(node_id)?;
        let stopped = self.visit_note_dag_in(
            std::iter::once(node_id),
            None,
            super::graph::DagWalkOptions::ACTIVE_FULL_SUBGRAPH,
            |node| {
                let non_periodic = match &node.body {
                    NodeBody::Notes { events, .. } => {
                        events.iter().any(|ev| ev.probability() < 1.0)
                    }
                    NodeBody::Variation { base, changes } => {
                        self.node(*base).is_none()
                            || changes
                                .iter()
                                .any(|c| c.events.iter().any(|ev| ev.probability() < 1.0))
                    }
                    NodeBody::Apply { op, main, side, .. } => {
                        self.node(*main).is_none()
                            || side.iter().any(|&s| self.node(s).is_none())
                            || matches!(
                                op,
                                TransformOp::Chance { .. }
                                    | TransformOp::Arp {
                                        mode: ArpMode::Random,
                                        ..
                                    }
                            )
                    }
                    _ => false,
                };
                if non_periodic {
                    std::ops::ControlFlow::Break(())
                } else {
                    std::ops::ControlFlow::Continue(())
                }
            },
        );
        if stopped {
            return None;
        }
        let period = self.node_period(node_id).ok()?;
        (period > 0 && i64::try_from(period).is_ok()).then_some(period)
    }

    /// True when `lane` names `rack`.
    pub fn lane_plays(&self, lane: &Lane, rack: Id) -> bool {
        lane.rack == rack
    }

    /// True when two lanes share the same Voice Rack.
    pub fn lanes_share_a_rack(&self, a: &Lane, b: &Lane) -> bool {
        a.rack == b.rack
    }

    /// True when at least one entity points at `node_id`.
    pub fn node_in_use(&self, id: Id) -> bool {
        self.pointer_counts().contains_key(&id)
    }

    pub fn validate_flags(&self, flags: &LiveFlags) -> Result<()> {
        for &id in flags.muted_lanes.iter().chain(&flags.solo_lanes) {
            ensure!(
                self.lane(id).is_some(),
                "Live flag references missing lane {id}"
            );
        }
        for &id in flags.muted_racks.iter().chain(&flags.solo_racks) {
            ensure!(
                self.rack(id).is_some(),
                "Live flag references missing rack {id}"
            );
        }
        Ok(())
    }

    pub fn prune_flags(&self, flags: &mut LiveFlags) {
        flags.muted_lanes.retain(|id| self.lane(*id).is_some());
        flags.solo_lanes.retain(|id| self.lane(*id).is_some());
        flags.muted_racks.retain(|id| self.rack(*id).is_some());
        flags.solo_racks.retain(|id| self.rack(*id).is_some());
    }

    /// Check the project identity independently of the payload's field layout.
    pub fn validate_version(version: u32) -> Result<()> {
        ensure!(
            version == VERSION,
            "Unsupported project version {version} (expected {VERSION})"
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        // Validate Voice Rack sample paths (full Sound Rack topology validated below).
        for rack in &self.racks {
            if let Some(voice) = rack.voice_patch() {
                for (_, zone, _, smp) in voice.sampler_modules() {
                    if let Some(path) = &smp.path {
                        ensure!(
                            !std::path::Path::new(path).is_absolute(),
                            "Rack {} zone {} sample path must be project-relative or a catalog label, not absolute ({path})",
                            rack.name,
                            zone.name()
                        );
                    }
                }
            }
        }

        Ok(())
    }

}
