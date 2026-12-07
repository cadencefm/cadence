//! Arrangement Ribbon cross-illumination, pass superscripts, Corner Moon
//! auto-ghosting geometry, BL Downstream Voice Auto-Follow chain resolution,
//! and TR Harmony/Tonnetz Neo-Riemannian `P`/`L`/`R` triad transformations.

use super::{
    StarfieldLayout, StarfieldState, WorkspaceMode, CAM_ZOOM_MAX, CAM_ZOOM_MIN,
    CORNER_MOON_FOOTPRINT_PX,
};
use crate::nav::LayoutRect;
use crate::score_walk::ScoreSectionSpan;
use cadence_core::graph::{
    BusRole, BusSpec, InPort, MacroSpec, NodeBody, NodeId, OutPort, ParamId, ParamTarget, Project,
};
use cadence_core::music::{transform_midi_triad, NeoRiemannianOp, Triad};
use cadence_core::rack::{EnvModule, FilterModule};
use std::collections::{BTreeSet, VecDeque};

/// Maximum graph hops walked when resolving downstream Auto-Follow or Ribbon illumination chains.
const MAX_CHAIN_WALK_HOPS: usize = 16;
/// Maximum user pins surfaced alongside Auto-Follow controls on the BL Corner Moon.
pub const MAX_BL_PIN_MOON_ITEMS: usize = 4;
/// Maximum total Macro + user-pin controls surfaced on the BR Corner Moon.
pub const MAX_BR_MACRO_MOON_ITEMS: usize = 6;
/// Canonical Cutoff parameter slot surfaced when Auto-Follow targets a `Filter` node.
const AUTO_FOLLOW_FILTER_CUTOFF_PARAM: ParamId = FilterModule::PARAM_CUTOFF;
/// Canonical Release parameter slot surfaced when Auto-Follow targets an `Env` node.
const AUTO_FOLLOW_ENV_RELEASE_PARAM: ParamId = EnvModule::PARAM_RELEASE;
/// Canonical default parameter slot surfaced for `Bus` (`Gain`) and other downstream nodes.
const AUTO_FOLLOW_DEFAULT_PARAM: ParamId = BusSpec::PARAM_GAIN;

/// Deterministic downstream voice chain surfaced by the BL Corner Moon Auto-Follow
/// when editing a `Notes` (`PhraseBloom`) or `Sampler` (`WaveformSlice`) Lens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownstreamVoiceChain {
    pub source_node: Option<NodeId>,
    pub voice_node: Option<NodeId>,
    pub filter_node: Option<NodeId>,
    pub amp_env_node: Option<NodeId>,
    pub group_bus_node: Option<NodeId>,
}

impl DownstreamVoiceChain {
    /// Ordered non-empty node IDs surfaced on the BL Auto-Follow moon (`Filter`, `Amp Env`, `Group Bus`).
    pub fn surfaced_nodes(&self) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(3);
        for nid in [self.filter_node, self.amp_env_node, self.group_bus_node]
            .into_iter()
            .flatten()
        {
            if !out.contains(&nid) {
                out.push(nid);
            }
        }
        out
    }
}

/// Deterministically resolve the downstream voice chain (`Filter`, amp `Env`, and `Group` `Bus`)
/// fed by `seed_node` (`Notes`, `Sampler`, or voice node) for BL Corner Moon Auto-Follow.
pub fn resolve_downstream_voice_chain(
    project: &Project,
    seed_node: NodeId,
) -> DownstreamVoiceChain {
    let mut chain = DownstreamVoiceChain {
        source_node: Some(seed_node),
        ..DownstreamVoiceChain::default()
    };
    let graph = &project.graph;
    if graph.node(seed_node).is_none() {
        return chain;
    }

    let mut visited: BTreeSet<NodeId> = BTreeSet::new();
    let mut queue: VecDeque<(NodeId, usize)> = VecDeque::new();
    let mut chain_nodes: Vec<NodeId> = Vec::new();
    let mut vca_nodes: Vec<NodeId> = Vec::new();
    let mut master_bus_fallback: Option<NodeId> = None;

    visited.insert(seed_node);
    queue.push_back((seed_node, 0));

    while let Some((cur, depth)) = queue.pop_front() {
        chain_nodes.push(cur);
        if let Some(node) = graph.node(cur) {
            match &node.body {
                NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_) => {
                    if chain.voice_node.is_none() {
                        chain.voice_node = Some(cur);
                    }
                }
                NodeBody::Filter(_) => {
                    if chain.filter_node.is_none() {
                        chain.filter_node = Some(cur);
                    }
                }
                NodeBody::Vca(_) => {
                    vca_nodes.push(cur);
                }
                NodeBody::Env(_) => {
                    if chain.amp_env_node.is_none() {
                        chain.amp_env_node = Some(cur);
                    }
                }
                NodeBody::Bus(b) => match b.role {
                    BusRole::Group => {
                        if chain.group_bus_node.is_none() {
                            chain.group_bus_node = Some(cur);
                        }
                    }
                    BusRole::Master => {
                        if master_bus_fallback.is_none() {
                            master_bus_fallback = Some(cur);
                        }
                    }
                    BusRole::Return => {}
                },
                _ => {}
            }
        }
        if depth >= MAX_CHAIN_WALK_HOPS {
            continue;
        }

        // Collect outgoing forward signal/event wires in deterministic wire-id order.
        let mut next_targets: Vec<NodeId> = graph
            .wires()
            .values()
            .filter(|w| {
                !w.muted
                    && w.from == (cur, OutPort::Out)
                    && matches!(
                        w.to.1,
                        InPort::AudioIn
                            | InPort::MainIn
                            | InPort::Events
                            | InPort::PitchCv
                            | InPort::TrigIn
                    )
            })
            .map(|w| w.to.0)
            .collect();
        next_targets.sort_unstable();
        next_targets.dedup();

        for dst in next_targets {
            if visited.insert(dst) {
                queue.push_back((dst, depth + 1));
            }
        }
    }

    // Locate the amp `Env` feeding a VCA (preferred) or Filter/voice member in this downstream chain.
    if chain.amp_env_node.is_none() {
        chain.amp_env_node = find_amp_env_for_chain(project, &vca_nodes, &chain_nodes);
    }
    if chain.group_bus_node.is_none() {
        chain.group_bus_node = master_bus_fallback;
    }

    chain
}

fn find_amp_env_for_chain(
    project: &Project,
    vca_nodes: &[NodeId],
    chain_nodes: &[NodeId],
) -> Option<NodeId> {
    let graph = &project.graph;
    // Priority 1: `Env` directly modulating a `Vca` in the downstream audio path.
    for &vca in vca_nodes {
        for w in graph.wires().values() {
            if !w.muted
                && w.to.0 == vca
                && matches!(
                    graph.node(w.from.0).map(|n| &n.body),
                    Some(NodeBody::Env(_))
                )
            {
                return Some(w.from.0);
            }
        }
    }
    // Priority 2: `Env` inside the same `Group` as any voice/filter/VCA member of this chain.
    let mut group_ids: BTreeSet<cadence_core::graph::GroupId> = BTreeSet::new();
    for &nid in chain_nodes {
        if let Some(gid) = graph.node(nid).and_then(|n| n.group) {
            group_ids.insert(gid);
        }
    }
    for gid in group_ids {
        if let Some(group) = graph.group(gid) {
            if let Some(&env_id) = group
                .members
                .iter()
                .find(|&&m| matches!(graph.node(m).map(|n| &n.body), Some(NodeBody::Env(_))))
            {
                return Some(env_id);
            }
        }
    }
    // Priority 3: `Env` directly modulating any node in the downstream chain (e.g. Filter/Sampler).
    for &nid in chain_nodes {
        for w in graph.wires().values() {
            if !w.muted
                && w.to.0 == nid
                && matches!(
                    graph.node(w.from.0).map(|n| &n.body),
                    Some(NodeBody::Env(_))
                )
            {
                return Some(w.from.0);
            }
        }
    }
    None
}

/// Resolve all Starfield node IDs cross-illuminated when hovering `span` on the Arrangement Ribbon.
pub fn resolve_ribbon_illuminated_nodes(
    project: &Project,
    span: &ScoreSectionSpan,
) -> BTreeSet<NodeId> {
    let mut lit: BTreeSet<NodeId> = BTreeSet::new();
    lit.insert(span.section_id);
    let mut queue: VecDeque<(NodeId, usize)> = VecDeque::new();

    for part in &span.active_parts {
        if lit.insert(part.node_id) {
            queue.push_back((part.node_id, 0));
        }
    }
    for &nid in &span.resolved.active_nodes {
        if lit.insert(nid) {
            queue.push_back((nid, 0));
        }
    }

    while let Some((cur, depth)) = queue.pop_front() {
        if depth >= MAX_CHAIN_WALK_HOPS {
            continue;
        }
        for w in project.graph.wires().values() {
            if w.muted || w.from.0 != cur {
                continue;
            }
            if matches!(w.payload, cadence_core::graph::WirePayload::Score(_)) {
                continue;
            }
            if let cadence_core::graph::WirePayload::Activate(act) = w.payload {
                if act.suppress || act.pass.is_some_and(|p| p != span.pass) {
                    continue;
                }
            }
            if lit.insert(w.to.0) {
                queue.push_back((w.to.0, depth + 1));
            }
        }
    }
    lit
}

/// Format an arrangement section span label with Unicode pass superscripts (`Verse¹`, `Verse²`, `Verse³`).
pub fn format_pass_superscript(name: &str, pass: u8, total_passes: u8) -> String {
    if total_passes <= 1 {
        return name.to_string();
    }
    let sup = to_superscript_digits(pass);
    format!("{name}{sup}")
}

fn to_superscript_digits(n: u8) -> String {
    n.to_string()
        .chars()
        .map(|ch| match ch {
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            other => other,
        })
        .collect()
}

/// Compute `[TR, BL, BR]` auto-ghosting flags for the 3 Corner Moons.
///
/// In `WorkspaceMode::Map`, any corner moon whose viewport footprint overlaps the screen-projected
/// rectangle of `focus_id` ghosts to `0.14` alpha so map cards remain unobstructed.
/// In `WorkspaceMode::Lens`, moons render at tucked scale (`0.75×`) with `ghosted == false`.
pub fn compute_moon_ghost_flags(
    layout: &StarfieldLayout,
    state: &StarfieldState,
    viewport_w: f32,
    viewport_h: f32,
) -> [bool; 3] {
    if !matches!(state.mode, WorkspaceMode::Map) {
        return [false; 3];
    }
    let Some(focus_node) = layout.node_for(layout.focus_id) else {
        return [false; 3];
    };
    let zoom = state.cam_zoom.clamp(CAM_ZOOM_MIN, CAM_ZOOM_MAX);
    let r = focus_node.projected_rect();
    let half_w = viewport_w * 0.5;
    let half_h = viewport_h * 0.5;
    let focus_screen = LayoutRect {
        x: (r.x - state.pan_x) * zoom + half_w,
        y: (r.y - state.pan_y) * zoom + half_h,
        w: r.w * zoom,
        h: r.h * zoom,
    };

    let moon_rects = [
        LayoutRect {
            x: (viewport_w - CORNER_MOON_FOOTPRINT_PX).max(0.0),
            y: 0.0,
            w: CORNER_MOON_FOOTPRINT_PX,
            h: CORNER_MOON_FOOTPRINT_PX,
        },
        LayoutRect {
            x: 0.0,
            y: (viewport_h - CORNER_MOON_FOOTPRINT_PX).max(0.0),
            w: CORNER_MOON_FOOTPRINT_PX,
            h: CORNER_MOON_FOOTPRINT_PX,
        },
        LayoutRect {
            x: (viewport_w - CORNER_MOON_FOOTPRINT_PX).max(0.0),
            y: (viewport_h - CORNER_MOON_FOOTPRINT_PX).max(0.0),
            w: CORNER_MOON_FOOTPRINT_PX,
            h: CORNER_MOON_FOOTPRINT_PX,
        },
    ];

    std::array::from_fn(|i| rects_overlap(focus_screen, moon_rects[i]))
}

#[inline]
fn rects_overlap(a: LayoutRect, b: LayoutRect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

/// Apply a direct Neo-Riemannian `P`, `L`, or `R` flip to `state.tonnetz_triad`
/// strictly composing [`cadence_core::music::transform_midi_triad`].
///
/// Returns `(next_triad, transformed_midi_notes)` on success.
pub fn apply_tonnetz_flip_to_state(
    state: &mut StarfieldState,
    op: NeoRiemannianOp,
) -> Option<(Triad, Vec<u8>)> {
    let midi_in = state.tonnetz_triad.to_midi(state.tonnetz_octave);
    let transformed = transform_midi_triad(&midi_in, op)?;
    let next_triad = Triad::from_midi_notes(&transformed)?;
    state.tonnetz_triad = next_triad;
    Some((next_triad, transformed))
}

/// Sculptable parameter target surfaced on a Corner Moon paired with its owning [`NodeId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoonParamTarget {
    pub target: ParamTarget,
    pub node_id: NodeId,
}

/// Resolve the active BL Corner Moon Auto-Follow source (`Notes` or `Sampler`) when either
/// inside an Auto-Follow-enabled Lens or focusing a `Notes`/`Sampler` node on the Map.
pub fn resolve_bl_auto_follow_source(project: &Project, state: &StarfieldState) -> Option<NodeId> {
    state
        .active_lens()
        .filter(|frame| frame.lens_kind.enables_downstream_auto_follow())
        .map(|frame| frame.node_id)
        .or_else(|| {
            let focused_nid = state.focus_id.as_node()?;
            let body = &project.graph.node(focused_nid)?.body;
            matches!(body, NodeBody::Notes(_) | NodeBody::Sampler(_)).then_some(focused_nid)
        })
}

/// Resolve the preferred primary parameter ID surfaced for a downstream Auto-Follow node.
pub fn preferred_auto_follow_param_id(body: &NodeBody) -> Option<ParamId> {
    let preferred = match body {
        NodeBody::Filter(_) => AUTO_FOLLOW_FILTER_CUTOFF_PARAM,
        NodeBody::Env(_) => AUTO_FOLLOW_ENV_RELEASE_PARAM,
        NodeBody::Bus(b) if b.role == BusRole::Group || b.role == BusRole::Master => {
            AUTO_FOLLOW_DEFAULT_PARAM
        }
        _ => AUTO_FOLLOW_DEFAULT_PARAM,
    };
    body.param_spec(preferred)
        .map(|s| s.id)
        .or_else(|| body.param_specs().first().map(|s| s.id))
}

#[inline]
fn param_target_owner_node(project: &Project, target: ParamTarget) -> Option<NodeId> {
    match target {
        ParamTarget::Node { node, .. } => project.graph.node(node).map(|_| node),
        ParamTarget::Wire { wire, .. } => project.graph.wire(wire).map(|w| w.to.0),
    }
}

/// Authoritative SPOT resolving the ordered list of sculptable targets on the BL Corner Moon
/// (Downstream Voice Auto-Follow controls followed by up to [`MAX_BL_PIN_MOON_ITEMS`] user pins).
pub fn resolve_bl_moon_targets(project: &Project, state: &StarfieldState) -> Vec<MoonParamTarget> {
    let mut out = Vec::new();
    if let Some(src) = resolve_bl_auto_follow_source(project, state) {
        let chain = resolve_downstream_voice_chain(project, src);
        for nid in chain.surfaced_nodes() {
            if let Some(node) = project.graph.node(nid) {
                if let Some(pid) = preferred_auto_follow_param_id(&node.body) {
                    out.push(MoonParamTarget {
                        target: ParamTarget::node(nid, pid),
                        node_id: nid,
                    });
                }
            }
        }
    }
    for &pin in state.pinned_params.iter().take(MAX_BL_PIN_MOON_ITEMS) {
        if out.iter().any(|item| item.target == pin) {
            continue;
        }
        if let Some(node_id) = param_target_owner_node(project, pin) {
            out.push(MoonParamTarget {
                target: pin,
                node_id,
            });
        }
    }
    out
}

/// Authoritative SPOT resolving the ordered list of sculptable targets on the BR Corner Moon
/// (project `Macro` nodes followed by user pins, capped at [`MAX_BR_MACRO_MOON_ITEMS`]).
pub fn resolve_br_moon_targets(project: &Project, state: &StarfieldState) -> Vec<MoonParamTarget> {
    let mut out = Vec::new();
    for (&mid, node) in project.graph.nodes() {
        if out.len() >= MAX_BR_MACRO_MOON_ITEMS {
            break;
        }
        if matches!(node.body, NodeBody::Macro(_)) {
            out.push(MoonParamTarget {
                target: ParamTarget::node(mid, MacroSpec::PARAM_VALUE),
                node_id: mid,
            });
        }
    }
    for &pin in &state.pinned_params {
        if out.len() >= MAX_BR_MACRO_MOON_ITEMS {
            break;
        }
        if out.iter().any(|item| item.target == pin) {
            continue;
        }
        if let Some(node_id) = param_target_owner_node(project, pin) {
            out.push(MoonParamTarget {
                target: pin,
                node_id,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::graph::demo::canonical_open_graph_project;
    use cadence_core::graph::ClusterEndpoint;

    #[test]
    fn resolve_bl_and_br_moon_targets_surface_auto_follow_macros_and_deduped_pins() {
        let project = canonical_open_graph_project();
        let chord_notes = project
            .graph
            .nodes()
            .values()
            .find(|n| n.name == "Chord Harmony")
            .unwrap()
            .id;
        let poly_filter = project
            .graph
            .nodes()
            .values()
            .find(|n| n.name == "Poly Filter")
            .unwrap()
            .id;
        let tone_macro = project
            .graph
            .nodes()
            .values()
            .find(|n| n.name == "Tone Macro")
            .unwrap()
            .id;
        let master = project.graph.master_bus_id().unwrap();

        let mut state = StarfieldState::new(project.start_section, &project);
        state.focus_id = ClusterEndpoint::Node(chord_notes);

        // Pin both an already auto-followed param (Filter Cutoff) and an extra param (Master Gain).
        let cutoff_pin = ParamTarget::node(poly_filter, ParamId(1));
        let master_pin = ParamTarget::node(master, ParamId(0));
        state.toggle_pin_param(cutoff_pin);
        state.toggle_pin_param(master_pin);

        let bl = resolve_bl_moon_targets(&project, &state);
        assert!(
            bl.iter()
                .any(|t| t.target == cutoff_pin && t.node_id == poly_filter),
            "BL moon must surface downstream Poly Filter Cutoff: {bl:?}"
        );
        assert_eq!(
            bl.iter().filter(|t| t.target == cutoff_pin).count(),
            1,
            "duplicate pin matching auto-follow target must be deduplicated"
        );
        assert!(
            bl.iter()
                .any(|t| t.target == master_pin && t.node_id == master),
            "BL moon must append non-duplicate pinned params"
        );

        let br = resolve_br_moon_targets(&project, &state);
        assert_eq!(
            br.first().copied(),
            Some(MoonParamTarget {
                target: ParamTarget::node(tone_macro, MacroSpec::PARAM_VALUE),
                node_id: tone_macro,
            })
        );
        assert!(br.iter().any(|t| t.target == cutoff_pin));
        assert!(br.iter().any(|t| t.target == master_pin));
        assert!(br.len() <= MAX_BR_MACRO_MOON_ITEMS);
    }
}
