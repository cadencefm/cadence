//! Derived Stationary 4-Quadrant Causal Starfield (`solve_starfield`),
//! two-stage `focus_id` vs `center_id` camera state (`StarfieldState`),
//! orthogonal `WorkspaceMode::{Map, Lens}` with `lens_stack` exact restore,
//! Arrangement Ribbon cross-illumination, and Corner Moon Auto-Follow/Tonnetz logic.

pub mod ribbon_moons;
pub mod solver;

pub use ribbon_moons::{
    apply_tonnetz_flip_to_state, compute_moon_ghost_flags, format_pass_superscript,
    resolve_downstream_voice_chain, resolve_ribbon_illuminated_nodes, DownstreamVoiceChain,
};
pub use solver::{
    classify_causal_rank, solve_starfield, solve_starfield_with_timeline, CausalRank,
    StarfieldBounds, StarfieldLayout, StarfieldNode, StarfieldWire, WireRouteKind,
    BROADCAST_COLLAPSE_MIN_RANK_SPAN, BROADCAST_COLLAPSE_NODE_THRESHOLD, HERO_BREATH_X_PX,
    HERO_BREATH_Y_PX, HERO_WIRE_CORRIDOR_MIN_PX,
};

use crate::lens::LensKind;
use cadence_core::graph::{ClusterEndpoint, Group, GroupId, NodeId, ParamTarget, Project, WireId};
use cadence_core::music::{Triad, TriadQuality};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Minimum continuous Starfield camera zoom factor (`0.35×`).
pub const CAM_ZOOM_MIN: f32 = 0.35;
/// Maximum continuous Starfield camera zoom factor (`2.20×`).
pub const CAM_ZOOM_MAX: f32 = 2.20;
/// Default working Starfield camera zoom factor (`1.00×`).
pub const CAM_ZOOM_DEFAULT: f32 = 1.00;
/// Geometric zoom multiplier for `-` / `=` step zoom (`×1.18` / `÷1.18`).
pub const CAM_ZOOM_STEP_FACTOR: f32 = 1.18;
/// Logical padding around graph bounds when computing Fit zoom (`0` / `g 0`).
pub const CAM_FIT_PADDING_PX: f32 = 64.0;
/// Canonical logical viewport width used for headless layout & Fit calculations.
pub const STARFIELD_VIEWPORT_W: f32 = 1280.0;
/// Canonical logical viewport height used for headless layout & Fit calculations.
pub const STARFIELD_VIEWPORT_H: f32 = 720.0;
/// Maximum retained `lens_stack` nesting depth.
pub const MAX_LENS_STACK_DEPTH: usize = 32;
/// Alpha applied to Corner Moons when auto-ghosted under `focus_id` in `Map` mode.
pub const CORNER_MOON_GHOST_ALPHA: f32 = 0.14;
/// Normal resting alpha for Corner Moons.
pub const CORNER_MOON_REST_ALPHA: f32 = 1.00;
/// Tucked Corner Moon scale factor while inside `WorkspaceMode::Lens`.
pub const CORNER_MOON_TUCKED_SCALE: f32 = 0.75;
/// Resting Corner Moon scale factor in `WorkspaceMode::Map`.
pub const CORNER_MOON_FULL_SCALE: f32 = 1.00;
/// Logical corner moon bounding square size in pixels (`Map` resting size).
pub const CORNER_MOON_FOOTPRINT_PX: f32 = 148.0;
/// Height of each domain-colored rig density sliver inside the Arrangement Ribbon (`2 px`).
pub const RIBBON_SLIVER_HEIGHT_PX: f32 = 2.0;
/// Default MIDI octave used by the TR Harmony/Tonnetz moon (`C4 = 60`).
pub const DEFAULT_TONNETZ_OCTAVE: i8 = 4;

/// Strictly orthogonal primary workspace presentation mode (`Map` vs `Lens`).
///
/// Continuous camera zoom (`cam_zoom`) never implicitly flips between `Map` and `Lens`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    #[default]
    Map,
    Lens,
}

impl WorkspaceMode {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Map => "MAP",
            Self::Lens => "LENS",
        }
    }
}

/// Three non-redundant viewport Corner Moons (`Alt+1..3` / `Tab`):
/// - `TR` (`TopRight`): Live Harmony, Scale & Neo-Riemannian Tonnetz (`P`/`L`/`R`)
/// - `BL` (`BottomLeft`): Contextual Downstream Auto-Follow & Voice Pins
/// - `BR` (`BottomRight`): Performance Macros & User Pins
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoonCorner {
    TopRight,
    BottomLeft,
    BottomRight,
}

impl MoonCorner {
    pub const ALL: [Self; 3] = [Self::TopRight, Self::BottomLeft, Self::BottomRight];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::TopRight => 0,
            Self::BottomLeft => 1,
            Self::BottomRight => 2,
        }
    }

    #[inline]
    pub const fn from_index(index: u8) -> Self {
        match index {
            0 => Self::TopRight,
            1 => Self::BottomLeft,
            _ => Self::BottomRight,
        }
    }

    #[inline]
    pub const fn from_alt_digit(digit: char) -> Option<Self> {
        match digit {
            '1' => Some(Self::TopRight),
            '2' => Some(Self::BottomLeft),
            '3' => Some(Self::BottomRight),
            _ => None,
        }
    }

    #[inline]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::TopRight => "TR",
            Self::BottomLeft => "BL",
            Self::BottomRight => "BR",
        }
    }

    #[inline]
    pub const fn title(self) -> &'static str {
        match self {
            Self::TopRight => "Harmony & Tonnetz",
            Self::BottomLeft => "Downstream & Pins",
            Self::BottomRight => "Macros & Pins",
        }
    }
}

/// Active lightweight Inline Event Provenance inspection state (`Catch ⇧C`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvenanceState {
    pub node_id: NodeId,
    /// `true` when auditioning/comparing the Root Input (`A`); `false` for Evaluated Output (`B`).
    pub compare_root_a: bool,
}

/// Snapshot pushed onto `StarfieldState.lens_stack` on every Lens dive so `Backspace` / `Esc`
/// restores exact camera zoom, pan, center Hero, and focus cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensFrame {
    pub node_id: NodeId,
    pub lens_kind: LensKind,
    pub cam_zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub center_id: NodeId,
    pub focus_id: ClusterEndpoint,
}

/// Headless camera, mode, `lens_stack`, Ribbon, Corner Moon, and ephemeral fold-peek state.
#[derive(Clone, Debug)]
pub struct StarfieldState {
    pub mode: WorkspaceMode,
    pub center_id: NodeId,
    pub focus_id: ClusterEndpoint,
    pub cam_zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub lens_stack: Vec<LensFrame>,
    pub forward_stack: Vec<LensFrame>,
    pub show_ribbon: bool,
    pub hovered_ribbon_span: Option<usize>,
    pub hovered_wire: Option<WireId>,
    pub focused_moon: Option<MoonCorner>,
    pub moon_item_index: [usize; 3],
    /// Ephemeral fold peeks during browsing; never mutates `Document::dirty()` or Undo.
    pub ephemeral_unfolded_groups: BTreeSet<GroupId>,
    /// User-pinned parameters surfaced on the BL/BR Corner Moons (`z`).
    pub pinned_params: Vec<ParamTarget>,
    /// Active consonant triad manipulated by direct `P`/`L`/`R` Neo-Riemannian flips on TR moon.
    pub tonnetz_triad: Triad,
    /// Active MIDI octave for Tonnetz triad voicing.
    pub tonnetz_octave: i8,
    /// In-graph `Mix Focus [X]` framing `Voice Groups -> Mix & Returns -> Master`.
    pub mix_focus: bool,
    /// Lightweight anchored Inline Event Provenance overlay (`Catch ⇧C`).
    pub provenance: Option<ProvenanceState>,
}

/// Select the canonical boot Hero node (`"Poly Filter"`, falling back to first `Filter`,
/// first `Vco`/`Sampler`, then `start_section`) so `1.00×` boot frames the main constellation
/// while `active_section` stays anchored on `project.start_section`.
pub fn select_boot_hero(project: &Project, start_section: NodeId) -> NodeId {
    if let Some(n) = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Poly Filter")
    {
        return n.id;
    }
    if let Some(n) = project
        .graph
        .nodes()
        .values()
        .find(|n| matches!(n.body, cadence_core::graph::NodeBody::Filter(_)))
    {
        return n.id;
    }
    if let Some(n) = project.graph.nodes().values().find(|n| {
        matches!(
            n.body,
            cadence_core::graph::NodeBody::Vco(_) | cadence_core::graph::NodeBody::Sampler(_)
        )
    }) {
        return n.id;
    }
    if project.graph.node(start_section).is_some() {
        return start_section;
    }
    project
        .graph
        .master_bus_id()
        .or_else(|| project.graph.nodes().keys().next().copied())
        .unwrap_or(start_section)
}

impl StarfieldState {
    pub fn new(start_section: NodeId, project: &Project) -> Self {
        let boot_hero = select_boot_hero(project, start_section);
        let root_pc = project.meta.scale.root_midi % 12;
        let is_minor =
            project.meta.scale.intervals.contains(&3) && !project.meta.scale.intervals.contains(&4);
        let quality = if is_minor {
            TriadQuality::Minor
        } else {
            TriadQuality::Major
        };
        let mut state = Self {
            mode: WorkspaceMode::Map,
            center_id: boot_hero,
            focus_id: ClusterEndpoint::Node(boot_hero),
            cam_zoom: CAM_ZOOM_DEFAULT,
            pan_x: 0.0,
            pan_y: 0.0,
            lens_stack: Vec::new(),
            forward_stack: Vec::new(),
            show_ribbon: true,
            hovered_ribbon_span: None,
            hovered_wire: None,
            focused_moon: None,
            moon_item_index: [0; 3],
            ephemeral_unfolded_groups: BTreeSet::new(),
            pinned_params: Vec::new(),
            tonnetz_triad: Triad::new(root_pc, quality),
            tonnetz_octave: DEFAULT_TONNETZ_OCTAVE,
            mix_focus: false,
            provenance: None,
        };
        let layout = solve_starfield(project, start_section, &state);
        state.center_camera_on(&layout, ClusterEndpoint::Node(boot_hero));
        state
    }

    #[inline]
    pub fn active_lens(&self) -> Option<&LensFrame> {
        if matches!(self.mode, WorkspaceMode::Lens) {
            self.lens_stack.last()
        } else {
            None
        }
    }

    /// Promote `node_id` to active Living Hero `center_id` while preserving exact `cam_zoom` and pan.
    #[inline]
    pub fn promote_center(&mut self, node_id: NodeId) {
        self.center_id = node_id;
        self.focus_id = ClusterEndpoint::Node(node_id);
    }

    /// Snap stationary roaming cursor `focus_id` back onto active Hero `center_id` (`Esc` in Map).
    #[inline]
    pub fn snap_focus_to_center(&mut self) {
        self.focus_id = ClusterEndpoint::Node(self.center_id);
    }

    /// Step continuous `cam_zoom` in (`delta > 0`) or out (`delta < 0`).
    #[inline]
    pub fn step_zoom(&mut self, delta: i8) {
        if delta > 0 {
            self.zoom_in();
        } else if delta < 0 {
            self.zoom_out();
        }
    }

    #[inline]
    pub fn is_lens_open(&self) -> bool {
        matches!(self.mode, WorkspaceMode::Lens) && !self.lens_stack.is_empty()
    }

    /// True when `group` should render collapsed as a proxy card in the Starfield,
    /// honoring ephemeral browse peeks without dirtying the persisted `Project`.
    #[inline]
    pub fn is_group_folded_in_view(&self, group: &Group) -> bool {
        group.folded && !self.ephemeral_unfolded_groups.contains(&group.id)
    }

    /// Single authoritative SPOT mapping `node_id` to its visible Starfield [`ClusterEndpoint`]
    /// (`ClusterEndpoint::FoldedGroup(gid)` when inside a folded group, else `ClusterEndpoint::Node(node_id)`).
    #[inline]
    pub fn effective_endpoint(
        &self,
        graph: &cadence_core::graph::ProjectGraph,
        node_id: NodeId,
    ) -> ClusterEndpoint {
        if let Some(gid) = graph.node(node_id).and_then(|n| n.group) {
            if let Some(group) = graph.group(gid) {
                if self.is_group_folded_in_view(group) {
                    return ClusterEndpoint::FoldedGroup(gid);
                }
            }
        }
        ClusterEndpoint::Node(node_id)
    }

    /// Single authoritative SPOT reporting whether `node_id` is individually visible (unfolded)
    /// on the Starfield Map (used across solver, wires, Flash, Spawn, and hit-testing).
    #[inline]
    pub fn is_node_visible_in_map(
        &self,
        graph: &cadence_core::graph::ProjectGraph,
        node_id: NodeId,
    ) -> bool {
        graph.node(node_id).is_some()
            && self.effective_endpoint(graph, node_id) == ClusterEndpoint::Node(node_id)
    }

    /// Toggle an ephemeral fold peek for `gid` (never mutates `Project` or `Document::dirty()`).
    pub fn toggle_ephemeral_peek_group(&mut self, gid: GroupId) -> bool {
        if !self.ephemeral_unfolded_groups.remove(&gid) {
            self.ephemeral_unfolded_groups.insert(gid);
            true
        } else {
            false
        }
    }

    pub fn peek_group(&mut self, gid: GroupId) {
        self.ephemeral_unfolded_groups.insert(gid);
    }

    pub fn unpeek_group(&mut self, gid: GroupId) {
        self.ephemeral_unfolded_groups.remove(&gid);
    }

    /// Set continuous `cam_zoom` clamped strictly to `[CAM_ZOOM_MIN, CAM_ZOOM_MAX]`.
    #[inline]
    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() {
            self.cam_zoom = zoom.clamp(CAM_ZOOM_MIN, CAM_ZOOM_MAX);
        }
    }

    #[inline]
    pub fn zoom_in(&mut self) {
        self.set_zoom(self.cam_zoom * CAM_ZOOM_STEP_FACTOR);
    }

    #[inline]
    pub fn zoom_out(&mut self) {
        self.set_zoom(self.cam_zoom / CAM_ZOOM_STEP_FACTOR);
    }

    /// Reset continuous zoom to `1.00×` and center cleanly on `focus_id` (falling back to `center_id`).
    pub fn zoom_one_to_one(&mut self, layout: &StarfieldLayout) {
        self.cam_zoom = CAM_ZOOM_DEFAULT;
        if layout.node_for(self.focus_id).is_some() {
            self.center_camera_on(layout, self.focus_id);
        } else {
            self.center_camera_on(layout, ClusterEndpoint::Node(self.center_id));
        }
    }

    /// Fit the entire solved Starfield layout inside `(viewport_w, viewport_h)` and center pan.
    pub fn zoom_fit(&mut self, layout: &StarfieldLayout, viewport_w: f32, viewport_h: f32) {
        let fit = layout.fit_zoom(viewport_w, viewport_h);
        self.set_zoom(fit);
        let [cx, cy] = layout.bounds.center();
        self.pan_x = cx;
        self.pan_y = cy;
    }

    /// Frame the Starfield camera cleanly over `Voice Groups -> Mix & Returns -> Master` for `Mix Focus [X]`.
    pub fn zoom_fit_mix(&mut self, layout: &StarfieldLayout, viewport_w: f32, viewport_h: f32) {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut count = 0usize;
        for n in &layout.nodes {
            let in_mix = matches!(n.rank, CausalRank::Buses)
                || n.endpoint.as_group().is_some()
                || n.sub_col >= 5;
            if in_mix {
                let r = n.projected_rect();
                min_x = min_x.min(r.x);
                min_y = min_y.min(r.y);
                max_x = max_x.max(r.right());
                max_y = max_y.max(r.bottom());
                count += 1;
            }
        }
        if count == 0 || !min_x.is_finite() {
            self.zoom_fit(layout, viewport_w, viewport_h);
            return;
        }
        let pad = 64.0;
        let w = (max_x - min_x + pad * 2.0).max(1.0);
        let h = (max_y - min_y + pad * 2.0).max(1.0);
        let usable_w = (viewport_w - 140.0).max(200.0);
        let usable_h = (viewport_h - 140.0).max(160.0);
        let fit = (usable_w / w)
            .min(usable_h / h)
            .clamp(CAM_ZOOM_MIN, CAM_ZOOM_DEFAULT);
        self.set_zoom(fit);
        self.pan_x = (min_x + max_x) * 0.5;
        self.pan_y = (min_y + max_y) * 0.5;
    }

    /// Cursor-anchored continuous zoom preserving the world point under `(cursor_x, cursor_y)`.
    pub fn zoom_at_screen_point(
        &mut self,
        factor: f32,
        cursor_x: f32,
        cursor_y: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let old_zoom = self.cam_zoom.clamp(CAM_ZOOM_MIN, CAM_ZOOM_MAX);
        let new_zoom = (old_zoom * factor).clamp(CAM_ZOOM_MIN, CAM_ZOOM_MAX);
        let half_w = viewport_w * 0.5;
        let half_h = viewport_h * 0.5;
        let world_x = self.pan_x + (cursor_x - half_w) / old_zoom;
        let world_y = self.pan_y + (cursor_y - half_h) / old_zoom;
        self.cam_zoom = new_zoom;
        self.pan_x = world_x - (cursor_x - half_w) / new_zoom;
        self.pan_y = world_y - (cursor_y - half_h) / new_zoom;
    }

    /// Translate free Map camera pan (`blocked` externally when in `WorkspaceMode::Lens`).
    #[inline]
    pub fn pan_by(&mut self, dx_world: f32, dy_world: f32) {
        if dx_world.is_finite() {
            self.pan_x += dx_world;
        }
        if dy_world.is_finite() {
            self.pan_y += dy_world;
        }
    }

    /// Center the camera pan on `target` in canonical world coordinates without altering `cam_zoom`.
    pub fn center_camera_on(&mut self, layout: &StarfieldLayout, target: ClusterEndpoint) {
        if let Some(node) = layout.node_for(target) {
            let [cx, cy] = node.canonical_rect().center();
            self.pan_x = cx;
            self.pan_y = cy;
        }
    }

    /// Push the current Map/Lens camera & selection onto `lens_stack` and enter `WorkspaceMode::Lens`.
    pub fn dive_lens(
        &mut self,
        node_id: NodeId,
        lens_kind: LensKind,
        center_id: NodeId,
        focus_id: ClusterEndpoint,
    ) {
        if self.lens_stack.len() >= MAX_LENS_STACK_DEPTH {
            self.lens_stack.remove(0);
        }
        self.lens_stack.push(LensFrame {
            node_id,
            lens_kind,
            cam_zoom: self.cam_zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            center_id,
            focus_id,
        });
        self.forward_stack.clear();
        self.mode = WorkspaceMode::Lens;
        self.center_id = node_id;
        self.focus_id = ClusterEndpoint::Node(node_id);
        self.focused_moon = None;
    }

    /// Pop one `LensFrame` from `lens_stack` and restore exact saved `cam_zoom`, `pan_x`, `pan_y`,
    /// `center_id`, and `focus_id`. Returns to `WorkspaceMode::Map` when the stack becomes empty.
    pub fn pop_lens(&mut self) -> Option<LensFrame> {
        let frame = self.lens_stack.pop()?;
        self.cam_zoom = frame.cam_zoom;
        self.pan_x = frame.pan_x;
        self.pan_y = frame.pan_y;
        self.center_id = frame.center_id;
        self.focus_id = frame.focus_id;
        self.forward_stack.push(frame);
        if self.lens_stack.is_empty() {
            self.mode = WorkspaceMode::Map;
        }
        Some(frame)
    }

    /// Re-enter the most recently popped `LensFrame` (Mouse Forward history).
    pub fn forward_lens(&mut self) -> Option<LensFrame> {
        let frame = self.forward_stack.pop()?;
        self.lens_stack.push(frame);
        self.mode = WorkspaceMode::Lens;
        self.center_id = frame.node_id;
        self.focus_id = ClusterEndpoint::Node(frame.node_id);
        Some(frame)
    }

    /// Pop all stacked `LensFrame`s cleanly back to `WorkspaceMode::Map` (used by `g 0` / `g 1`).
    pub fn pop_all_to_map(&mut self) -> Option<LensFrame> {
        let mut last = None;
        while let Some(frame) = self.pop_lens() {
            last = Some(frame);
        }
        self.mode = WorkspaceMode::Map;
        last
    }

    /// Toggle visibility of the Slim Floating Arrangement Ribbon (`g r`).
    #[inline]
    pub fn toggle_ribbon(&mut self) -> bool {
        self.show_ribbon = !self.show_ribbon;
        if !self.show_ribbon {
            self.hovered_ribbon_span = None;
        }
        self.show_ribbon
    }

    /// Focus a specific Corner Moon (`Alt+1..3`).
    #[inline]
    pub fn focus_moon(&mut self, corner: MoonCorner) {
        self.focused_moon = Some(corner);
    }

    /// Cycle Corner Moon focus (`Tab` / `Shift+Tab`).
    pub fn cycle_moon(&mut self, reverse: bool) -> Option<MoonCorner> {
        let next = match (self.focused_moon, reverse) {
            (None, false) => Some(MoonCorner::TopRight),
            (None, true) => Some(MoonCorner::BottomRight),
            (Some(MoonCorner::TopRight), false) => Some(MoonCorner::BottomLeft),
            (Some(MoonCorner::BottomLeft), false) => Some(MoonCorner::BottomRight),
            (Some(MoonCorner::BottomRight), false) => None,
            (Some(MoonCorner::BottomRight), true) => Some(MoonCorner::BottomLeft),
            (Some(MoonCorner::BottomLeft), true) => Some(MoonCorner::TopRight),
            (Some(MoonCorner::TopRight), true) => None,
        };
        self.focused_moon = next;
        next
    }

    #[inline]
    pub fn clear_moon_focus(&mut self) {
        self.focused_moon = None;
    }

    /// Pin or unpin a parameter on the BL/BR Corner Moons. Returns `true` if now pinned.
    pub fn toggle_pin_param(&mut self, target: ParamTarget) -> bool {
        if let Some(idx) = self.pinned_params.iter().position(|&t| t == target) {
            self.pinned_params.remove(idx);
            false
        } else {
            self.pinned_params.push(target);
            true
        }
    }

    /// Prune references to deleted nodes, wires, or groups.
    pub fn sanitize(&mut self, project: &Project) {
        if project.graph.node(self.center_id).is_none() {
            self.center_id = project.start_section;
        }
        let focus_valid = match self.focus_id {
            ClusterEndpoint::Node(nid) => project.graph.node(nid).is_some(),
            ClusterEndpoint::FoldedGroup(gid) => project.graph.group(gid).is_some(),
        };
        if !focus_valid {
            self.focus_id = ClusterEndpoint::Node(self.center_id);
        }
        self.ephemeral_unfolded_groups
            .retain(|gid| project.graph.group(*gid).is_some());
        self.lens_stack
            .retain(|f| project.graph.node(f.node_id).is_some());
        self.forward_stack
            .retain(|f| project.graph.node(f.node_id).is_some());
        if self.lens_stack.is_empty() {
            self.mode = WorkspaceMode::Map;
        }
        if let Some(wid) = self.hovered_wire {
            if project.graph.wire(wid).is_none() {
                self.hovered_wire = None;
            }
        }
        if let Some(prov) = self.provenance {
            if project.graph.node(prov.node_id).is_none() {
                self.provenance = None;
            }
        }
        self.pinned_params.retain(|t| match *t {
            ParamTarget::Node { node, .. } => project.graph.node(node).is_some(),
            ParamTarget::Wire { wire, .. } => project.graph.wire(wire).is_some(),
        });
    }
}
