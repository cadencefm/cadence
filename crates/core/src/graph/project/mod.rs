//! Unified [`Project`], [`ProjectMeta`], and [`ProjectGraph`] container decomposed into
//! cohesive submodules (`mutate`, `topology`, `validate`, `preset`).

mod mutate;
pub mod preset;
mod topology;
mod validate;

pub use preset::{PresetInsertion, SubgraphPreset, SUBGRAPH_PRESET_VERSION};

use crate::graph::groups::Group;
use crate::graph::ids::{GroupId, NodeId, ParamTarget, WireId};
use crate::graph::nodes::{
    validate_printable_name, BusRole, BusSpec, Node, NodeBody, ResolvedSection, ScaleSpec,
    SectionSpec,
};
use crate::graph::params::{normalize_choice_token, ParamKey};
use crate::graph::ports::{out_port_signal, InPort, OutPort, SignalKind};
use crate::graph::wires::SmartWire;
use crate::music::{EndRule, TimeSignature};
use anyhow::{anyhow, ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const VERSION: u32 = 1;
pub const MAX_NODES: usize = 1_024;
pub const MAX_WIRES: usize = 4_096;
pub const MAX_GROUPS: usize = 128;

/// Global song conductor defaults and playback end behavior.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMeta {
    pub title: String,
    pub bpm: f64,
    pub time_signature: TimeSignature,
    pub scale: ScaleSpec,
    #[serde(default)]
    pub swing: f32,
    #[serde(default)]
    pub end_rule: EndRule,
    /// Optional song-level default harmonic degree progression `Control` node inherited by any
    /// `Section` that does not connect its own `InPort::HarmonyIn` wire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_harmony: Option<NodeId>,
}

impl Default for ProjectMeta {
    fn default() -> Self {
        Self {
            title: "Untitled".into(),
            bpm: 120.0,
            time_signature: TimeSignature::COMMON,
            scale: ScaleSpec::minor(60),
            swing: 0.0,
            end_rule: EndRule::Loop,
            default_harmony: None,
        }
    }
}

impl ProjectMeta {
    pub fn validate(&self) -> Result<()> {
        validate_printable_name(&self.title, 120, "Project title")?;
        ensure!(
            self.bpm.is_finite() && (20.0..=300.0).contains(&self.bpm),
            "Project BPM must be finite and within 20.0..=300.0"
        );
        self.time_signature.validate()?;
        self.scale.validate()?;
        ensure!(
            self.swing.is_finite() && (0.0..=0.5).contains(&self.swing),
            "Project swing must be finite and within 0.0..=0.5"
        );
        Ok(())
    }
}

/// Top-level persisted Cadence project document (`VERSION = 1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub meta: ProjectMeta,
    pub start_section: NodeId,
    pub graph: ProjectGraph,
}

impl Default for Project {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl Project {
    pub const VERSION: u32 = VERSION;

    /// Construct a minimal valid project containing one entry [`NodeBody::Section`]
    /// and the singular non-deletable `Master` [`NodeBody::Bus`].
    pub fn new(title: impl Into<String>) -> Self {
        let mut graph = ProjectGraph::new();
        let start_section = graph
            .insert_node("Section 1", NodeBody::Section(SectionSpec::default()))
            .expect("initial section within bounds");
        let _master = graph
            .insert_node("Master", NodeBody::Bus(BusSpec::master()))
            .expect("initial master bus within bounds");
        Self {
            version: VERSION,
            meta: ProjectMeta {
                title: title.into(),
                ..ProjectMeta::default()
            },
            start_section,
            graph,
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION,
            "Unsupported project schema version {} (expected {})",
            self.version,
            VERSION
        );
        self.meta.validate()?;
        ensure!(
            matches!(
                self.graph.node(self.start_section).map(|n| &n.body),
                Some(NodeBody::Section(_))
            ),
            "start_section {} must be an existing Section node",
            self.start_section
        );
        if let Some(hid) = self.meta.default_harmony {
            let sig = self
                .graph
                .node(hid)
                .and_then(|n| out_port_signal(&n.body, OutPort::Out));
            ensure!(
                sig == Some(SignalKind::Control),
                "default_harmony {hid} must be an existing Control node"
            );
        }
        self.graph.validate()
    }

    #[inline]
    pub fn resolve_section_for_pass(
        &self,
        section_id: NodeId,
        pass: Option<u8>,
    ) -> Result<ResolvedSection> {
        self.graph
            .resolve_section_for_pass(&self.meta, section_id, pass)
    }

    #[inline]
    pub fn resolve_section(&self, section_id: NodeId) -> Result<ResolvedSection> {
        self.resolve_section_for_pass(section_id, None)
    }

    pub fn remove_node(&mut self, node_id: NodeId) -> Result<Node> {
        let next_start = (node_id == self.start_section)
            .then(|| self.fallback_start_section(node_id))
            .transpose()?;
        let removed = self.graph.remove_node(node_id)?;
        if let Some(replacement) = next_start {
            self.start_section = replacement;
        }
        if self.meta.default_harmony == Some(node_id) {
            self.meta.default_harmony = None;
        }
        Ok(removed)
    }

    pub fn dissolve_node(&mut self, node_id: NodeId) -> Result<Vec<WireId>> {
        let next_start = (node_id == self.start_section)
            .then(|| self.fallback_start_section(node_id))
            .transpose()?;
        let healed = self.graph.dissolve_node(node_id)?;
        if let Some(replacement) = next_start {
            self.start_section = replacement;
        }
        if self.meta.default_harmony == Some(node_id) {
            self.meta.default_harmony = None;
        }
        Ok(healed)
    }

    #[inline]
    pub fn splice_node(
        &mut self,
        wire_id: WireId,
        name: impl Into<String>,
        body: NodeBody,
    ) -> Result<(NodeId, WireId, WireId)> {
        self.graph.splice_node(wire_id, name, body)
    }

    fn fallback_start_section(&self, removing: NodeId) -> Result<NodeId> {
        for wire in self.graph.wires.values() {
            if !wire.muted
                && wire.from == (removing, OutPort::Out)
                && wire.to.1 == InPort::ScoreIn
                && wire.to.0 != removing
                && matches!(
                    self.graph.node(wire.to.0).map(|n| &n.body),
                    Some(NodeBody::Section(_))
                )
            {
                return Ok(wire.to.0);
            }
        }
        self.graph
            .nodes
            .iter()
            .find_map(|(&id, n)| {
                (id != removing && matches!(n.body, NodeBody::Section(_))).then_some(id)
            })
            .ok_or_else(|| anyhow!("Cannot remove the only Section in the project"))
    }
}

/// Directed musical graph storing all nodes, smart wires, and transparent groups.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectGraph {
    pub(crate) nodes: BTreeMap<NodeId, Node>,
    #[serde(default)]
    pub(crate) wires: BTreeMap<WireId, SmartWire>,
    #[serde(default)]
    pub(crate) groups: BTreeMap<GroupId, Group>,
    #[serde(skip)]
    pub(crate) next_node_raw: u64,
    #[serde(skip)]
    pub(crate) next_wire_raw: u64,
    #[serde(skip)]
    pub(crate) next_group_raw: u64,
}

impl PartialEq for ProjectGraph {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes && self.wires == other.wires && self.groups == other.groups
    }
}

#[inline]
fn alloc_raw<K: Copy + Ord, V>(
    map: &BTreeMap<K, V>,
    watermark: &mut u64,
    to_u64: fn(K) -> u64,
) -> u64 {
    let floor = map.last_key_value().map_or(0, |(k, _)| to_u64(*k));
    *watermark = (*watermark)
        .max(floor)
        .checked_add(1)
        .expect("graph ID watermark overflow");
    *watermark
}

impl ProjectGraph {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub const fn nodes(&self) -> &BTreeMap<NodeId, Node> {
        &self.nodes
    }

    #[inline]
    pub const fn wires(&self) -> &BTreeMap<WireId, SmartWire> {
        &self.wires
    }

    #[inline]
    pub const fn groups(&self) -> &BTreeMap<GroupId, Group> {
        &self.groups
    }

    #[inline]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    #[inline]
    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(&id)
    }

    #[inline]
    pub fn wire(&self, id: WireId) -> Option<&SmartWire> {
        self.wires.get(&id)
    }

    #[inline]
    pub fn wire_mut(&mut self, id: WireId) -> Option<&mut SmartWire> {
        self.wires.get_mut(&id)
    }

    #[inline]
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(&id)
    }

    #[inline]
    pub fn group_mut(&mut self, id: GroupId) -> Option<&mut Group> {
        self.groups.get_mut(&id)
    }

    pub fn master_bus_id(&self) -> Option<NodeId> {
        self.nodes.iter().find_map(|(&id, node)| match &node.body {
            NodeBody::Bus(b) if b.role == BusRole::Master => Some(id),
            _ => None,
        })
    }

    /// Resolve a semantic [`ParamKey`] (`slug`, case/separator-insensitive) into its authoritative [`ParamTarget`].
    pub fn resolve_param_key(&self, key: &ParamKey) -> Option<ParamTarget> {
        match key {
            ParamKey::Node { node, slug } => {
                let needle = normalize_choice_token(slug);
                let n = self.nodes.get(node)?;
                n.body
                    .param_specs()
                    .iter()
                    .find(|spec| spec.slug() == needle)
                    .map(|spec| ParamTarget::node(*node, spec.id))
            }
            ParamKey::Wire { wire, slug } => {
                let needle = normalize_choice_token(slug);
                let w = self.wires.get(wire)?;
                w.param_specs()
                    .iter()
                    .find(|spec| spec.slug() == needle)
                    .map(|spec| ParamTarget::wire(*wire, spec.id))
            }
        }
    }

    /// Derive the semantic [`ParamKey`] for an existing [`ParamTarget`].
    pub fn param_key_for_target(&self, target: ParamTarget) -> Option<ParamKey> {
        match target {
            ParamTarget::Node { node, param } => {
                let spec = self.nodes.get(&node)?.body.param_spec(param)?;
                Some(ParamKey::Node {
                    node,
                    slug: spec.slug(),
                })
            }
            ParamTarget::Wire { wire, param } => {
                let spec = self.wires.get(&wire)?.param_spec(param)?;
                Some(ParamKey::Wire {
                    wire,
                    slug: spec.slug(),
                })
            }
        }
    }

    /// Format a normalized `[0.0, 1.0]` parameter value for `target` in its native physical unit.
    pub fn format_param_native(&self, target: ParamTarget, norm: f32) -> Option<String> {
        let spec = match target {
            ParamTarget::Node { node, param } => self.nodes.get(&node)?.body.param_spec(param)?,
            ParamTarget::Wire { wire, param } => self.wires.get(&wire)?.param_spec(param)?,
        };
        Some(spec.format(norm))
    }

    /// Monotonically advance internal ID watermarks from another snapshot (e.g. across undo/redo)
    /// so deleted or undone IDs are never recycled.
    pub fn bump_watermarks_from(&mut self, other: &Self) {
        let max_n = other.nodes.last_key_value().map_or(0, |(k, _)| k.get());
        let max_w = other.wires.last_key_value().map_or(0, |(k, _)| k.get());
        let max_g = other.groups.last_key_value().map_or(0, |(k, _)| k.get());
        self.next_node_raw = self.next_node_raw.max(other.next_node_raw).max(max_n);
        self.next_wire_raw = self.next_wire_raw.max(other.next_wire_raw).max(max_w);
        self.next_group_raw = self.next_group_raw.max(other.next_group_raw).max(max_g);
    }

    pub fn alloc_node_id(&mut self) -> NodeId {
        NodeId::new(alloc_raw(&self.nodes, &mut self.next_node_raw, NodeId::get)).expect("nonzero")
    }

    pub fn alloc_wire_id(&mut self) -> WireId {
        WireId::new(alloc_raw(&self.wires, &mut self.next_wire_raw, WireId::get)).expect("nonzero")
    }

    pub fn alloc_group_id(&mut self) -> GroupId {
        GroupId::new(alloc_raw(
            &self.groups,
            &mut self.next_group_raw,
            GroupId::get,
        ))
        .expect("nonzero")
    }
}
