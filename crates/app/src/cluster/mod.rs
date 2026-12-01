//! Compass Cluster layout model (`SolvedCluster`) and roam-safe navigation (`NavState`).

pub mod solver;

pub use solver::{body_domain, body_kind_rank, endpoint_domain, ClusterSolver};

use crate::keys::CompassDir;
use cadence_core::graph::{
    ClusterEndpoint, NodeBody, NodeId, ParamId, PortCoercion, Project, SignalKind, WireId,
};
use serde::{Deserialize, Serialize};

pub const CLUSTER_CANVAS_W: f32 = 1280.0;
pub const CLUSTER_CANVAS_H: f32 = 720.0;
pub const CARD_W: f32 = 220.0;
pub const CARD_H: f32 = 84.0;
pub const CARD_GAP: f32 = 20.0;

/// Active keyboard focus pane when a Leaf Drawer is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusPane {
    #[default]
    Cluster,
    Drawer,
}

/// Axis-aligned rectangle in logical cluster canvas coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LayoutRect {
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
}

/// Solved card entry in a Compass Cluster sector.
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedCard {
    pub endpoint: ClusterEndpoint,
    pub sector: Option<CompassDir>,
    pub rect: LayoutRect,
    pub domain: SignalKind,
    pub is_active_context: bool,
}

/// Coalesced Bezier wire bundle between the Hub and a sector neighbor card.
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedWire {
    pub wire_ids: Vec<WireId>,
    pub primary_wire: WireId,
    pub from: ClusterEndpoint,
    pub to: ClusterEndpoint,
    pub sector: CompassDir,
    pub domain: SignalKind,
    pub coercion: Option<PortCoercion>,
    pub p0: [f32; 2],
    pub ctrl1: [f32; 2],
    pub ctrl2: [f32; 2],
    pub p3: [f32; 2],
    pub midpoint: [f32; 2],
    pub corridor_px: f32,
    pub summary: Option<String>,
    pub muted: bool,
}

/// Ghost attachment slot rendered around the Hub in each compass sector (`a` + `h/j/k/l`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolvedGhostSlot {
    pub dir: CompassDir,
    pub rect: LayoutRect,
    pub label: &'static str,
}

/// Complete deterministic Compass Cluster layout for `(center_id, active_section)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedCluster {
    pub center_id: NodeId,
    pub active_section: NodeId,
    pub hub: SolvedCard,
    pub north: Vec<SolvedCard>,
    pub west: Vec<SolvedCard>,
    pub east: Vec<SolvedCard>,
    pub south: Vec<SolvedCard>,
    pub wires: Vec<SolvedWire>,
    pub ghosts: [SolvedGhostSlot; 4],
}

impl SolvedCluster {
    pub fn sector_cards(&self, dir: CompassDir) -> &[SolvedCard] {
        match dir {
            CompassDir::North => &self.north,
            CompassDir::West => &self.west,
            CompassDir::East => &self.east,
            CompassDir::South => &self.south,
        }
    }

    pub fn locate(&self, endpoint: ClusterEndpoint) -> Option<(Option<CompassDir>, usize)> {
        if self.hub.endpoint == endpoint {
            return Some((None, 0));
        }
        for dir in CompassDir::ALL {
            if let Some(idx) = self
                .sector_cards(dir)
                .iter()
                .position(|c| c.endpoint == endpoint)
            {
                return Some((Some(dir), idx));
            }
        }
        None
    }

    pub fn all_cards(&self) -> Vec<&SolvedCard> {
        let mut out = Vec::with_capacity(
            1 + self.north.len() + self.west.len() + self.east.len() + self.south.len(),
        );
        out.push(&self.hub);
        out.extend(&self.north);
        out.extend(&self.west);
        out.extend(&self.east);
        out.extend(&self.south);
        out
    }

    pub fn wire_for_neighbor(&self, neighbor: ClusterEndpoint) -> Option<&SolvedWire> {
        self.wires
            .iter()
            .find(|w| w.from == neighbor || w.to == neighbor)
    }
}

/// Navigation state for the Cluster Workspace.
#[derive(Clone, Debug)]
pub struct NavState {
    pub center_id: NodeId,
    pub focus: ClusterEndpoint,
    pub active_section: NodeId,
    pub history: Vec<NodeId>,
    pub focus_pane: FocusPane,
    pub pending_attach: bool,
    pub last_sculpted_param: Option<(NodeId, ParamId)>,
}

impl NavState {
    pub fn new(start_section: NodeId) -> Self {
        Self {
            center_id: start_section,
            focus: ClusterEndpoint::Node(start_section),
            active_section: start_section,
            history: Vec::new(),
            focus_pane: FocusPane::Cluster,
            pending_attach: false,
            last_sculpted_param: None,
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

    /// Roam `focus` across the frozen [`SolvedCluster`] without mutating `center_id` or `active_section`.
    pub fn roam(&mut self, dir: CompassDir, cluster: &SolvedCluster) -> bool {
        let Some((cur_sector, idx)) = cluster.locate(self.focus) else {
            self.focus = cluster.hub.endpoint;
            return true;
        };

        let next = match cur_sector {
            None => cluster.sector_cards(dir).first().map(|c| c.endpoint),
            Some(CompassDir::North) => match dir {
                CompassDir::West if idx > 0 => Some(cluster.north[idx - 1].endpoint),
                CompassDir::East if idx + 1 < cluster.north.len() => {
                    Some(cluster.north[idx + 1].endpoint)
                }
                CompassDir::South => Some(cluster.hub.endpoint),
                _ => None,
            },
            Some(CompassDir::South) => match dir {
                CompassDir::West if idx > 0 => Some(cluster.south[idx - 1].endpoint),
                CompassDir::East if idx + 1 < cluster.south.len() => {
                    Some(cluster.south[idx + 1].endpoint)
                }
                CompassDir::North => Some(cluster.hub.endpoint),
                _ => None,
            },
            Some(CompassDir::West) => match dir {
                CompassDir::North if idx > 0 => Some(cluster.west[idx - 1].endpoint),
                CompassDir::South if idx + 1 < cluster.west.len() => {
                    Some(cluster.west[idx + 1].endpoint)
                }
                CompassDir::East => Some(cluster.hub.endpoint),
                _ => None,
            },
            Some(CompassDir::East) => match dir {
                CompassDir::North if idx > 0 => Some(cluster.east[idx - 1].endpoint),
                CompassDir::South if idx + 1 < cluster.east.len() => {
                    Some(cluster.east[idx + 1].endpoint)
                }
                CompassDir::West => Some(cluster.hub.endpoint),
                _ => None,
            },
        };

        if let Some(ep) = next {
            self.focus = ep;
            true
        } else {
            false
        }
    }

    pub fn commit_node(&mut self, node_id: NodeId, project: &Project) -> bool {
        let Some(node) = project.graph.node(node_id) else {
            return false;
        };
        if self.center_id != node_id {
            if self.history.last().copied() != Some(self.center_id) {
                if self.history.len() >= 64 {
                    self.history.remove(0);
                }
                self.history.push(self.center_id);
            }
            self.center_id = node_id;
        }
        if matches!(node.body, NodeBody::Section(_)) {
            self.active_section = node_id;
        }
        self.focus = ClusterEndpoint::Node(node_id);
        self.pending_attach = false;
        true
    }

    pub fn pop_history(&mut self, project: &Project) -> bool {
        while let Some(prev) = self.history.pop() {
            if let Some(node) = project.graph.node(prev) {
                self.center_id = prev;
                if matches!(node.body, NodeBody::Section(_)) {
                    self.active_section = prev;
                }
                self.focus = ClusterEndpoint::Node(prev);
                self.pending_attach = false;
                return true;
            }
        }
        false
    }
}
