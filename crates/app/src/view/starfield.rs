//! Unidirectional presentation views for the Derived Causal Starfield (`StarfieldView`),
//! Slim Floating Arrangement Ribbon (`ArrangementRibbonView`), and 4 Symmetrical
//! Corner Moons (`CornerMoonsView`).

use super::{meter_level_to_norm, AudioTelemetry, ParamChipView};
use crate::lens::dsp_eval::eval_faceplate_sparkline;
use crate::lens::{lens_kind_for_body, LensKind};
use crate::nav::{body_domain, LayoutRect};
use crate::param_ops::{format_param_value_with_grooves, PROJECT_SWING_SCALE};
use crate::score_walk::{resolve_live_param_norm, ScoreTimeline};
use crate::starfield::{
    compute_moon_ghost_flags, format_pass_superscript, resolve_downstream_voice_chain,
    resolve_ribbon_illuminated_nodes, CausalRank, MoonCorner, StarfieldBounds, StarfieldLayout,
    WireRouteKind, WorkspaceMode, CORNER_MOON_FULL_SCALE, CORNER_MOON_GHOST_ALPHA,
    CORNER_MOON_REST_ALPHA, CORNER_MOON_TUCKED_SCALE, RIBBON_SLIVER_HEIGHT_PX,
    STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W,
};
use crate::App;
use cadence_core::eval::{
    evaluate_events_window_with_provenance, ControlEvalCtx, EvalPitch, PartRole,
};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{
    ClusterEndpoint, GroupId, GroupScope, InPort, MacroSpec, NodeBody, NodeId, OutPort,
    ParamTarget, PitchSpec, Project, ResolvedSection, SignalKind, TransformOp, TransposeMode,
    WireId, WirePayload,
};
use cadence_core::music::{euclidean_hit, NeoRiemannianOp};
use std::collections::{BTreeMap, BTreeSet};

/// Maximum parameter chips projected directly onto a Starfield card faceplate.
const MAX_CARD_PARAM_CHIPS: usize = 3;
/// Number of samples evaluated for resting/Hero Starfield card faceplate sparklines.
const FACEPLATE_SPARKLINE_BINS: usize = 24;
/// Minimum normalized delta between base and effective values to flag live modulation.
const MODULATION_VISIBILITY_EPS: f32 = 1e-4;

/// Authoritative mini-visual data rendered on a Starfield node card faceplate.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum StarfieldFaceplate {
    #[default]
    None,
    /// Normalized `[0.0, 1.0]` analytical curve (EQ, Filter, Env, LFO, Curve, Drive, VCO, Delay/Reverb taps).
    Curve(Vec<f32>),
    /// Live stereo meter bars (`[0.0, 1.0]` normalized peak & RMS; `[0.0, 0.0]` when stopped/silent).
    StereoMeter {
        peak: [f32; 2],
        rms: [f32; 2],
        hot: bool,
        clipped: bool,
    },
    /// Macro dial value (`0.0..=1.0`) and outgoing modulation target amounts (`-1.0..=1.0`).
    MacroDial {
        value_norm: f32,
        bipolar: bool,
        target_amounts: Vec<f32>,
    },
    /// Downsampled sample waveform peaks (`[0.0, 1.0]`) and slice fractions (`empty: true` if no path loaded).
    Waveform {
        peaks: Vec<f32>,
        slices: Vec<f32>,
        empty: bool,
    },
    /// Authored note pills `(start_frac, width_frac, pitch_norm)` (`0.0 = low, 1.0 = high`).
    Notes { spans: Vec<(f32, f32, f32)> },
    /// Orbital ring diagram (`rings`: concentric rings, `hits`: normalized `0.0..1.0` angles, `playhead`: optional `0.0..1.0`).
    Orbit {
        rings: u8,
        hits: Vec<f32>,
        playhead: Option<f32>,
    },
    /// Multi-hop evaluated event preview `(step_frac, pitch_norm)` for `Transform` / `Variation` / `Split`.
    TransformPreview { events: Vec<(f32, f32)> },
}

/// Live playback & pass progression projected onto Column 0 West `§ SCORE` Section cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SectionProgressView {
    /// Local `0.0..=1.0` playhead sweep along the active Section card floor (when active).
    pub active_fraction: Option<f32>,
    /// Number of visits to this Section already completed earlier in the current song pass.
    pub completed_passes: u8,
    /// 1-based active pass index if the playhead is currently inside this Section.
    pub active_pass: Option<u8>,
    /// Total visits to this Section across the unrolled `ScoreTimeline`.
    pub total_passes: u8,
}

/// Three-state live progression state for Column 0 `§ SCORE` transition wires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreWireState {
    /// Exact outgoing wire the playhead will follow at the end of the current Section span.
    NextExit,
    /// Scheduled to be traversed at least once later in the unrolled song.
    Upcoming,
    /// Already spent for the rest of this song pass (or never reached).
    Exhausted,
}

/// Live traversal state & remaining-follow count for a Column 0 `§ SCORE` transition wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoreWireProgress {
    pub state: ScoreWireState,
    /// Number of times this wire will still be followed from the current span onward.
    pub remaining_follows: u8,
    /// Total times this wire is followed across the unrolled `ScoreTimeline`.
    pub total_follows: u8,
}

/// Single node or folded-group card projected into [`StarfieldView`].
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldNodeView {
    pub endpoint: ClusterEndpoint,
    pub rank: CausalRank,
    pub sub_col: u8,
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
    /// Count of unmuted downstream `Events` / `Control` consumers on Material nodes (`Notes`, `Euclidean`, `Curve`, `Transform`).
    /// When `>= 2`, the Starfield renders a `×N` shared-Material badge.
    pub shared_consumer_count: usize,
    /// Authoritative mini-visual data projected from real graph/DSP/telemetry state.
    pub faceplate: StarfieldFaceplate,
    /// Live Section progress sweep & pass-count dots for Column 0 `Section` cards.
    pub section_progress: Option<SectionProgressView>,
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
    /// Parametric `t` along the cubic Bezier where summary pills anchor (`0.28` for `Activate`, `0.50` default).
    pub label_t: f32,
    pub corridor_px: f32,
    pub collapsed: bool,
    pub rank_span: u8,
    pub muted: bool,
    pub is_focused: bool,
    pub is_illuminated: bool,
    pub summary: Option<String>,
    pub pulse: f32,
    /// Live 3-state progression (`NextExit`, `Upcoming`, `Exhausted`) for Column 0 Score wires.
    pub score_progress: Option<ScoreWireProgress>,
}

/// Translucent dashed enclosure halo around an unfolded [`cadence_core::graph::Group`]
/// in the Starfield Map, with a clickable `− <Group>` fold chip.
#[derive(Clone, Debug, PartialEq)]
pub struct StarfieldGroupHaloView {
    pub group_id: GroupId,
    pub name: String,
    pub domain: SignalKind,
    pub rect: LayoutRect,
    pub member_count: usize,
    pub poly_voices: Option<u8>,
    pub is_ephemeral_peek: bool,
}

/// Complete Stationary Derived 6-Column Causal Starfield frame projection.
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
    pub group_halos: Vec<StarfieldGroupHaloView>,
    pub broadcast_collapsed_count: usize,
    pub flash_active: bool,
    pub flash_prefix: Option<char>,
    pub ephemeral_unfolded_groups: Vec<GroupId>,
    pub transport_active: bool,
    pub beat_phase: f32,
    pub mix_focus: bool,
}

/// Lightweight anchored Inline Event Provenance card (`Catch ⇧C`) powered by
/// multi-hop [`cadence_core::eval::evaluate_events_window_with_provenance`].
#[derive(Clone, Debug, PartialEq)]
pub struct InlineProvenanceView {
    pub node_id: NodeId,
    pub node_name: String,
    pub root_id: Option<NodeId>,
    pub root_name: Option<String>,
    /// Upstream-to-target chain labels (`["Chord Motif", "Arp 1/16"]`).
    pub chain: Vec<String>,
    /// Normalized `(start_frac, dur_frac, pitch_norm)` events from Root Input (`A`).
    pub root_events: Vec<(f32, f32, f32)>,
    /// Normalized `(start_frac, dur_frac, pitch_norm)` events from Evaluated Output (`B`).
    pub output_events: Vec<(f32, f32, f32)>,
    pub root_event_count: usize,
    pub output_event_count: usize,
    pub shared_consumers: usize,
    pub can_freeze: bool,
    pub compare_root_a: bool,
}

/// Windowed `1.75 px` domain-colored voice micro-lane inside one [`ArrangementSpanView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangementSliverView {
    pub node_id: NodeId,
    pub label: String,
    pub domain: SignalKind,
    pub height_px: f32,
    /// Consistent song-wide micro-lane row index (`0..lane_count`).
    pub lane_index: u8,
    /// Total micro-lane rows active across the song (`1..=5`).
    pub lane_count: u8,
    /// Start fraction (`0.0..=1.0`) of this part's active window inside the pass.
    pub start_frac: f32,
    /// End fraction (`0.0..=1.0`) of this part's active window inside the pass.
    pub end_frac: f32,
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

/// One of the 3 non-redundant Corner Moons (`TR`, `BL`, `BR`).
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
    pub swing_norm: f32,
    pub beat_phase: f32,
}

/// Three non-redundant Corner Moons (`Alt+1..3` / `Tab`): `TR` Tonnetz, `BL` Downstream, `BR` Macros.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerMoonsView {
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

    // Assign consistent song-wide micro-lane indices (`0..lane_count`) ordered by musical role
    // so each voice occupies the exact same horizontal track across all unrolled passes.
    const MAX_RIBBON_LANES: usize = 5;
    let mut role_order: BTreeMap<NodeId, (u8, NodeId)> = BTreeMap::new();
    for sp in &timeline.spans {
        for part in &sp.active_parts {
            role_order
                .entry(part.node_id)
                .or_insert((part_role_lane_rank(part.role), part.node_id));
        }
    }
    let mut sorted_part_ids: Vec<(u8, NodeId)> = role_order.into_values().collect();
    sorted_part_ids.sort_unstable();
    let lane_of_part: BTreeMap<NodeId, u8> = sorted_part_ids
        .iter()
        .enumerate()
        .map(|(i, &(_, nid))| (nid, (i % MAX_RIBBON_LANES) as u8))
        .collect();
    let lane_count = sorted_part_ids.len().clamp(1, MAX_RIBBON_LANES) as u8;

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
            let span_steps = sp.steps.max(1) as f32;
            let slivers = sp
                .active_parts
                .iter()
                .map(|part| {
                    let domain = project
                        .graph
                        .node(part.node_id)
                        .map_or_else(|| part_role_domain(part.role), |n| body_domain(&n.body));
                    let (start_frac, end_frac) = sp
                        .resolved
                        .active_windows
                        .get(&part.node_id)
                        .copied()
                        .map_or((0.0_f32, 1.0_f32), |(s, e)| {
                            let sf = (f32::from(s) / span_steps).clamp(0.0, 1.0);
                            let ef = (f32::from(e) / span_steps).clamp(sf, 1.0);
                            (sf, ef)
                        });
                    ArrangementSliverView {
                        node_id: part.node_id,
                        label: part.name.clone(),
                        domain,
                        height_px: RIBBON_SLIVER_HEIGHT_PX,
                        lane_index: lane_of_part.get(&part.node_id).copied().unwrap_or(0),
                        lane_count,
                        start_frac,
                        end_frac,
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
fn part_role_lane_rank(role: PartRole) -> u8 {
    match role {
        PartRole::Rhythm => 0,
        PartRole::Bass => 1,
        PartRole::Harmony => 2,
        PartRole::Lead => 3,
        PartRole::Transform => 4,
        PartRole::Modulation => 5,
    }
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

fn count_shared_material_consumers(project: &Project, nid: NodeId, body: &NodeBody) -> usize {
    if !matches!(
        body,
        NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Curve(_)
            | NodeBody::Transform(_)
            | NodeBody::Variation(_)
    ) {
        return 0;
    }
    let mut consumers = BTreeSet::new();
    for w in project.graph.wires().values() {
        if w.muted
            || w.from.0 != nid
            || matches!(w.payload, WirePayload::Score(_) | WirePayload::Activate(_))
        {
            continue;
        }
        if project.graph.node(w.to.0).is_some_and(|dst| !dst.muted) {
            consumers.insert((w.to.0, w.to.1));
        }
    }
    consumers.len()
}

#[inline]
fn body_supports_faceplate_sparkline(body: &NodeBody) -> bool {
    matches!(
        body,
        NodeBody::Curve(_)
            | NodeBody::Env(_)
            | NodeBody::Filter(_)
            | NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_)
            | NodeBody::Chorus(_)
            | NodeBody::Vco(_)
            | NodeBody::Resonator(_)
            | NodeBody::Noise(_)
            | NodeBody::Lfo(_)
            | NodeBody::Vca(_)
    )
}

fn pitch_spec_approx_midi(pitch: &PitchSpec) -> f32 {
    match pitch {
        PitchSpec::Midi(m) => f32::from(*m),
        PitchSpec::Degree {
            degree,
            accidental,
            octave,
            ..
        } => {
            60.0 + f32::from(*octave) * 12.0 + f32::from(*degree - 1) * 2.0 + f32::from(*accidental)
        }
        PitchSpec::Trigger => 60.0,
    }
}

fn eval_pitch_approx_midi(pitch: &EvalPitch) -> f32 {
    match pitch {
        EvalPitch::Midi(m) => f32::from(*m),
        EvalPitch::Degree {
            degree,
            accidental,
            semitone_offset,
            ..
        } => {
            60.0 + f32::from(*degree - 1) * 2.0
                + f32::from(*accidental)
                + f32::from(*semitone_offset)
        }
        EvalPitch::Voices(vs) => vs.first().copied().map(f32::from).unwrap_or(60.0),
        EvalPitch::Chord(ch) => ch.first().map(eval_pitch_approx_midi).unwrap_or(60.0),
        EvalPitch::Trigger => 60.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_starfield_faceplate(
    app: &App,
    project: &Project,
    nid: NodeId,
    timeline: &ScoreTimeline,
    transport_active: bool,
    cur_step: u64,
    step_frac: f32,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> StarfieldFaceplate {
    let Some(node) = project.graph.node(nid) else {
        return StarfieldFaceplate::None;
    };
    if body_supports_faceplate_sparkline(&node.body) {
        return StarfieldFaceplate::Curve(eval_faceplate_sparkline(
            project,
            nid,
            FACEPLATE_SPARKLINE_BINS,
            eval_ctx,
        ));
    }
    match &node.body {
        NodeBody::Bus(_) => {
            if let Some(m) = telemetry.bus_meters.get(&nid) {
                StarfieldFaceplate::StereoMeter {
                    peak: [
                        meter_level_to_norm(m.output_peak[0]),
                        meter_level_to_norm(m.output_peak[1]),
                    ],
                    rms: [
                        meter_level_to_norm(m.output_rms[0]),
                        meter_level_to_norm(m.output_rms[1]),
                    ],
                    hot: m.hot || m.output_peak[0] > 1.0 || m.output_peak[1] > 1.0,
                    clipped: m.clipped,
                }
            } else {
                StarfieldFaceplate::StereoMeter {
                    peak: [0.0, 0.0],
                    rms: [0.0, 0.0],
                    hot: false,
                    clipped: false,
                }
            }
        }
        NodeBody::Macro(mac) => {
            let base = mac.value.clamp(0.0, 1.0);
            let value_norm = resolve_live_param_norm(
                &project.graph,
                ParamTarget::node(nid, MacroSpec::PARAM_VALUE),
                eval_ctx,
            )
            .unwrap_or(base)
            .clamp(0.0, 1.0);
            let target_amounts = project
                .graph
                .wires()
                .values()
                .filter(|w| !w.muted && w.from.0 == nid)
                .take(6)
                .map(|w| match w.payload {
                    WirePayload::Signal { amount, .. } => amount.clamp(-1.0, 1.0),
                    _ => 1.0,
                })
                .collect();
            StarfieldFaceplate::MacroDial {
                value_norm,
                bipolar: mac.bipolar,
                target_amounts,
            }
        }
        NodeBody::Sampler(sm) => {
            let empty = sm.path.is_none();
            if let Some(buf) = app.sample_buffer(nid) {
                let target_bins = 28usize;
                let peaks = if buf.peaks.is_empty() {
                    Vec::new()
                } else {
                    (0..target_bins)
                        .map(|i| {
                            let start = (i * buf.peaks.len()) / target_bins;
                            let end = (((i + 1) * buf.peaks.len()) / target_bins)
                                .max(start + 1)
                                .min(buf.peaks.len());
                            buf.peaks[start..end]
                                .iter()
                                .fold(0.0_f32, |acc, &(mn, mx)| acc.max(mn.abs()).max(mx.abs()))
                                .clamp(0.0, 1.0)
                        })
                        .collect()
                };
                let denom = buf.frames.max(1) as f32;
                let slices = sm
                    .slices
                    .iter()
                    .take(12)
                    .map(|sl| (sl.frame as f32 / denom).clamp(0.0, 1.0))
                    .collect();
                StarfieldFaceplate::Waveform {
                    peaks,
                    slices,
                    empty,
                }
            } else {
                StarfieldFaceplate::Waveform {
                    peaks: Vec::new(),
                    slices: Vec::new(),
                    empty,
                }
            }
        }
        NodeBody::Notes(ns) => {
            if ns.events.is_empty() {
                return StarfieldFaceplate::Notes { spans: Vec::new() };
            }
            let period_ticks = (f32::from(ns.length_bars.max(1))
                * project.meta.time_signature.ticks_per_bar() as f32)
                .max(1.0);
            let mut raw_spans: Vec<(f32, f32, f32)> = Vec::new();
            for ev in &ns.events {
                let u0 = (ev.start_tick as f32 / period_ticks).clamp(0.0, 0.96);
                let uw = (ev.dur_tick as f32 / period_ticks).clamp(0.03, 1.0 - u0);
                for p in &ev.notes {
                    if raw_spans.len() >= 24 {
                        break;
                    }
                    raw_spans.push((u0, uw, pitch_spec_approx_midi(p)));
                }
                if raw_spans.len() >= 24 {
                    break;
                }
            }
            if raw_spans.is_empty() {
                return StarfieldFaceplate::Notes { spans: Vec::new() };
            }
            let lo = raw_spans
                .iter()
                .map(|&(_, _, p)| p)
                .fold(f32::INFINITY, f32::min)
                - 2.0;
            let hi = raw_spans
                .iter()
                .map(|&(_, _, p)| p)
                .fold(f32::NEG_INFINITY, f32::max)
                + 2.0;
            let span_p = (hi - lo).max(4.0);
            let spans = raw_spans
                .into_iter()
                .map(|(u0, uw, p)| (u0, uw, ((p - lo) / span_p).clamp(0.0, 1.0)))
                .collect();
            StarfieldFaceplate::Notes { spans }
        }
        NodeBody::Euclidean(euc) => {
            let steps = euc.steps.max(1);
            let mut hits = Vec::new();
            for step in 0..steps {
                if euclidean_hit(
                    u16::from(euc.pulses),
                    u16::from(steps),
                    i16::from(euc.rotate),
                    i64::from(step),
                ) {
                    hits.push(f32::from(step) / f32::from(steps));
                }
            }
            let playhead = transport_active.then(|| {
                (((cur_step % u64::from(steps)) as f32 + step_frac) / f32::from(steps))
                    .clamp(0.0, 1.0)
            });
            StarfieldFaceplate::Orbit {
                rings: if euc.pulses > 0 { 1 } else { 0 },
                hits,
                playhead,
            }
        }
        NodeBody::Section(_) => {
            let resolved = project.resolve_section(nid).ok();
            let active_count = resolved.as_ref().map_or(0, |r| r.active_nodes.len());
            let sec_steps = resolved
                .as_ref()
                .map_or(16.0, |r| {
                    f64::from(r.bars.max(1)) * (r.time_signature.steps_per_bar().max(1) as f64)
                })
                .max(1.0);
            let mut hits = Vec::new();
            if let Some(res) = &resolved {
                for &part_id in res.active_nodes.iter().take(4) {
                    if let Ok(prov) = evaluate_events_window_with_provenance(
                        project,
                        Some(nid),
                        None,
                        part_id,
                        0.0,
                        sec_steps,
                    ) {
                        for ev in prov.outputs.iter().take(8) {
                            let frac = (ev.step_pos / sec_steps) as f32;
                            if (0.0..1.0).contains(&frac) && hits.len() < 16 {
                                hits.push(frac);
                            }
                        }
                    }
                }
            }
            let playhead = transport_active
                .then(|| timeline.span_at_step(cur_step))
                .flatten()
                .filter(|sp| sp.section_id == nid)
                .map(|sp| {
                    let len = sp.end_step().saturating_sub(sp.start_step).max(1) as f32;
                    let rel = cur_step.saturating_sub(sp.start_step) as f32 + step_frac;
                    (rel / len).clamp(0.0, 1.0)
                });
            StarfieldFaceplate::Orbit {
                rings: active_count.min(4) as u8,
                hits,
                playhead,
            }
        }
        NodeBody::Transform(_) | NodeBody::Variation(_) | NodeBody::Split(_) => {
            let events = evaluate_events_window_with_provenance(
                project,
                Some(app.nav.active_section),
                None,
                nid,
                0.0,
                16.0,
            )
            .map(|prov| {
                if prov.outputs.is_empty() {
                    return Vec::new();
                }
                let win = prov.window_steps.max(1.0) as f32;
                let pitches: Vec<f32> = prov
                    .outputs
                    .iter()
                    .take(24)
                    .map(|e| eval_pitch_approx_midi(&e.pitch))
                    .collect();
                let lo = pitches.iter().copied().fold(f32::INFINITY, f32::min) - 2.0;
                let hi = pitches.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 2.0;
                let span_p = (hi - lo).max(4.0);
                prov.outputs
                    .iter()
                    .take(24)
                    .zip(pitches)
                    .map(|(ev, p)| {
                        (
                            (ev.step_pos as f32 / win).clamp(0.0, 0.98),
                            ((p - lo) / span_p).clamp(0.0, 1.0),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
            StarfieldFaceplate::TransformPreview { events }
        }
        _ => StarfieldFaceplate::None,
    }
}

/// Project [`StarfieldLayout`] into immutable [`StarfieldView`].
#[allow(clippy::too_many_arguments)]
pub(super) fn build_starfield_view(
    app: &App,
    project: &Project,
    layout: &StarfieldLayout,
    timeline: &ScoreTimeline,
    illuminated_nodes: &BTreeSet<NodeId>,
    flash_tags: &BTreeMap<ClusterEndpoint, String>,
    flash_active: bool,
    flash_prefix: Option<char>,
    transport_active: bool,
    cur_step: u64,
    step_frac: f32,
    beat_phase: f32,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> StarfieldView {
    let active_span_idx = timeline.span_at_step(cur_step).map(|s| s.index);
    let wrapped_step = if timeline.total_steps > 0 {
        (cur_step % timeline.total_steps) as f32 + step_frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let effective_span_idx = active_span_idx.unwrap_or(0);

    // When a Macro sculpt petal is active in an open Radial (`g m`), illuminate the Macro node
    // and all its downstream modulation rays & destinations directly on the Starfield!
    let mut macro_lit: BTreeSet<NodeId> = BTreeSet::new();
    let mut active_macro_source: Option<NodeId> = None;
    if let Some(rad) = app.modals.radial() {
        if let Some(petal) = rad.active_petal() {
            if let crate::radial::PetalRole::Sculpt {
                target: crate::radial::SculptTarget::Param(ParamTarget::Node { node, .. }),
                ..
            } = petal.role
            {
                if matches!(
                    project.graph.node(node).map(|n| &n.body),
                    Some(NodeBody::Macro(_))
                ) {
                    active_macro_source = Some(node);
                    macro_lit.insert(node);
                    for w in project.graph.wires().values() {
                        if !w.muted && w.from.0 == node {
                            macro_lit.insert(w.to.0);
                        }
                    }
                }
            }
        }
    }

    let nodes: Vec<StarfieldNodeView> = layout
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
                let params = project_node_param_chips(project, nid, eval_ctx, &app.filter_grooves);
                let summary_line =
                    format_starfield_node_summary(project, nid, &kind_label, &params);
                let shared_consumer_count = node.map_or(0, |n| {
                    count_shared_material_consumers(project, nid, &n.body)
                });
                let faceplate = build_starfield_faceplate(
                    app,
                    project,
                    nid,
                    timeline,
                    transport_active,
                    cur_step,
                    step_frac,
                    eval_ctx,
                    telemetry,
                );
                let section_progress = if sn.rank == CausalRank::Score {
                    let mut total_passes = 0_u8;
                    let mut completed_passes = 0_u8;
                    let mut active_pass = None;
                    let mut active_fraction = None;
                    for sp in &timeline.spans {
                        if sp.section_id == nid {
                            total_passes = total_passes.saturating_add(1);
                            if active_span_idx == Some(sp.index) {
                                active_pass = Some(sp.pass);
                                if (transport_active || cur_step > 0) && sp.steps > 0 {
                                    let local =
                                        (wrapped_step - sp.start_step as f32) / sp.steps as f32;
                                    active_fraction = Some(local.clamp(0.0, 1.0));
                                }
                            } else if sp.index < effective_span_idx
                                && (transport_active || cur_step > 0)
                            {
                                completed_passes = completed_passes.saturating_add(1);
                            }
                        }
                    }
                    Some(SectionProgressView {
                        active_fraction,
                        completed_passes,
                        active_pass,
                        total_passes,
                    })
                } else {
                    None
                };
                StarfieldNodeView {
                    endpoint: sn.endpoint,
                    rank: sn.rank,
                    sub_col: sn.sub_col,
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
                    is_illuminated: illuminated_nodes.contains(&nid) || macro_lit.contains(&nid),
                    flash_tag: flash_tags.get(&sn.endpoint).cloned(),
                    params,
                    activity: telemetry.node_activity.get(&nid).copied().unwrap_or(0.0),
                    lens_kind: node.map(|n| lens_kind_for_body(&n.body)),
                    shared_consumer_count,
                    faceplate,
                    section_progress,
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
                let is_illuminated = group.is_some_and(|g| {
                    g.members
                        .iter()
                        .any(|m| illuminated_nodes.contains(m) || macro_lit.contains(m))
                });
                let muted = group.is_some_and(|g| {
                    g.output.muted
                        || (!g.members.is_empty()
                            && g.members
                                .iter()
                                .all(|&m| project.graph.node(m).is_some_and(|n| n.muted)))
                });
                let solo = group.is_some_and(|g| {
                    g.output.solo
                        || g.members
                            .iter()
                            .any(|&m| project.graph.node(m).is_some_and(|n| n.solo))
                });
                let activity = group.map_or(0.0, |g| {
                    g.members.iter().fold(0.0_f32, |acc, m| {
                        acc.max(telemetry.node_activity.get(m).copied().unwrap_or(0.0))
                    })
                });
                let faceplate = group
                    .and_then(|g| {
                        g.members.iter().find_map(|&m| {
                            let fp = build_starfield_faceplate(
                                app,
                                project,
                                m,
                                timeline,
                                transport_active,
                                cur_step,
                                step_frac,
                                eval_ctx,
                                telemetry,
                            );
                            (!matches!(fp, StarfieldFaceplate::None)).then_some(fp)
                        })
                    })
                    .unwrap_or(StarfieldFaceplate::None);
                let mut group_params: Vec<ParamChipView> = Vec::new();
                if let Some(g) = group {
                    for (_, pin_label, member_nid, param_id) in
                        g.macro_pins.iter().take(MAX_CARD_PARAM_CHIPS)
                    {
                        if let Some(m_node) = project.graph.node(*member_nid) {
                            if let Some(spec) = m_node.body.param_spec(*param_id) {
                                let target = ParamTarget::node(*member_nid, *param_id);
                                let base_norm = m_node
                                    .body
                                    .read_param_norm(*param_id)
                                    .unwrap_or(spec.default_norm);
                                let eff_norm =
                                    resolve_live_param_norm(&project.graph, target, eval_ctx)
                                        .unwrap_or(base_norm);
                                let value_text = format_param_value_with_grooves(
                                    project,
                                    target,
                                    spec.scale,
                                    eff_norm,
                                    &app.filter_grooves,
                                );
                                group_params.push(ParamChipView {
                                    param_id: *param_id,
                                    label: pin_label.clone(),
                                    value_text,
                                    base_norm,
                                    effective_norm: eff_norm,
                                    default_norm: spec.default_norm,
                                    bipolar: spec.scale.is_bipolar(),
                                    modulated: (eff_norm - base_norm).abs()
                                        > MODULATION_VISIBILITY_EPS,
                                });
                            }
                        }
                    }
                    if group_params.is_empty() {
                        if let Some(primary) = crate::nav::primary_group_member(&project.graph, gid)
                        {
                            group_params = project_node_param_chips(
                                project,
                                primary,
                                eval_ctx,
                                &app.filter_grooves,
                            );
                        }
                    }
                }
                let summary_line = if let Some(first) = group_params.first() {
                    if param_value_carries_label(&first.label, &first.value_text) {
                        format!(
                            "{} · {}",
                            first.value_text,
                            crate::sheet::pluralize(member_count, "node", "nodes")
                        )
                    } else {
                        format!(
                            "{} {} · {}",
                            first.label,
                            first.value_text,
                            crate::sheet::pluralize(member_count, "node", "nodes")
                        )
                    }
                } else {
                    format!(
                        "{kind_label} · {}",
                        crate::sheet::pluralize(member_count, "node", "nodes")
                    )
                };
                StarfieldNodeView {
                    endpoint: sn.endpoint,
                    rank: sn.rank,
                    sub_col: sn.sub_col,
                    world_x: sn.world_x,
                    world_y: sn.world_y,
                    rect: sn.projected_rect(),
                    title,
                    kind_label,
                    summary_line,
                    domain: sn.domain,
                    muted,
                    solo,
                    group_badge: Some("⊞ GRP".into()),
                    is_hero: sn.is_hero,
                    is_focused: sn.is_focused,
                    is_active_context: sn.is_active_context,
                    is_illuminated,
                    flash_tag: flash_tags.get(&sn.endpoint).cloned(),
                    params: group_params,
                    activity,
                    lens_kind: None,
                    shared_consumer_count: 0,
                    faceplate,
                    section_progress: None,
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
            let from_lit = match sw.from {
                ClusterEndpoint::Node(n) => {
                    illuminated_nodes.contains(&n) || macro_lit.contains(&n)
                }
                ClusterEndpoint::FoldedGroup(gid) => project.graph.group(gid).is_some_and(|g| {
                    g.members
                        .iter()
                        .any(|m| illuminated_nodes.contains(m) || macro_lit.contains(m))
                }),
            };
            let to_lit = match sw.to {
                ClusterEndpoint::Node(n) => {
                    illuminated_nodes.contains(&n) || macro_lit.contains(&n)
                }
                ClusterEndpoint::FoldedGroup(gid) => project.graph.group(gid).is_some_and(|g| {
                    g.members
                        .iter()
                        .any(|m| illuminated_nodes.contains(m) || macro_lit.contains(m))
                }),
            };
            let is_macro_ray = active_macro_source
                .is_some_and(|mac| sw.from == ClusterEndpoint::Node(mac) && to_lit);
            let is_illuminated = (from_lit && to_lit) || is_macro_ray;
            let score_progress = if sw.route_kind == WireRouteKind::ScoreRoadmap {
                let total_follows = timeline
                    .spans
                    .iter()
                    .filter(|sp| sp.exit_wire_id == Some(sw.wire_id))
                    .count() as u8;
                let remaining_follows =
                    timeline.spans.get(effective_span_idx..).map_or(0, |tail| {
                        tail.iter()
                            .filter(|sp| sp.exit_wire_id == Some(sw.wire_id))
                            .count() as u8
                    });
                let is_next_exit = timeline
                    .spans
                    .get(effective_span_idx)
                    .is_some_and(|sp| sp.exit_wire_id == Some(sw.wire_id));
                let state = if is_next_exit {
                    ScoreWireState::NextExit
                } else if remaining_follows > 0 {
                    ScoreWireState::Upcoming
                } else {
                    ScoreWireState::Exhausted
                };
                Some(ScoreWireProgress {
                    state,
                    remaining_follows,
                    total_follows,
                })
            } else {
                None
            };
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
                label_t: sw.label_t,
                corridor_px: sw.corridor_px,
                collapsed: sw.collapsed,
                rank_span: sw.rank_span,
                muted: sw.muted,
                is_focused: sw.from == layout.focus_id || sw.to == layout.focus_id,
                is_illuminated,
                summary: sw.summary.clone(),
                pulse,
                score_progress,
            }
        })
        .collect();

    let mut group_halos: Vec<StarfieldGroupHaloView> = Vec::new();
    for (&gid, group) in project.graph.groups() {
        if app.starfield.is_group_folded_in_view(group) || group.members.is_empty() {
            continue;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut domain = SignalKind::Audio;
        let mut count = 0_usize;
        for n in &nodes {
            if let Some(nid) = n.endpoint.as_node() {
                if group.members.contains(&nid) {
                    min_x = min_x.min(n.rect.x);
                    min_y = min_y.min(n.rect.y);
                    max_x = max_x.max(n.rect.right());
                    max_y = max_y.max(n.rect.bottom());
                    domain = n.domain;
                    count += 1;
                }
            }
        }
        if count > 0 && min_x.is_finite() {
            let pad_x = 16.0;
            let pad_top = 28.0;
            let pad_bot = 12.0;
            let poly_voices = match group.scope {
                GroupScope::Poly { voices, .. } => Some(voices),
                GroupScope::Visual => None,
            };
            group_halos.push(StarfieldGroupHaloView {
                group_id: gid,
                name: group.name.clone(),
                domain,
                rect: LayoutRect {
                    x: min_x - pad_x,
                    y: min_y - pad_top,
                    w: (max_x - min_x) + pad_x * 2.0,
                    h: (max_y - min_y) + pad_top + pad_bot,
                },
                member_count: count,
                poly_voices,
                is_ephemeral_peek: app.starfield.ephemeral_unfolded_groups.contains(&gid),
            });
        }
    }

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
        group_halos,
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
        mix_focus: app.starfield.mix_focus,
    }
}

/// Walk upstream single-parent event provenance from `node_id` back to the root material source.
pub(crate) fn resolve_provenance_chain(project: &Project, node_id: NodeId) -> Vec<NodeId> {
    let mut rev_chain = vec![node_id];
    let mut cur = node_id;
    let mut visited = BTreeSet::new();
    visited.insert(cur);
    for _ in 0..8 {
        let Some(up) = project
            .graph
            .wires()
            .values()
            .find(|w| {
                !w.muted
                    && w.to.0 == cur
                    && matches!(
                        w.to.1,
                        cadence_core::graph::InPort::MainIn
                            | cadence_core::graph::InPort::Events
                            | cadence_core::graph::InPort::TrigIn
                    )
                    && matches!(
                        project.graph.node(w.from.0).map(|n| &n.body),
                        Some(
                            NodeBody::Notes(_)
                                | NodeBody::Euclidean(_)
                                | NodeBody::Transform(_)
                                | NodeBody::Variation(_)
                        )
                    )
            })
            .map(|w| w.from.0)
        else {
            break;
        };
        if !visited.insert(up) {
            break;
        }
        rev_chain.push(up);
        cur = up;
    }
    rev_chain.reverse();
    rev_chain
}

/// Project the lightweight anchored Inline Event Provenance card (`Catch ⇧C`).
pub(super) fn build_inline_provenance_view(
    app: &App,
    project: &Project,
    _timeline: &ScoreTimeline,
    _eval_ctx: &ControlEvalCtx<'_>,
) -> Option<InlineProvenanceView> {
    let prov_state = app.starfield.provenance?;
    let node = project.graph.node(prov_state.node_id)?;
    let chain_ids = resolve_provenance_chain(project, prov_state.node_id);
    let root_id = chain_ids
        .first()
        .copied()
        .filter(|&rid| rid != prov_state.node_id);
    let root_name = root_id.and_then(|rid| project.graph.node(rid).map(|n| n.name.clone()));
    let chain: Vec<String> = chain_ids
        .iter()
        .filter_map(|&nid| project.graph.node(nid).map(|n| n.name.clone()))
        .collect();
    let shared_consumers = root_id
        .and_then(|rid| {
            project
                .graph
                .node(rid)
                .map(|rn| count_shared_material_consumers(project, rid, &rn.body))
        })
        .unwrap_or_else(|| {
            count_shared_material_consumers(project, prov_state.node_id, &node.body)
        });
    let can_freeze = matches!(
        node.body,
        NodeBody::Transform(_) | NodeBody::Euclidean(_) | NodeBody::Variation(_)
    );

    let window_steps = 16.0_f64;
    let out_eval = evaluate_events_window_with_provenance(
        project,
        Some(app.nav.active_section),
        None,
        prov_state.node_id,
        0.0,
        window_steps,
    )
    .ok();
    let root_eval = root_id.and_then(|rid| {
        evaluate_events_window_with_provenance(
            project,
            Some(app.nav.active_section),
            None,
            rid,
            0.0,
            window_steps,
        )
        .ok()
    });

    let normalize_events =
        |events: &[cadence_core::eval::EvalEvent], win: f32| -> Vec<(f32, f32, f32)> {
            if events.is_empty() {
                return Vec::new();
            }
            let pitches: Vec<f32> = events
                .iter()
                .take(32)
                .map(|e| eval_pitch_approx_midi(&e.pitch))
                .collect();
            let lo = pitches.iter().copied().fold(f32::INFINITY, f32::min) - 2.0;
            let hi = pitches.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 2.0;
            let span = (hi - lo).max(4.0);
            events
                .iter()
                .take(32)
                .zip(pitches)
                .map(|(ev, p)| {
                    let s0 = (ev.step_pos as f32 / win).clamp(0.0, 0.96);
                    let dur = (ev.gate / win).clamp(0.03, (1.0 - s0).max(0.03));
                    let pn = ((p - lo) / span).clamp(0.0, 1.0);
                    (s0, dur, pn)
                })
                .collect()
        };

    let (output_events, output_event_count) = match &out_eval {
        Some(p) => (
            normalize_events(&p.outputs, p.window_steps.max(1.0) as f32),
            p.outputs.len(),
        ),
        None => (Vec::new(), 0),
    };
    let (root_events, root_event_count) = match &root_eval {
        Some(p) => (
            normalize_events(&p.outputs, p.window_steps.max(1.0) as f32),
            p.outputs.len(),
        ),
        None => (output_events.clone(), output_event_count),
    };

    Some(InlineProvenanceView {
        node_id: prov_state.node_id,
        node_name: node.name.clone(),
        root_id,
        root_name,
        chain,
        root_events,
        output_events,
        root_event_count,
        output_event_count,
        shared_consumers,
        can_freeze,
        compare_root_a: prov_state.compare_root_a,
    })
}

/// Project all 3 non-redundant Corner Moons (`TR` Tonnetz, `BL` Auto-Follow, `BR` Macros & Pins).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_corner_moons_view(
    app: &App,
    project: &Project,
    layout: &StarfieldLayout,
    resolved_sec: Option<&ResolvedSection>,
    beat_phase: f32,
    eval_ctx: &ControlEvalCtx<'_>,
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

    // 1. TR Moon: Live Harmony / Tonnetz with direct audible P / L / R Neo-Riemannian flips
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
    let swing_norm = PROJECT_SWING_SCALE.normalize(eff_swing);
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
        swing_norm,
        beat_phase,
    };

    // 2. BL Moon: Contextual Downstream Chain (Auto-Follow for Phrase Bloom & Waveform Lens) + Pins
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
        .filter_map(|(idx, mt)| {
            build_moon_param_item(
                project,
                mt.target,
                eval_ctx,
                &app.filter_grooves,
                bl_sel == idx,
            )
        })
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

    // 3. BR Moon: Performance Macros & Pins
    let br_sel = app.starfield.moon_item_index[MoonCorner::BottomRight.index()];
    let br_targets =
        crate::starfield::ribbon_moons::resolve_br_moon_targets(project, &app.starfield);
    let br_items: Vec<MoonControlView> = br_targets
        .into_iter()
        .enumerate()
        .filter_map(|(idx, mt)| {
            build_moon_param_item(
                project,
                mt.target,
                eval_ctx,
                &app.filter_grooves,
                br_sel == idx,
            )
        })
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
    grooves: &FilterGrooveCatalog,
    selected: bool,
) -> Option<MoonControlView> {
    match target {
        ParamTarget::Node { node, param } => {
            let n = project.graph.node(node)?;
            let spec = n.body.param_spec(param)?;
            let base =
                crate::param_ops::read_param_norm(project, target).unwrap_or(spec.default_norm);
            let eff = resolve_live_param_norm(&project.graph, target, eval_ctx).unwrap_or(base);
            let label = if matches!(n.body, NodeBody::Macro(_)) && param == MacroSpec::PARAM_VALUE {
                n.name.clone()
            } else {
                format!("{} · {}", n.name, spec.name)
            };
            Some(MoonControlView {
                label,
                value_text: format_param_value_with_grooves(
                    project, target, spec.scale, eff, grooves,
                ),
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

fn format_transform_expr(op: &TransformOp) -> String {
    match op {
        TransformOp::Transpose { amount, mode } => match mode {
            TransposeMode::Semitones => format!("{amount:+}st"),
            TransposeMode::Degrees => format!("{amount:+}deg"),
        },
        TransformOp::Fold {
            low_midi,
            high_midi,
        } => format!(
            "fold({}..{})",
            cadence_core::music::note_name(*low_midi),
            cadence_core::music::note_name(*high_midi)
        ),
        TransformOp::Arp {
            rate_div, octaves, ..
        } => {
            if *octaves > 1 {
                format!("arp(×{rate_div} · {octaves}oct)")
            } else {
                format!("arp(×{rate_div})")
            }
        }
        TransformOp::Follow { voice_lead } => {
            if *voice_lead {
                "follow(vl)".into()
            } else {
                "follow".into()
            }
        }
        TransformOp::Velocity { scale } => format!("vel {}%", (scale * 100.0).round() as i32),
        TransformOp::TimeScale { num, den } => format!("time({num}/{den})"),
        TransformOp::Swing { amount } => format!("swing {}%", (amount * 100.0).round() as i32),
        TransformOp::Rotate { steps } => format!("rot({steps:+})"),
        TransformOp::Reverse => "rev".into(),
        TransformOp::Ratchet { count, .. } => format!("ratchet(×{count})"),
        TransformOp::Degrade { prob, .. } => format!("prob {}%", (prob * 100.0).round() as i32),
        TransformOp::Every { period, op, .. } => {
            format!("every {period}: {}", format_transform_expr(op))
        }
        TransformOp::SamplePitch { offset_degrees } => {
            if *offset_degrees == 0 {
                "sample_pitch".into()
            } else {
                format!("sample_pitch({offset_degrees:+}deg)")
            }
        }
        TransformOp::Lock { .. } => "lock".into(),
        TransformOp::Mask => "mask".into(),
        TransformOp::Shape => "shape".into(),
        TransformOp::Concat => "concat".into(),
        TransformOp::Stack => "stack".into(),
        TransformOp::ExtractRhythm { .. } => "rhythm".into(),
        TransformOp::ExtractContour { .. } => "contour".into(),
    }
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
            if let Some(base_id) = sec.base_section {
                let base_name = project
                    .graph
                    .node(base_id)
                    .map_or("Base", |n| n.name.as_str());
                format!(
                    "Δ {base_name} · {} · {}",
                    crate::sheet::pluralize(usize::from(bars), "bar", "bars"),
                    format_section_bpm(bpm),
                )
            } else {
                format!(
                    "{} · {}",
                    crate::sheet::pluralize(usize::from(bars), "bar", "bars"),
                    format_section_bpm(bpm),
                )
            }
        }
        Some(NodeBody::Variation(var)) => {
            let src_name = project
                .graph
                .wires()
                .values()
                .find(|w| {
                    !w.muted && w.to.0 == nid && matches!(w.to.1, InPort::MainIn | InPort::Events)
                })
                .and_then(|w| project.graph.node(w.from.0))
                .map(|n| n.name.as_str());
            let mut tags = Vec::new();
            if var.transpose != 0 {
                tags.push(format!("{:+}st", var.transpose));
            }
            if !var.muted_ticks.is_empty() {
                tags.push(format!("-{}", var.muted_ticks.len()));
            }
            if !var.additions.is_empty() {
                tags.push(format!("+{}", var.additions.len()));
            }
            let detail = if tags.is_empty() {
                "var".to_string()
            } else {
                tags.join(" ")
            };
            match src_name {
                Some(src) => format!("Δ {src} ({detail})"),
                None => format!("Δ Variation ({detail})"),
            }
        }
        Some(NodeBody::Transform(op)) => {
            let op_expr = format_transform_expr(op);
            let src_name = project
                .graph
                .wires()
                .values()
                .find(|w| {
                    !w.muted && w.to.0 == nid && matches!(w.to.1, InPort::MainIn | InPort::Events)
                })
                .and_then(|w| project.graph.node(w.from.0))
                .map(|n| n.name.as_str());
            match src_name {
                Some(src) => format!("▸ {src} |> {op_expr}"),
                None => format!("▸ {op_expr}"),
            }
        }
        Some(NodeBody::Sampler(sm)) if sm.path.is_none() => "Sampler · Empty".into(),
        Some(NodeBody::Split(_)) => {
            let zones = project
                .graph
                .wires()
                .values()
                .filter(|w| {
                    !w.muted
                        && w.from == (nid, OutPort::Out)
                        && matches!(w.payload, WirePayload::Events(_))
                })
                .count();
            format!(
                "Split · {}",
                crate::sheet::pluralize(zones, "zone", "zones")
            )
        }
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
    grooves: &FilterGrooveCatalog,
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
        let target = ParamTarget::node(nid, spec.id);
        let (base, inherited_section_param) = match (&node.body, &resolved_section) {
            (NodeBody::Section(sec), Some(res)) => {
                let resolved_norm = sec
                    .read_resolved_param_norm(spec.id, res)
                    .unwrap_or(spec.default_norm);
                let inherited = match spec.id.0 {
                    0 => sec.bars != res.bars,
                    1 => sec.bpm.is_none(),
                    2 => sec.swing.is_none(),
                    3 => sec.capo.is_none(),
                    _ => false,
                };
                (resolved_norm, inherited)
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
            resolve_live_param_norm(&project.graph, target, eval_ctx).unwrap_or(base)
        };
        let value_text = match (&node.body, spec.id.0) {
            (NodeBody::Section(_), 0) | (NodeBody::Notes(_), 0) => {
                let bars = spec.denormalize(eff).round().max(1.0) as usize;
                crate::sheet::pluralize(bars, "bar", "bars")
            }
            (NodeBody::Section(_), 1) => format_section_bpm(f64::from(spec.denormalize(eff))),
            _ => format_param_value_with_grooves(project, target, spec.scale, eff, grooves),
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
