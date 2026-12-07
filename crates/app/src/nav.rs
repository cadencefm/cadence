//! Navigation state (`NavState`), per-frame timeline & bound-node cache (`ViewCache`),
//! logical layout geometry (`LayoutRect`), and shared graph domain/member helpers.

use crate::keys::CompassDir;
use crate::score_walk::{collect_section_bound_nodes, walk_score_with_live, ScoreTimeline};
use cadence_core::graph::{
    BusRole, ClusterEndpoint, GroupId, GroupScope, NodeBody, NodeId, ParamId, ParamTarget, Project,
    ProjectGraph, SignalKind,
};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

/// Axis-aligned rectangle in logical canvas/world coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LayoutRect {
    #[inline]
    pub const fn right(self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub const fn bottom(self) -> f32 {
        self.y + self.h
    }

    #[inline]
    pub const fn center(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    #[inline]
    pub const fn port_anchor(self, side: CompassDir) -> [f32; 2] {
        match side {
            CompassDir::North => [self.x + self.w * 0.5, self.y],
            CompassDir::South => [self.x + self.w * 0.5, self.y + self.h],
            CompassDir::West => [self.x, self.y + self.h * 0.5],
            CompassDir::East => [self.x + self.w, self.y + self.h * 0.5],
        }
    }

    #[inline]
    pub fn port_anchor_at(self, side: CompassDir, t: f32) -> [f32; 2] {
        let f = t.clamp(0.0, 1.0);
        match side {
            CompassDir::North => [self.x + self.w * f, self.y],
            CompassDir::South => [self.x + self.w * f, self.y + self.h],
            CompassDir::West => [self.x, self.y + self.h * f],
            CompassDir::East => [self.x + self.w, self.y + self.h * f],
        }
    }
}

/// Evenly stagger `count` port attachment points along `[0.18, 0.82]` of a card edge.
#[inline]
pub fn staggered_port_fraction(index: usize, count: usize) -> f32 {
    if count <= 1 {
        0.5
    } else {
        0.18 + 0.64 * (index.min(count - 1) as f32 / (count - 1) as f32)
    }
}

/// Primary visual signal domain of a [`NodeBody`].
pub const fn body_domain(body: &NodeBody) -> SignalKind {
    match body {
        NodeBody::Section(_) => SignalKind::Score,
        NodeBody::Notes(_)
        | NodeBody::Euclidean(_)
        | NodeBody::Transform(_)
        | NodeBody::Variation(_)
        | NodeBody::Split(_) => SignalKind::Events,
        NodeBody::Curve(_) | NodeBody::Macro(_) | NodeBody::Env(_) | NodeBody::Lfo(_) => {
            SignalKind::Control
        }
        NodeBody::Vco(_)
        | NodeBody::Sampler(_)
        | NodeBody::Noise(_)
        | NodeBody::AudioIn(_)
        | NodeBody::Resonator(_)
        | NodeBody::Filter(_)
        | NodeBody::Drive(_)
        | NodeBody::LoFi(_)
        | NodeBody::Vca(_)
        | NodeBody::Eq(_)
        | NodeBody::Compressor(_)
        | NodeBody::Chorus(_)
        | NodeBody::Delay(_)
        | NodeBody::Reverb(_)
        | NodeBody::Limiter(_)
        | NodeBody::Bus(_) => SignalKind::Audio,
    }
}

/// Canonical display rank across all 26 [`NodeBody`] kinds (and [`BusRole`]s).
pub const fn body_kind_rank(body: &NodeBody) -> u8 {
    match body {
        NodeBody::Section(_) => 1,
        NodeBody::Notes(_) => 2,
        NodeBody::Euclidean(_) => 3,
        NodeBody::Transform(_) => 4,
        NodeBody::Variation(_) => 5,
        NodeBody::Split(_) => 6,
        NodeBody::Macro(_) => 7,
        NodeBody::Curve(_) => 8,
        NodeBody::Lfo(_) => 9,
        NodeBody::Env(_) => 10,
        NodeBody::Vco(_) => 11,
        NodeBody::Sampler(_) => 12,
        NodeBody::Noise(_) => 13,
        NodeBody::AudioIn(_) => 14,
        NodeBody::Resonator(_) => 15,
        NodeBody::Filter(_) => 16,
        NodeBody::Drive(_) => 17,
        NodeBody::LoFi(_) => 18,
        NodeBody::Vca(_) => 19,
        NodeBody::Eq(_) => 20,
        NodeBody::Compressor(_) => 21,
        NodeBody::Chorus(_) => 22,
        NodeBody::Delay(_) => 23,
        NodeBody::Reverb(_) => 24,
        NodeBody::Limiter(_) => 25,
        NodeBody::Bus(b) => match b.role {
            BusRole::Group => 26,
            BusRole::Return => 27,
            BusRole::Master => 28,
        },
    }
}

fn voice_group_member_rank(body: &NodeBody) -> u8 {
    match body {
        NodeBody::Vco(_) => 1,
        NodeBody::Sampler(_) => 2,
        NodeBody::Resonator(_) => 3,
        NodeBody::Noise(_) => 4,
        NodeBody::AudioIn(_) => 5,
        NodeBody::Filter(_) => 6,
        NodeBody::Drive(_) => 7,
        NodeBody::LoFi(_) => 8,
        NodeBody::Vca(_) => 9,
        other => 10 + body_kind_rank(other),
    }
}

/// Select the primary representative member [`NodeId`] inside `group_id`.
pub fn primary_group_member(graph: &ProjectGraph, group_id: GroupId) -> Option<NodeId> {
    let group = graph.group(group_id)?;
    let is_voice_group = matches!(group.scope, GroupScope::Poly { .. });
    group.members.iter().copied().min_by_key(|&nid| {
        graph.node(nid).map_or((99, nid), |n| {
            let rank = if is_voice_group {
                voice_group_member_rank(&n.body)
            } else {
                body_kind_rank(&n.body)
            };
            (rank, nid)
        })
    })
}

/// Visual signal domain of a [`ClusterEndpoint`] (`Node` or `FoldedGroup`).
pub fn endpoint_domain(graph: &ProjectGraph, ep: ClusterEndpoint) -> SignalKind {
    match ep {
        ClusterEndpoint::Node(nid) => graph
            .node(nid)
            .map_or(SignalKind::Audio, |n| body_domain(&n.body)),
        ClusterEndpoint::FoldedGroup(gid) => match graph.group(gid).map(|g| &g.scope) {
            Some(GroupScope::Poly { .. }) => SignalKind::Audio,
            Some(GroupScope::Visual) => primary_group_member(graph, gid)
                .and_then(|nid| graph.node(nid))
                .map_or(SignalKind::Audio, |n| body_domain(&n.body)),
            None => SignalKind::Audio,
        },
    }
}

/// Return all `Bus` nodes in `project` ordered by role (`Group`, `Return`, `Master`) then `NodeId`.
pub fn ordered_buses(project: &Project) -> Vec<NodeId> {
    let mut buses: Vec<(u8, NodeId)> = project
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| match &n.body {
            NodeBody::Bus(b) => {
                let rank = match b.role {
                    BusRole::Group => 0,
                    BusRole::Return => 1,
                    BusRole::Master => 2,
                };
                Some((rank, nid))
            }
            _ => None,
        })
        .collect();
    buses.sort_by_key(|&(rank, nid)| (rank, nid));
    buses.into_iter().map(|(_, nid)| nid).collect()
}

/// Return all `Macro` nodes in `project` in ascending `NodeId` order.
pub fn ordered_macros(project: &Project) -> Vec<NodeId> {
    project
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| matches!(n.body, NodeBody::Macro(_)).then_some(nid))
        .collect()
}

#[derive(Default)]
struct ViewCacheInner {
    timeline: Option<((u64, u64), Arc<ScoreTimeline>)>,
    bound_nodes: Option<(u64, Arc<BTreeSet<NodeId>>)>,
}

/// Interior-mutable 60 Hz cache for [`ScoreTimeline`] and section-bound node sets.
#[derive(Default)]
pub(crate) struct ViewCache {
    inner: RefCell<ViewCacheInner>,
}

impl Clone for ViewCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl fmt::Debug for ViewCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewCache").finish_non_exhaustive()
    }
}

fn project_fingerprint(project: &Project, revision: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |acc: &mut u64, v: u64| {
        *acc ^= v;
        *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(&mut h, revision);
    mix(&mut h, project.meta.bpm.to_bits());
    mix(&mut h, u64::from(project.meta.swing.to_bits()));
    mix(&mut h, project.start_section.get());
    mix(&mut h, project.graph.nodes().len() as u64);
    mix(&mut h, project.graph.wires().len() as u64);
    mix(&mut h, project.graph.groups().len() as u64);
    h
}

fn live_values_fingerprint(live_values: &BTreeMap<ParamTarget, f32>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |acc: &mut u64, v: u64| {
        *acc ^= v;
        *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(&mut h, live_values.len() as u64);
    for (target, &val) in live_values {
        match *target {
            ParamTarget::Node { node, param } => {
                mix(&mut h, 1);
                mix(&mut h, node.get());
                mix(&mut h, u64::from(param.0));
            }
            ParamTarget::Wire { wire, param } => {
                mix(&mut h, 2);
                mix(&mut h, wire.get());
                mix(&mut h, u64::from(param.0));
            }
        }
        mix(&mut h, u64::from(val.to_bits()));
    }
    h
}

impl ViewCache {
    pub(crate) fn clear(&self) {
        let mut guard = self.inner.borrow_mut();
        guard.timeline = None;
        guard.bound_nodes = None;
    }

    pub(crate) fn timeline(
        &self,
        project: &Project,
        revision: u64,
        live_values: &BTreeMap<ParamTarget, f32>,
    ) -> Arc<ScoreTimeline> {
        let key = (
            project_fingerprint(project, revision),
            live_values_fingerprint(live_values),
        );
        let mut guard = self.inner.borrow_mut();
        if let Some((k, cached)) = &guard.timeline {
            if *k == key {
                return Arc::clone(cached);
            }
        }
        let tl = Arc::new(walk_score_with_live(project, Some(live_values)));
        guard.timeline = Some((key, Arc::clone(&tl)));
        tl
    }

    pub(crate) fn bound_nodes(&self, project: &Project, revision: u64) -> Arc<BTreeSet<NodeId>> {
        let key = project_fingerprint(project, revision);
        let mut guard = self.inner.borrow_mut();
        if let Some((k, cached)) = &guard.bound_nodes {
            if *k == key {
                return Arc::clone(cached);
            }
        }
        let bound = Arc::new(collect_section_bound_nodes(&project.graph));
        guard.bound_nodes = Some((key, Arc::clone(&bound)));
        bound
    }
}

/// Active focus, center Hero, active section, navigation history, and view cache.
#[derive(Clone, Debug)]
pub struct NavState {
    pub center_id: NodeId,
    pub focus: ClusterEndpoint,
    pub active_section: NodeId,
    pub history: Vec<NodeId>,
    pub pending_attach: bool,
    pub last_sculpted_param: Option<(NodeId, ParamId)>,
    pub(crate) view_cache: ViewCache,
}

impl NavState {
    pub fn new(start_section: NodeId) -> Self {
        Self {
            center_id: start_section,
            focus: ClusterEndpoint::Node(start_section),
            active_section: start_section,
            history: Vec::new(),
            pending_attach: false,
            last_sculpted_param: None,
            view_cache: ViewCache::default(),
        }
    }

    pub fn sanitize(&mut self, project: &Project) {
        if project.graph.node(self.active_section).is_none() {
            self.active_section = project.start_section;
        }
        if project.graph.node(self.center_id).is_none() {
            self.center_id = self.active_section;
        }
        self.history.retain(|&id| project.graph.node(id).is_some());
        if let Some((nid, pid)) = self.last_sculpted_param {
            if project
                .graph
                .node(nid)
                .and_then(|n| n.body.param_spec(pid))
                .is_none()
            {
                self.last_sculpted_param = None;
            }
        }
        let focus_valid = match self.focus {
            ClusterEndpoint::Node(id) => project.graph.node(id).is_some(),
            ClusterEndpoint::FoldedGroup(gid) => project
                .graph
                .group(gid)
                .is_some_and(|g| g.folded || g.members.contains(&self.center_id)),
        };
        if !focus_valid {
            self.focus = ClusterEndpoint::Node(self.center_id);
        }
    }

    pub fn commit_node(&mut self, node_id: NodeId, project: &Project) {
        if self.center_id != node_id
            && project.graph.node(self.center_id).is_some()
            && self.history.last().copied() != Some(self.center_id)
        {
            self.history.push(self.center_id);
            if self.history.len() > 64 {
                self.history.remove(0);
            }
        }
        self.center_id = node_id;
        self.focus = ClusterEndpoint::Node(node_id);
        if matches!(
            project.graph.node(node_id).map(|n| &n.body),
            Some(NodeBody::Section(_))
        ) {
            self.active_section = node_id;
        }
    }

    pub fn pop_history(&mut self, project: &Project) -> Option<NodeId> {
        while let Some(prev) = self.history.pop() {
            if project.graph.node(prev).is_some() {
                self.center_id = prev;
                self.focus = ClusterEndpoint::Node(prev);
                if matches!(
                    project.graph.node(prev).map(|n| &n.body),
                    Some(NodeBody::Section(_))
                ) {
                    self.active_section = prev;
                }
                return Some(prev);
            }
        }
        None
    }
}
