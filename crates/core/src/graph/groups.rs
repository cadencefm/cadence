//! Transparent [`Group`] containers strictly scoped to two orthogonal roles (`Visual`, `Poly`),
//! curated group `macro_pins`, and folded-cluster endpoint proxying.

use crate::dsp::gain::MAX_CHANNEL_GAIN;
use crate::graph::ids::{GroupId, NodeId, ParamId, SafeTag};
use crate::graph::ports::{out_port_signal, InPort, OutPort, SignalKind};
use crate::graph::project::ProjectGraph;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_GROUP_MEMBERS: usize = 256;
pub const MAX_ZONE_MEMBERS: usize = crate::rack::MAX_ZONE_MEMBERS;
pub const MAX_MODULES_PER_ZONE: usize = MAX_ZONE_MEMBERS;
pub const MAX_MACRO_PINS: usize = 16;
pub const MAX_POLY_VOICES_PER_GROUP: u8 = 32;
pub const MAX_CHOKE_GROUPS: u8 = crate::rack::MAX_CHOKE_GROUPS;

/// Execution and voice-allocation semantics for a transparent [`Group`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupScope {
    /// Pure transparent visual folding + curated `macro_pins`.
    /// Any non-`Master`, non-`Section` node may belong (including `Split`, `Bus`, `Transform`, `Macro`, `Notes`, DSP).
    Visual,
    /// Polyphonic voice-cloned synthesis slice (`1..=32` voices, legato, portamento glide).
    Poly {
        voices: u8,
        #[serde(default)]
        legato: bool,
        #[serde(default)]
        glide_ms: f32,
    },
}

impl GroupScope {
    pub const fn poly_default() -> Self {
        Self::Poly {
            voices: 8,
            legato: false,
            glide_ms: 0.0,
        }
    }

    #[inline]
    pub const fn max_members(&self) -> usize {
        match self {
            Self::Visual => MAX_GROUP_MEMBERS,
            Self::Poly { .. } => MAX_MODULES_PER_ZONE,
        }
    }

    pub fn validate_members(&self, members: &BTreeSet<NodeId>) -> Result<()> {
        let cap = self.max_members();
        ensure!(
            members.len() <= cap,
            "Group exceeds maximum of {cap} members (got {})",
            members.len()
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Visual => Ok(()),
            Self::Poly {
                voices, glide_ms, ..
            } => {
                ensure!(
                    (1..=MAX_POLY_VOICES_PER_GROUP).contains(voices),
                    "Poly group voices must be 1..={MAX_POLY_VOICES_PER_GROUP}, got {voices}"
                );
                ensure!(
                    glide_ms.is_finite() && (0.0..=2_000.0).contains(glide_ms),
                    "Poly group glide_ms must be finite and within 0.0..=2000.0"
                );
                Ok(())
            }
        }
    }
}

fn default_group_gain() -> f32 {
    1.0
}

/// Semantic role of an encapsulated [`Group`] container in the graph and Starfield.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    /// General-purpose transparent visual grouping.
    #[default]
    Visual,
    /// Encapsulated playable synthesizer/sampler voice (per-voice poly modules + post-sum FX).
    Voice,
    /// Encapsulated multi-pad percussion or split kit rig.
    Kit,
    /// Encapsulated audio effect rack chain.
    FxChain,
}

/// Lightweight mixer output channel stage owned by an encapsulated [`Group`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupOutputStage {
    #[serde(default = "default_group_gain")]
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
}

impl Default for GroupOutputStage {
    #[inline]
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            muted: false,
            solo: false,
        }
    }
}

impl GroupOutputStage {
    #[inline]
    pub fn is_default(&self) -> bool {
        (self.gain - 1.0).abs() <= 1e-6 && self.pan == 0.0 && !self.muted && !self.solo
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.gain.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&self.gain),
            "Group output gain must be finite and within 0.0..={MAX_CHANNEL_GAIN}, got {}",
            self.gain
        );
        ensure!(
            self.pan.is_finite() && (-1.0..=1.0).contains(&self.pan),
            "Group output pan must be finite and within -1.0..=1.0, got {}",
            self.pan
        );
        Ok(())
    }
}

/// Typed boundary interface ports exposed by a [`Group`] to the surrounding graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupBoundaryPorts {
    pub inputs: Vec<(NodeId, InPort, SignalKind)>,
    pub outputs: Vec<(NodeId, OutPort, SignalKind)>,
}

/// Transparent node grouping container (never hides member `NodeId`s from external `SmartWire`s).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub scope: GroupScope,
    #[serde(default)]
    pub kind: GroupKind,
    #[serde(default)]
    pub members: BTreeSet<NodeId>,
    #[serde(default)]
    pub folded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macro_pins: Vec<(SafeTag, String, NodeId, ParamId)>,
    #[serde(default, skip_serializing_if = "GroupOutputStage::is_default")]
    pub output: GroupOutputStage,
}

impl Group {
    pub fn new(
        id: GroupId,
        name: impl Into<String>,
        scope: GroupScope,
        members: BTreeSet<NodeId>,
    ) -> Self {
        let kind = match scope {
            GroupScope::Poly { .. } => GroupKind::Voice,
            GroupScope::Visual => GroupKind::Visual,
        };
        Self {
            id,
            name: name.into(),
            scope,
            kind,
            members,
            folded: false,
            macro_pins: Vec::new(),
            output: GroupOutputStage::default(),
        }
    }

    /// Derive typed boundary inputs and outputs crossing this group's perimeter in `graph`.
    pub fn boundary_ports(&self, graph: &ProjectGraph) -> GroupBoundaryPorts {
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut seen_in = BTreeSet::new();
        let mut seen_out = BTreeSet::new();
        for w in graph.wires().values() {
            if w.muted {
                continue;
            }
            let from_in = self.members.contains(&w.from.0);
            let to_in = self.members.contains(&w.to.0);
            let Some(sig) = graph
                .node(w.from.0)
                .and_then(|n| out_port_signal(&n.body, w.from.1))
            else {
                continue;
            };
            if !from_in && to_in && seen_in.insert((w.to.0, w.to.1, sig)) {
                inputs.push((w.to.0, w.to.1, sig));
            } else if from_in && !to_in && seen_out.insert((w.from.0, w.from.1, sig)) {
                outputs.push((w.from.0, w.from.1, sig));
            }
        }
        GroupBoundaryPorts { inputs, outputs }
    }
}

/// Visual card endpoint resolved by [`effective_cluster_node`] when projecting folded groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClusterEndpoint {
    Node(NodeId),
    FoldedGroup(GroupId),
}

impl ClusterEndpoint {
    #[inline]
    pub const fn as_node(self) -> Option<NodeId> {
        match self {
            Self::Node(id) => Some(id),
            Self::FoldedGroup(_) => None,
        }
    }

    #[inline]
    pub const fn as_group(self) -> Option<GroupId> {
        match self {
            Self::FoldedGroup(id) => Some(id),
            Self::Node(_) => None,
        }
    }
}

/// Resolve the visible cluster card endpoint for `node_id` relative to `center_id`.
///
/// When `node_id` belongs to a folded [`Group`] (`group.folded == true`) and `center_id` is
/// not itself inside that same group, member endpoints proxy visually to
/// [`ClusterEndpoint::FoldedGroup`] while leaving all underlying [`crate::graph::SmartWire`]
/// IDs and audio semantics untouched.
pub fn effective_cluster_node(
    graph: &ProjectGraph,
    node_id: NodeId,
    center_id: Option<NodeId>,
) -> ClusterEndpoint {
    let Some(node) = graph.node(node_id) else {
        return ClusterEndpoint::Node(node_id);
    };
    let Some(gid) = node.group else {
        return ClusterEndpoint::Node(node_id);
    };
    let Some(group) = graph.group(gid) else {
        return ClusterEndpoint::Node(node_id);
    };
    if !group.folded {
        return ClusterEndpoint::Node(node_id);
    }
    let center_group = center_id
        .and_then(|cid| graph.node(cid))
        .and_then(|cn| cn.group);
    if center_group == Some(gid) {
        ClusterEndpoint::Node(node_id)
    } else {
        ClusterEndpoint::FoldedGroup(gid)
    }
}
