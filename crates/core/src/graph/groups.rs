//! Transparent [`Group`] containers strictly scoped to two orthogonal roles (`Visual`, `Poly`),
//! curated group `macro_pins`, and folded-cluster endpoint proxying.

use crate::graph::ids::{GroupId, NodeId, ParamId, SafeTag};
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

/// Transparent node grouping container (never hides member `NodeId`s from external `SmartWire`s).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub scope: GroupScope,
    #[serde(default)]
    pub members: BTreeSet<NodeId>,
    #[serde(default)]
    pub folded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macro_pins: Vec<(SafeTag, String, NodeId, ParamId)>,
}

impl Group {
    pub fn new(
        id: GroupId,
        name: impl Into<String>,
        scope: GroupScope,
        members: BTreeSet<NodeId>,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            scope,
            members,
            folded: false,
            macro_pins: Vec::new(),
        }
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
