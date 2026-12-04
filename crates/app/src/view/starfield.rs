//! Unidirectional presentation views for the Derived Causal Starfield (`StarfieldView`),
//! Slim Floating Arrangement Ribbon (`ArrangementRibbonView`), and 4 Symmetrical
//! Corner Moons (`CornerMoonsView`).

use super::{meter_level_to_norm, AudioTelemetry, ParamChipView};
use crate::cluster::{body_domain, LayoutRect};
use crate::lens::{lens_kind_for_body, LensKind};
use crate::score_walk::{resolve_live_param_norm, ScoreTimeline};
use crate::starfield::{
    compute_moon_ghost_flags, format_pass_superscript, resolve_downstream_voice_chain,
    resolve_ribbon_illuminated_nodes, CausalRank, MoonCorner, StarfieldBounds, StarfieldLayout,
    WireRouteKind, WorkspaceMode, CORNER_MOON_FULL_SCALE, CORNER_MOON_GHOST_ALPHA,
    CORNER_MOON_REST_ALPHA, CORNER_MOON_TUCKED_SCALE, RIBBON_SLIVER_HEIGHT_PX,
    STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W,
};
use crate::App;
use cadence_core::eval::{ControlEvalCtx, PartRole};
use cadence_core::graph::{
    ClusterEndpoint, GroupId, GroupScope, MacroSpec, NodeBody, NodeId, ParamId, ParamTarget,
    Project, ResolvedSection, SignalKind, WireId,
};
use cadence_core::music::NeoRiemannianOp;
use std::collections::{BTreeMap, BTreeSet};

/// Maximum parameter chips projected directly onto a Starfield card faceplate.
const MAX_CARD_PARAM_CHIPS: usize = 3;
/// Minimum normalized delta between base and effective values to flag live modulation.
const MODULATION_VISIBILITY_EPS: f32 = 1e-4;

/// Single node or folded-group card projected into [`StarfieldView`].
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldNodeView {
    pub endpoint: ClusterEndpoint,
    pub rank: CausalRank,
    pub world_x: f32,
    pub world_y: f32,
    pub rect: LayoutRect,
    pub title: String,
    pub kind_label: String,
    pub summary_line: String,
    pub domain: SignalKind,
    pub muted: bool,
    pub solo: bool,
    pub group_badge: Option<String>,
    pub is_hero: bool,
    pub is_focused: bool,
    pub is_active_context: bool,
    pub is_illuminated: bool,
    /// Case-insensitive lowercase Flash tag (`"a"`..`"z"` or 2-char `"sa"`, `"sb"`, ...).
    pub flash_tag: Option<String>,
    pub params: Vec<ParamChipView>,
    pub activity: f32,
    pub lens_kind: Option<LensKind>,
}

/// Routed wire projected into [`StarfieldView`].
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldWireView {
    pub wire_id: WireId,
    pub from: ClusterEndpoint,
    pub to: ClusterEndpoint,
    pub domain: SignalKind,
    pub coercion: Option<cadence_core::graph::PortCoercion>,
    pub route_kind: WireRouteKind,
    pub p0: [f32; 2],
    pub ctrl1: [f32; 2],
    pub ctrl2: [f32; 2],
    pub p3: [f32; 2],
    pub midpoint: [f32; 2],
    pub corridor_px: f32,
    pub collapsed: bool,
    pub rank_span: u8,
    pub muted: bool,
    pub is_focused: bool,
    pub is_illuminated: bool,
    pub summary: Option<String>,
    pub pulse: f32,
}

/// Complete Stationary Derived 4-Quadrant Causal Starfield frame projection.
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldView {
    pub active_section: NodeId,
    pub center_id: NodeId,
    pub focus_id: ClusterEndpoint,
    pub cam_zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub bounds: StarfieldBounds,
    pub nodes: Vec<StarfieldNodeView>,
    pub wires: Vec<StarfieldWireView>,
    pub broadcast_collapsed_count: usize,
    pub flash_active: bool,
    pub flash_prefix: Option<char>,
    pub ephemeral_unfolded_groups: Vec<GroupId>,
    pub transport_active: bool,
    pub beat_phase: f32,
}

/// `2 px` domain-colored arrangement rig density sliver inside one [`ArrangementSpanView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangementSliverView {
    pub node_id: NodeId,
    pub label: String,
    pub domain: SignalKind,
    pub height_px: f32,
}

/// One proportional unrolled pass span inside [`ArrangementRibbonView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangementSpanView {
    pub index: usize,
    pub section_id: NodeId,
    pub name: String,
    /// Display label carrying Unicode pass superscripts (`Verse¹`, `Verse²`, `Verse³`).
    pub display_label: String,
    pub pass: u8,
    pub total_passes: u8,
    pub start_bar: u32,
    pub bars: u16,
    pub start_step: u64,
    pub steps: u64,
    pub width_fraction: f32,
    pub is_active: bool,
    pub is_hovered: bool,
    pub is_cued: bool,
    /// True strictly on the exact active unrolled pass when Vamp is locked.
    pub is_vamped: bool,
    /// Exact unrolled `[start_bar, end_bar)` range locked by Vamp on this pass (never raw `sec.start_bar`).
    pub vamp_bar_span: Option<(u32, u32)>,
    pub playhead_local_fraction: Option<f32>,
    pub slivers: Vec<ArrangementSliverView>,
    pub is_segno: bool,
    pub is_coda: bool,
    pub is_fine: bool,
    pub has_loop_back: bool,
    pub volta_pass: Option<u8>,
    pub bpm_delta: Option<f64>,
    pub capo: i8,
}

/// Slim Floating Unrolled Arrangement Ribbon (`g r` toggle, default visible).
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangementRibbonView {
    pub visible: bool,
    pub spans: Vec<ArrangementSpanView>,
    pub total_bars: u32,
    pub total_steps: u64,
    pub playhead_fraction: f32,
    pub playing: bool,
    pub vamp_enabled: bool,
    pub hovered_span: Option<usize>,
    pub illuminated_nodes: Vec<NodeId>,
}

/// Single interactive readout or sculptable control inside a [`CornerMoonCardView`].
#[derive(Clone, Debug, PartialEq)]
pub struct MoonControlView {
    pub label: String,
    pub value_text: String,
    pub target: Option<ParamTarget>,
    pub node_id: Option<NodeId>,
    pub norm: Option<f32>,
    pub effective_norm: Option<f32>,
    pub selected: bool,
}

/// One of the 4 symmetrical Corner Moons (`TL`, `TR`, `BL`, `BR`).
#[derive(Clone, Debug, PartialEq)]
pub struct CornerMoonCardView {
    pub corner: MoonCorner,
    pub title: String,
    pub subtitle: String,
    pub focused: bool,
    /// True in `Map` mode when `focus_id` overlaps this moon's corner footprint (`alpha == 0.14`).
    pub ghosted: bool,
    pub alpha: f32,
    /// True in `Lens` mode (`scale == 0.75`, zero overlap with centered stage).
    pub tucked: bool,
    pub scale: f32,
    pub items: Vec<MoonControlView>,
}

/// Live Harmony & Neo-Riemannian Tonnetz readout attached to the TR Corner Moon.
#[derive(Clone, Debug, PartialEq)]
pub struct TonnetzMoonView {
    pub triad_label: String,
    pub pitch_classes: [u8; 3],
    pub p_label: String,
    pub l_label: String,
    pub r_label: String,
    pub scale_label: String,
    pub swing_label: String,
    pub beat_phase: f32,
}

/// Four Symmetrical Corner Moons (`Alt+1..4` / `Tab`).
#[derive(Clone, Debug, PartialEq)]
pub struct CornerMoonsView {
    pub top_left: CornerMoonCardView,
    pub top_right: CornerMoonCardView,
    pub tonnetz: TonnetzMoonView,
    pub bottom_left: CornerMoonCardView,
    pub bottom_right: CornerMoonCardView,
    pub focused: Option<MoonCorner>,
    pub auto_follow_source: Option<NodeId>,
    pub auto_follow_chain: Vec<NodeId>,
}

/// Project the Slim Floating Arrangement Ribbon and compute hover cross-illumination node IDs.
pub(super) fn build_arrangement_ribbon_view(
    app: &App,
    project: &Project,
    timeline: &ScoreTimeline,
    playing: bool,
    cur_step: u64,
    step_fraction: f32,
) -> (ArrangementRibbonView, BTreeSet<NodeId>) {
    let total_bars = timeline.total_bars.max(1) as f32;
    let wrapped_step = if timeline.total_steps > 0 {
        (cur_step % timeline.total_steps) as f32 + step_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let active_idx = timeline.span_at_step(cur_step).map(|s| s.index);
    let hovered_idx = app
        .starfield
        .hovered_ribbon_span
        .filter(|&i| i < timeline.spans.len());

    let illuminated_set = hovered_idx
        .and_then(|idx| timeline.spans.get(idx))
        .map(|sp| resolve_ribbon_illuminated_nodes(project, sp))
        .unwrap_or_default();

    let base_bpm = project.meta.bpm;
    let spans = timeline
        .spans
        .iter()
        .map(|sp| {
            let is_active = active_idx == Some(sp.index);
            let is_hovered = hovered_idx == Some(sp.index);
            let is_cued = app.transport.cued_section.is_some_and(|(sid, pass)| {
                sid == sp.section_id && pass.is_none_or(|p| p == sp.pass)
            });
            let is_vamped = is_active && app.transport.vamp;
            let vamp_bar_span = is_vamped.then_some((
                sp.start_bar,
                sp.start_bar.saturating_add(u32::from(sp.bars)),
            ));
            let playhead_local_fraction = if is_active && sp.steps > 0 {
                let local = (wrapped_step - sp.start_step as f32) / sp.steps as f32;
                Some(local.clamp(0.0, 1.0))
            } else {
                None
            };
            let slivers = sp
                .active_parts
                .iter()
                .map(|part| {
                    let domain = project
                        .graph
                        .node(part.node_id)
                        .map_or_else(|| part_role_domain(part.role), |n| body_domain(&n.body));
                    ArrangementSliverView {
                        node_id: part.node_id,
                        label: part.name.clone(),
                        domain,
                        height_px: RIBBON_SLIVER_HEIGHT_PX,
                    }
                })
                .collect();
            let bpm_delta = ((sp.resolved.bpm - base_bpm).abs() > 0.05).then_some(sp.resolved.bpm);
            ArrangementSpanView {
                index: sp.index,
                section_id: sp.section_id,
                name: sp.name.clone(),
                display_label: format_pass_superscript(&sp.name, sp.pass, sp.total_passes),
                pass: sp.pass,
                total_passes: sp.total_passes,
                start_bar: sp.start_bar,
                bars: sp.bars,
                start_step: sp.start_step,
                steps: sp.steps,
                width_fraction: f32::from(sp.bars) / total_bars,
                is_active,
                is_hovered,
                is_cued,
                is_vamped,
                vamp_bar_span,
                playhead_local_fraction,
                slivers,
                is_segno: sp.resolved.is_segno,
                is_coda: sp.resolved.is_coda,
                is_fine: sp.resolved.is_fine,
                has_loop_back: sp.has_loop_back,
                volta_pass: sp.volta_pass,
                bpm_delta,
                capo: sp.resolved.capo,
            }
        })
        .collect();

    let playhead_fraction = if timeline.total_steps > 0 {
        (wrapped_step / timeline.total_steps as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let view = ArrangementRibbonView {
        visible: app.starfield.show_ribbon,
        spans,
        total_bars: timeline.total_bars,
        total_steps: timeline.total_steps,
        playhead_fraction,
        playing,
        vamp_enabled: app.transport.vamp,
        hovered_span: hovered_idx,
        illuminated_nodes: illuminated_set.iter().copied().collect(),
    };
    (view, illuminated_set)
}

#[inline]
fn part_role_domain(role: PartRole) -> SignalKind {
    match role {
        PartRole::Modulation => SignalKind::Control,
        PartRole::Rhythm
        | PartRole::Harmony
        | PartRole::Lead
        | PartRole::Bass
        | PartRole::Transform => SignalKind::Events,
    }
}

/// Project [`StarfieldLayout`] into immutable [`StarfieldView`].
#[allow(clippy::too_many_arguments)]
pub(super) fn build_starfield_view(
    app: &App,
    project: &Project,
    layout: &StarfieldLayout,
    illuminated_nodes: &BTreeSet<NodeId>,
    flash_tags: &BTreeMap<ClusterEndpoint, String>,
    flash_active: bool,
    flash_prefix: Option<char>,
    transport_active: bool,
    beat_phase: f32,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> StarfieldView {
    let nodes = layout
        .nodes
        .iter()
        .map(|sn| match sn.endpoint {
            ClusterEndpoint::Node(nid) => {
                let node = project.graph.node(nid);
                let title = node.map_or_else(|| format!("Node {nid}"), |n| n.name.clone());
                let kind_label = node.map_or("Node", |n| n.body.kind_label()).to_string();
                let muted = node.is_some_and(|n| n.muted);
                let solo = node.is_some_and(|n| n.solo);
                let group_badge = node
                    .and_then(|n| n.group)
                    .and_then(|gid| project.graph.group(gid))
                    .map(|g| format!("⊞ {}", g.name));
                let params = project_node_param_chips(project, nid, eval_ctx);
                let summary_line =
                    format_starfield_node_summary(project, nid, &kind_label, &params);
                StarfieldNodeView {
                    endpoint: sn.endpoint,
                    rank: sn.rank,
                    world_x: sn.world_x,
                    world_y: sn.world_y,
                    rect: sn.projected_rect(),
                    title,
                    kind_label,
                    summary_line,
                    domain: sn.domain,
                    muted,
                    solo,
                    group_badge,
                    is_hero: sn.is_hero,
                    is_focused: sn.is_focused,
                    is_active_context: sn.is_active_context,
                    is_illuminated: illuminated_nodes.contains(&nid),
                    flash_tag: flash_tags.get(&sn.endpoint).cloned(),
                    params,
                    activity: telemetry.node_activity.get(&nid).copied().unwrap_or(0.0),
                    lens_kind: node.map(|n| lens_kind_for_body(&n.body)),
                }
            }
            ClusterEndpoint::FoldedGroup(gid) => {
                let group = project.graph.group(gid);
                let title = group.map_or_else(|| format!("Group {gid}"), |g| g.name.clone());
                let member_count = group.map_or(0, |g| g.members.len());
                let kind_label = match group.map(|g| &g.scope) {
                    Some(GroupScope::Poly { voices, .. }) => format!("Poly({voices}) Group"),
                    Some(GroupScope::Visual) | None => "Visual Group".into(),
                };
                let is_illuminated =
                    group.is_some_and(|g| g.members.iter().any(|m| illuminated_nodes.contains(m)));
                let muted = group.is_some_and(|g| {
                    !g.members.is_empty()
                        && g.members
                            .iter()
                            .all(|&m| project.graph.node(m).is_some_and(|n| n.muted))
                });
                let solo = group.is_some_and(|g| {
                    g.members
                        .iter()
                        .any(|&m| project.graph.node(m).is_some_and(|n| n.solo))
                });
                StarfieldNodeView {
                    endpoint: sn.endpoint,
                    rank: sn.rank,
                    world_x: sn.world_x,
                    world_y: sn.world_y,
                    rect: sn.projected_rect(),
                    title,
                    kind_label: kind_label.clone(),
                    summary_line: format!(
                        "{kind_label} · {}",
                        crate::sheet::pluralize(member_count, "node", "nodes")
                    ),
                    domain: sn.domain,
                    muted,
                    solo,
                    group_badge: Some("⊞ GRP".into()),
                    is_hero: sn.is_hero,
                    is_focused: sn.is_focused,
                    is_active_context: sn.is_active_context,
                    is_illuminated,
                    flash_tag: flash_tags.get(&sn.endpoint).cloned(),
                    params: Vec::new(),
                    activity: 0.0,
                    lens_kind: None,
                }
            }
        })
        .collect();

    let wires = layout
        .wires
        .iter()
        .map(|sw| {
            let pulse = if transport_active {
                telemetry
                    .wire_activity
                    .get(&sw.wire_id)
                    .copied()
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let is_illuminated = sw
                .from
                .as_node()
                .is_some_and(|n| illuminated_nodes.contains(&n))
                && sw
                    .to
                    .as_node()
                    .is_some_and(|n| illuminated_nodes.contains(&n));
            StarfieldWireView {
                wire_id: sw.wire_id,
                from: sw.from,
                to: sw.to,
                domain: sw.domain,
                coercion: sw.coercion,
                route_kind: sw.route_kind,
                p0: sw.p0,
                ctrl1: sw.ctrl1,
                ctrl2: sw.ctrl2,
                p3: sw.p3,
                midpoint: sw.midpoint,
                corridor_px: sw.corridor_px,
                collapsed: sw.collapsed,
                rank_span: sw.rank_span,
                muted: sw.muted,
                is_focused: sw.from == layout.focus_id || sw.to == layout.focus_id,
                is_illuminated,
                summary: sw.summary.clone(),
                pulse,
            }
        })
        .collect();

    StarfieldView {
        active_section: layout.active_section,
        center_id: layout.center_id,
        focus_id: layout.focus_id,
        cam_zoom: app.starfield.cam_zoom,
        pan_x: app.starfield.pan_x,
        pan_y: app.starfield.pan_y,
        bounds: layout.bounds,
        nodes,
        wires,
        broadcast_collapsed_count: layout.broadcast_collapsed_count,
        flash_active,
        flash_prefix,
        ephemeral_unfolded_groups: app
            .starfield
            .ephemeral_unfolded_groups
            .iter()
            .copied()
            .collect(),
        transport_active,
        beat_phase,
    }
}

/// Project all 4 Symmetrical Corner Moons (`TL`, `TR`, `BL` Auto-Follow, `BR` Macros & Pins).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_corner_moons_view(
    app: &App,
    project: &Project,
    layout: &StarfieldLayout,
    timeline: &ScoreTimeline,
    resolved_sec: Option<&ResolvedSection>,
    playing: bool,
    cur_step: u64,
    beat_phase: f32,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> CornerMoonsView {
    let tucked = matches!(app.starfield.mode, WorkspaceMode::Lens);
    let scale = if tucked {
        CORNER_MOON_TUCKED_SCALE
    } else {
        CORNER_MOON_FULL_SCALE
    };
    let ghost_flags = compute_moon_ghost_flags(
        layout,
        &app.starfield,
        STARFIELD_VIEWPORT_W,
        STARFIELD_VIEWPORT_H,
    );
    let mk_alpha = |ghosted: bool| {
        if ghosted {
            CORNER_MOON_GHOST_ALPHA
        } else {
            CORNER_MOON_REST_ALPHA
        }
    };

    // 1. TL Moon: Transport / Meters / Master + Active Section Roadmap
    let master_id = project.graph.master_bus_id();
    let master_peak = telemetry.master_peak[0].max(telemetry.master_peak[1]);
    let master_db = if telemetry.master_clipped {
        "!CLIP".to_string()
    } else {
        cadence_core::dsp::format_gain_db(master_peak)
    };
    let active_span = timeline.span_at_step(cur_step);
    let sec_title = active_span.map_or_else(
        || {
            project
                .graph
                .node(app.nav.active_section)
                .map_or_else(|| "Section".into(), |n| n.name.clone())
        },
        |sp| format_pass_superscript(&sp.name, sp.pass, sp.total_passes),
    );
    let tl_sel = app.starfield.moon_item_index[MoonCorner::TopLeft.index()];
    let mut tl_items = vec![
        MoonControlView {
            label: "Transport".into(),
            value_text: if playing { "PLAYING" } else { "STOPPED" }.into(),
            target: None,
            node_id: None,
            norm: Some(if playing { 1.0 } else { 0.0 }),
            effective_norm: Some(if playing { 1.0 } else { 0.0 }),
            selected: tl_sel == 0,
        },
        MoonControlView {
            label: "Master".into(),
            value_text: master_db,
            target: master_id.map(|m| ParamTarget::node(m, ParamId(0))),
            node_id: master_id,
            norm: Some(meter_level_to_norm(master_peak)),
            effective_norm: Some(meter_level_to_norm(master_peak)),
            selected: tl_sel == 1,
        },
        MoonControlView {
            label: "Vamp".into(),
            value_text: if app.transport.vamp { "ON" } else { "OFF" }.into(),
            target: None,
            node_id: Some(app.nav.active_section),
            norm: Some(if app.transport.vamp { 1.0 } else { 0.0 }),
            effective_norm: Some(if app.transport.vamp { 1.0 } else { 0.0 }),
            selected: tl_sel == 2,
        },
    ];
    if let Some(res) = resolved_sec {
        if res.capo != 0 {
            tl_items.push(MoonControlView {
                label: "Capo".into(),
                value_text: format!("{:+}st", res.capo),
                target: None,
                node_id: Some(res.section_id),
                norm: None,
                effective_norm: None,
                selected: tl_sel == 3,
            });
        }
    }
    let tl_ghost = ghost_flags[MoonCorner::TopLeft.index()];
    let top_left = CornerMoonCardView {
        corner: MoonCorner::TopLeft,
        title: MoonCorner::TopLeft.title().into(),
        subtitle: sec_title,
        focused: app.starfield.focused_moon == Some(MoonCorner::TopLeft),
        ghosted: tl_ghost,
        alpha: mk_alpha(tl_ghost),
        tucked,
        scale,
        items: tl_items,
    };

    // 2. TR Moon: Harmony / Tonnetz with direct P / L / R Neo-Riemannian flips
    let triad = app.starfield.tonnetz_triad;
    let p_triad = triad.transform(NeoRiemannianOp::Parallel);
    let l_triad = triad.transform(NeoRiemannianOp::Leittonwechsel);
    let r_triad = triad.transform(NeoRiemannianOp::Relative);
    let scale_spec = resolved_sec.map_or(&project.meta.scale, |r| &r.scale);
    let scale_label = format!(
        "{} {}",
        cadence_core::music::note_name(scale_spec.root_midi),
        scale_spec.label()
    );
    let eff_swing = resolved_sec.map_or(project.meta.swing, |r| r.swing);
    let swing_label = format!("{:.0}%", eff_swing * 100.0);
    let tr_sel = app.starfield.moon_item_index[MoonCorner::TopRight.index()];
    let tr_items = vec![
        MoonControlView {
            label: "[P] Parallel".into(),
            value_text: p_triad.label(),
            target: None,
            node_id: None,
            norm: None,
            effective_norm: None,
            selected: tr_sel == 0,
        },
        MoonControlView {
            label: "[L] Leitton".into(),
            value_text: l_triad.label(),
            target: None,
            node_id: None,
            norm: None,
            effective_norm: None,
            selected: tr_sel == 1,
        },
        MoonControlView {
            label: "[R] Relative".into(),
            value_text: r_triad.label(),
            target: None,
            node_id: None,
            norm: None,
            effective_norm: None,
            selected: tr_sel == 2,
        },
    ];
    let tr_ghost = ghost_flags[MoonCorner::TopRight.index()];
    let top_right = CornerMoonCardView {
        corner: MoonCorner::TopRight,
        title: MoonCorner::TopRight.title().into(),
        subtitle: format!("{} · {}", triad.label(), scale_label),
        focused: app.starfield.focused_moon == Some(MoonCorner::TopRight),
        ghosted: tr_ghost,
        alpha: mk_alpha(tr_ghost),
        tucked,
        scale,
        items: tr_items,
    };
    let tonnetz = TonnetzMoonView {
        triad_label: triad.label(),
        pitch_classes: triad.pitch_classes(),
        p_label: p_triad.label(),
        l_label: l_triad.label(),
        r_label: r_triad.label(),
        scale_label,
        swing_label,
        beat_phase,
    };

    // 3. BL Moon: Contextual Downstream Chain (Auto-Follow for Phrase Bloom & Waveform Lens!) + Pins
    let auto_follow_source =
        crate::starfield::ribbon_moons::resolve_bl_auto_follow_source(project, &app.starfield);
    let chain = auto_follow_source.map(|src| resolve_downstream_voice_chain(project, src));
    let auto_follow_chain = chain
        .as_ref()
        .map(crate::starfield::DownstreamVoiceChain::surfaced_nodes)
        .unwrap_or_default();

    let bl_sel = app.starfield.moon_item_index[MoonCorner::BottomLeft.index()];
    let bl_targets =
        crate::starfield::ribbon_moons::resolve_bl_moon_targets(project, &app.starfield);
    let bl_items: Vec<MoonControlView> = bl_targets
        .into_iter()
        .enumerate()
        .filter_map(|(idx, mt)| build_moon_param_item(project, mt.target, eval_ctx, bl_sel == idx))
        .collect();
    let bl_subtitle = match auto_follow_source.and_then(|nid| project.graph.node(nid)) {
        Some(n) => format!("Auto-Follow · {}", n.name),
        None => "Pinned Controls".into(),
    };
    let bl_ghost = ghost_flags[MoonCorner::BottomLeft.index()];
    let bottom_left = CornerMoonCardView {
        corner: MoonCorner::BottomLeft,
        title: MoonCorner::BottomLeft.title().into(),
        subtitle: bl_subtitle,
        focused: app.starfield.focused_moon == Some(MoonCorner::BottomLeft),
        ghosted: bl_ghost,
        alpha: mk_alpha(bl_ghost),
        tucked,
        scale,
        items: bl_items,
    };

    // 4. BR Moon: Performance Macros & Pins
    let br_sel = app.starfield.moon_item_index[MoonCorner::BottomRight.index()];
    let br_targets =
        crate::starfield::ribbon_moons::resolve_br_moon_targets(project, &app.starfield);
    let br_items: Vec<MoonControlView> = br_targets
        .into_iter()
        .enumerate()
        .filter_map(|(idx, mt)| build_moon_param_item(project, mt.target, eval_ctx, br_sel == idx))
        .collect();
    let br_ghost = ghost_flags[MoonCorner::BottomRight.index()];
    let macro_subtitle = crate::sheet::pluralize(br_items.len(), "Macro", "Macros");
    let bottom_right = CornerMoonCardView {
        corner: MoonCorner::BottomRight,
        title: MoonCorner::BottomRight.title().into(),
        subtitle: macro_subtitle,
        focused: app.starfield.focused_moon == Some(MoonCorner::BottomRight),
        ghosted: br_ghost,
        alpha: mk_alpha(br_ghost),
        tucked,
        scale,
        items: br_items,
    };

    CornerMoonsView {
        top_left,
        top_right,
        tonnetz,
        bottom_left,
        bottom_right,
        focused: app.starfield.focused_moon,
        auto_follow_source,
        auto_follow_chain,
    }
}

fn build_moon_param_item(
    project: &Project,
    target: ParamTarget,
    eval_ctx: &ControlEvalCtx<'_>,
    selected: bool,
) -> Option<MoonControlView> {
    match target {
        ParamTarget::Node { node, param } => {
            let n = project.graph.node(node)?;
            let spec = n.body.param_spec(param)?;
            let base = n.body.read_param_norm(param).unwrap_or(spec.default_norm);
            let eff = resolve_live_param_norm(&project.graph, target, eval_ctx).unwrap_or(base);
            let label = if matches!(n.body, NodeBody::Macro(_)) && param == MacroSpec::PARAM_VALUE {
                n.name.clone()
            } else {
                format!("{} · {}", n.name, spec.name)
            };
            Some(MoonControlView {
                label,
                value_text: spec.format(eff),
                target: Some(target),
                node_id: Some(node),
                norm: Some(base),
                effective_norm: Some(eff),
                selected,
            })
        }
        ParamTarget::Wire { wire, param } => {
            let w = project.graph.wire(wire)?;
            let spec = w.param_spec(param)?;
            let base = w.read_param_norm(param).unwrap_or(spec.default_norm);
            let eff = resolve_live_param_norm(&project.graph, target, eval_ctx).unwrap_or(base);
            let from_name = project
                .graph
                .node(w.from.0)
                .map_or("From", |n| n.name.as_str());
            let to_name = project.graph.node(w.to.0).map_or("To", |n| n.name.as_str());
            Some(MoonControlView {
                label: format!("{from_name} -> {to_name} · {}", spec.name),
                value_text: spec.format(eff),
                target: Some(target),
                node_id: Some(w.to.0),
                norm: Some(base),
                effective_norm: Some(eff),
                selected,
            })
        }
    }
}

#[inline]
fn format_section_bpm(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 {
        format!("{bpm:.0} BPM")
    } else {
        format!("{bpm:.1} BPM")
    }
}

#[inline]
pub fn param_value_carries_label(label: &str, value_text: &str) -> bool {
    let lbl = label.trim().to_ascii_lowercase();
    if lbl.is_empty() {
        return false;
    }
    let val = value_text.trim().to_ascii_lowercase();
    let singular = lbl.strip_suffix('s').unwrap_or(&lbl);
    val.ends_with(&lbl) || (!singular.is_empty() && val.ends_with(singular))
}

fn format_starfield_node_summary(
    project: &Project,
    nid: NodeId,
    kind_label: &str,
    params: &[ParamChipView],
) -> String {
    match project.graph.node(nid).map(|n| &n.body) {
        Some(NodeBody::Section(sec)) => {
            let resolved = project.resolve_section(nid).ok();
            let bars = resolved.as_ref().map_or(sec.bars, |r| r.bars);
            let bpm = resolved
                .as_ref()
                .map_or_else(|| sec.bpm.unwrap_or(project.meta.bpm), |r| r.bpm);
            format!(
                "{} · {}",
                crate::sheet::pluralize(usize::from(bars), "bar", "bars"),
                format_section_bpm(bpm),
            )
        }
        Some(NodeBody::Sampler(sm)) if sm.path.is_none() => "Sampler · Empty".into(),
        _ => params.first().map_or_else(
            || kind_label.to_string(),
            |p| {
                if param_value_carries_label(&p.label, &p.value_text) {
                    format!("{kind_label} · {}", p.value_text)
                } else {
                    format!("{kind_label} · {} {}", p.label, p.value_text)
                }
            },
        ),
    }
}

pub(super) fn project_node_param_chips(
    project: &Project,
    nid: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
) -> Vec<ParamChipView> {
    let Some(node) = project.graph.node(nid) else {
        return Vec::new();
    };
    let resolved_section = if matches!(node.body, NodeBody::Section(_)) {
        project.resolve_section(nid).ok()
    } else {
        None
    };
    let mut out = Vec::new();
    for spec in node.body.param_specs().iter().take(MAX_CARD_PARAM_CHIPS) {
        let (base, inherited_section_param) = match (&node.body, spec.id.0, &resolved_section) {
            (NodeBody::Section(sec), 0, Some(res)) => (
                spec.scale.normalize(f32::from(res.bars)),
                sec.bars != res.bars,
            ),
            (NodeBody::Section(sec), 1, Some(res)) if sec.bpm.is_none() => {
                (spec.scale.normalize(res.bpm as f32), true)
            }
            (NodeBody::Section(sec), 2, Some(res)) if sec.swing.is_none() => {
                (spec.scale.normalize(res.swing), true)
            }
            (NodeBody::Section(sec), 3, Some(res)) if sec.capo.is_none() => {
                (spec.scale.normalize(f32::from(res.capo)), true)
            }
            _ => (
                node.body
                    .read_param_norm(spec.id)
                    .unwrap_or(spec.default_norm),
                false,
            ),
        };
        let eff = if inherited_section_param {
            base
        } else {
            resolve_live_param_norm(&project.graph, ParamTarget::node(nid, spec.id), eval_ctx)
                .unwrap_or(base)
        };
        let value_text = match (&node.body, spec.id.0) {
            (NodeBody::Section(_), 0) | (NodeBody::Notes(_), 0) => {
                let bars = spec.denormalize(eff).round().max(1.0) as usize;
                crate::sheet::pluralize(bars, "bar", "bars")
            }
            (NodeBody::Section(_), 1) => format_section_bpm(f64::from(spec.denormalize(eff))),
            _ => spec.format(eff),
        };
        out.push(ParamChipView {
            param_id: spec.id,
            label: spec.name.to_string(),
            value_text,
            base_norm: base,
            effective_norm: eff,
            default_norm: spec.default_norm,
            bipolar: spec.scale.is_bipolar(),
            modulated: (eff - base).abs() > MODULATION_VISIBILITY_EPS,
        });
    }
    out
}
