//! Reusable sub-graph presets ([`SubgraphPreset`]), induced sub-graph extraction,
//! and monotonic ID-remapped preset insertion into a [`ProjectGraph`].

use super::mutate::retain_refs;
use super::{ProjectGraph, MAX_GROUPS, MAX_NODES, MAX_WIRES};
use crate::graph::ids::{GroupId, NodeId, ParamTarget, WireId};
use crate::graph::nodes::{validate_printable_name, BusRole, NodeBody, SectionDelta};
use crate::graph::ports::{accepts_in_port, out_port_signal, InPort, OutPort};
use crate::graph::wires::SmartWire;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const SUBGRAPH_PRESET_VERSION: u32 = 1;

/// Reusable, portable sub-graph preset (`SUBGRAPH_PRESET_VERSION = 1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubgraphPreset {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub graph: ProjectGraph,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_port: Option<(NodeId, InPort)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_port: Option<(NodeId, OutPort)>,
}

/// Remapped IDs produced when instantiating a [`SubgraphPreset`] inside a [`ProjectGraph`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetInsertion {
    pub node_map: BTreeMap<NodeId, NodeId>,
    pub wire_map: BTreeMap<WireId, WireId>,
    pub group_map: BTreeMap<GroupId, GroupId>,
    pub entry_port: Option<(NodeId, InPort)>,
    pub exit_port: Option<(NodeId, OutPort)>,
}

impl SubgraphPreset {
    pub const VERSION: u32 = SUBGRAPH_PRESET_VERSION;

    /// Extract the induced sub-graph over `selection` into a validated [`SubgraphPreset`].
    pub fn extract(
        source: &ProjectGraph,
        name: impl Into<String>,
        category: Option<String>,
        selection: &BTreeSet<NodeId>,
    ) -> Result<Self> {
        ensure!(
            !selection.is_empty(),
            "Cannot extract an empty SubgraphPreset"
        );
        let mut sub = ProjectGraph::new();
        for &nid in selection {
            let n = source
                .node(nid)
                .with_context(|| format!("Selected node {nid} does not exist"))?;
            ensure!(
                !matches!(&n.body, NodeBody::Bus(b) if b.role == BusRole::Master),
                "SubgraphPreset cannot include the Master bus"
            );
            sub.nodes.insert(nid, n.clone());
        }

        let mut inc_groups = BTreeSet::new();
        for (&gid, g) in &source.groups {
            if !g.members.is_empty() && g.members.is_subset(selection) {
                sub.groups.insert(gid, g.clone());
                inc_groups.insert(gid);
            }
        }

        for n in sub.nodes.values_mut() {
            if n.group.is_some_and(|g| !inc_groups.contains(&g)) {
                n.group = None;
            }
            if let NodeBody::Section(sec) = &mut n.body {
                if sec.base_section.is_some_and(|b| !selection.contains(&b)) {
                    sec.base_section = None;
                }
            }
        }

        let mut inc_wires: BTreeSet<WireId> = source
            .wires
            .iter()
            .filter_map(|(&wid, w)| {
                (selection.contains(&w.from.0) && selection.contains(&w.to.0)).then_some(wid)
            })
            .collect();
        // Fixed-point prune any WireParam wire whose target wire was outside `selection`.
        loop {
            let before = inc_wires.len();
            let snapshot = inc_wires.clone();
            inc_wires.retain(|wid| match source.wires[wid].to.1 {
                InPort::WireParam { wire: target, .. } => snapshot.contains(&target),
                _ => true,
            });
            if inc_wires.len() == before {
                break;
            }
        }
        for &wid in &inc_wires {
            sub.wires.insert(wid, source.wires[&wid]);
        }
        retain_refs(
            &mut sub.nodes,
            |n| selection.contains(&n),
            |w| inc_wires.contains(&w),
        );

        let preset = Self {
            version: SUBGRAPH_PRESET_VERSION,
            name: name.into(),
            category,
            graph: sub,
            entry_port: None,
            exit_port: None,
        };
        preset.validate()?;
        Ok(preset)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == SUBGRAPH_PRESET_VERSION && !self.graph.nodes.is_empty(),
            "Unsupported or empty SubgraphPreset"
        );
        validate_printable_name(&self.name, 80, "Preset")?;
        if let Some(cat) = &self.category {
            validate_printable_name(cat, 48, "Preset category")?;
        }
        self.graph.validate_contents(false)?;
        if let Some((nid, in_p)) = self.entry_port {
            let n = self
                .graph
                .node(nid)
                .context("Preset entry_port node missing")?;
            ensure!(
                accepts_in_port(&n.body, in_p),
                "SubgraphPreset entry_port ({nid}, {in_p:?}) is not accepted by {}",
                n.body.kind_label()
            );
            if let InPort::WireParam { wire, param } = in_p {
                let tw = self
                    .graph
                    .wire(wire)
                    .context("Preset entry_port WireParam target wire missing")?;
                ensure!(
                    tw.to.0 == nid && tw.param_spec(param).is_some_and(|s| s.is_modulatable()),
                    "Preset entry_port WireParam ({wire}, {param}) invalid for node {nid}"
                );
            }
        }
        if let Some((nid, out_p)) = self.exit_port {
            let n = self
                .graph
                .node(nid)
                .context("Preset exit_port node missing")?;
            ensure!(
                out_port_signal(&n.body, out_p).is_some(),
                "SubgraphPreset exit_port has no output signal"
            );
        }
        Ok(())
    }

    /// Return the audio output port(s) of this preset: its explicit `exit_port` when audio,
    /// or all terminal internal audio nodes (nodes with an `Audio` `Out` port and no outgoing
    /// internal `AudioIn` wire) when `exit_port` is unset.
    pub fn terminal_audio_outputs(&self) -> Vec<(NodeId, OutPort)> {
        if let Some((nid, port)) = self.exit_port {
            let is_audio = self
                .graph
                .node(nid)
                .and_then(|n| out_port_signal(&n.body, port))
                == Some(crate::graph::SignalKind::Audio);
            return if is_audio {
                vec![(nid, port)]
            } else {
                Vec::new()
            };
        }
        self.graph
            .nodes
            .iter()
            .filter_map(|(&nid, n)| {
                let is_audio =
                    out_port_signal(&n.body, OutPort::Out) == Some(crate::graph::SignalKind::Audio);
                let has_internal_audio_out = self.graph.wires.values().any(|w| {
                    !w.muted && w.from == (nid, OutPort::Out) && w.to.1 == InPort::AudioIn
                });
                (is_audio && !has_internal_audio_out).then_some((nid, OutPort::Out))
            })
            .collect()
    }
}

impl ProjectGraph {
    /// Instantiate a validated [`SubgraphPreset`] into this graph with fresh monotonic IDs.
    pub fn insert_preset(&mut self, preset: &SubgraphPreset) -> Result<PresetInsertion> {
        preset.validate()?;
        ensure!(
            self.nodes.len() + preset.graph.nodes.len() <= MAX_NODES
                && self.wires.len() + preset.graph.wires.len() <= MAX_WIRES
                && self.groups.len() + preset.graph.groups.len() <= MAX_GROUPS,
            "Inserting SubgraphPreset exceeds graph capacity"
        );
        let node_map: BTreeMap<_, _> = preset
            .graph
            .nodes
            .keys()
            .map(|&k| (k, self.alloc_node_id()))
            .collect();
        let wire_map: BTreeMap<_, _> = preset
            .graph
            .wires
            .keys()
            .map(|&k| (k, self.alloc_wire_id()))
            .collect();
        let group_map: BTreeMap<_, _> = preset
            .graph
            .groups
            .keys()
            .map(|&k| (k, self.alloc_group_id()))
            .collect();
        let remap_target = |t: ParamTarget| match t {
            ParamTarget::Node { node, param } => ParamTarget::node(node_map[&node], param),
            ParamTarget::Wire { wire, param } => ParamTarget::wire(wire_map[&wire], param),
        };

        for (&old_nid, node) in &preset.graph.nodes {
            let new_nid = node_map[&old_nid];
            let mut c = node.clone();
            c.id = new_nid;
            c.group = c.group.map(|g| group_map[&g]);
            match &mut c.body {
                NodeBody::Section(sec) => {
                    sec.base_section = sec.base_section.map(|b| node_map[&b]);
                    for d in &mut sec.deltas {
                        *d = match *d {
                            SectionDelta::Activate { node: n } => {
                                SectionDelta::activate(node_map[&n])
                            }
                            SectionDelta::Suppress { node: n } => {
                                SectionDelta::suppress(node_map[&n])
                            }
                            SectionDelta::Swap {
                                inherited,
                                replacement,
                            } => SectionDelta::swap(node_map[&inherited], node_map[&replacement]),
                            SectionDelta::Pin { target, norm } => {
                                SectionDelta::pin(remap_target(target), norm)
                            }
                            SectionDelta::MuteOverride { node: n, muted } => {
                                SectionDelta::mute_override(node_map[&n], muted)
                            }
                            SectionDelta::PhaseOffset { node: n, steps } => {
                                SectionDelta::phase_offset(node_map[&n], steps)
                            }
                            SectionDelta::Transpose { node: n, semitones } => {
                                SectionDelta::transpose(node_map[&n], semitones)
                            }
                        };
                    }
                }
                NodeBody::Notes(notes) => {
                    for span in &mut notes.events {
                        for (t, _) in &mut span.locks {
                            *t = remap_target(*t);
                        }
                    }
                }
                _ => {}
            }
            self.nodes.insert(new_nid, c);
        }

        let remap_in_port = |p: InPort| match p {
            InPort::WireParam { wire, param } => InPort::WireParam {
                wire: wire_map[&wire],
                param,
            },
            other => other,
        };
        for (&old_wid, w) in &preset.graph.wires {
            let id = wire_map[&old_wid];
            self.wires.insert(
                id,
                SmartWire {
                    id,
                    from: (node_map[&w.from.0], w.from.1),
                    to: (node_map[&w.to.0], remap_in_port(w.to.1)),
                    payload: w.payload,
                    muted: w.muted,
                },
            );
        }

        for (&old_gid, g) in &preset.graph.groups {
            let id = group_map[&old_gid];
            let mut c = g.clone();
            c.id = id;
            c.members = g.members.iter().map(|n| node_map[n]).collect();
            c.macro_pins = g
                .macro_pins
                .iter()
                .map(|(t, l, n, p)| (*t, l.clone(), node_map[n], *p))
                .collect();
            self.groups.insert(id, c);
        }

        Ok(PresetInsertion {
            entry_port: preset
                .entry_port
                .map(|(n, p)| (node_map[&n], remap_in_port(p))),
            exit_port: preset.exit_port.map(|(n, p)| (node_map[&n], p)),
            node_map,
            wire_map,
            group_map,
        })
    }
}
