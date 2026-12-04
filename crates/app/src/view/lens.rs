//! Unidirectional Option A Graphic Lens view projections (`LensView`, `LensBodyView`)
//! covering all 25 [`cadence_core::graph::NodeBody`] kinds and composing
//! [`crate::leaf::dsp_eval`] directly with zero duplicated DSP math.

use super::{
    meter_level_to_norm, shared_midi_note_labels, AudioTelemetry, CurvePointView, DspParamRowView,
    DspPlotView, SliceMarkerView, SplitZoneView,
};
use crate::cluster::body_domain;
use crate::leaf::dsp_eval::{build_dsp_plot_view, eval_primary_curve, DEFAULT_CURVE_PLOT_BINS};
use crate::leaf::LeafController;
use crate::lens::{
    build_compose_continuation_view, build_lens_flash_badges, collect_bus_inline_insert_ids,
    collect_bus_mix_targets, collect_master_console_buses, collect_master_mix_targets,
    expand_note_span_midi_pitches, find_focused_span_index, is_bus_aux_send_destination,
    lens_kind_for_body, BusMixTarget, LensKind, MasterMixTarget,
};
use crate::score_walk::resolve_live_param_norm;
use crate::App;
use cadence_core::dsp::math::{db_to_lin, lin_to_db};
use cadence_core::dsp::{channel_gain_to_norm, norm_to_channel_gain, CHANNEL_GAIN_UNITY_NORM};
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{
    BusRole, BusSpec, CurveClock, CurveDomain, InPort, MacroSpec, NodeBody, NodeId, ParamId,
    ParamTarget, PitchSpec, Project, ScaleSpec, SignalKind, TransformOp, TransposeMode,
    TupletGroup, UpdatePolicy, ValueScale, WireId, WirePayload, DEFAULT_DUR_TICKS, TICKS_PER_STEP,
};
use cadence_core::music::analyze_chord;
use cadence_core::sampler::SampleLoopMode;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Controls hint rendered on `Master Out` inside the `SoundstageMacro` Lens.
pub const MASTER_OUT_CONTROLS_HINT: &str = "L / R / Ceiling";
/// Controls hint rendered on `Group` and `Return` buses inside the `SoundstageMacro` Lens.
pub const GROUP_BUS_CONTROLS_HINT: &str = "Reverb / Delay Sends";
/// Default fallback sample rate when displaying waveform rulers before sample load.
const FALLBACK_SAMPLE_RATE_HZ: u32 = 48_000;
/// Number of time-ruler ticks rendered across `WaveformSlice`.
const WAVEFORM_RULER_TICK_COUNT: usize = 5;
/// Maximum preview events shown in the `TransformDiff` input -> output stream lens.
const MAX_TRANSFORM_DIFF_PREVIEW_EVENTS: usize = 16;
/// Default Master limiter ceiling readout when no explicit `Limiter` node is patched on Master.
const DEFAULT_MASTER_CEILING_DB: f32 = -0.3;

/// Calibrated studio dBFS meter & fader scale ticks derived directly from `cadence_core::dsp`.
pub fn meter_db_scale_ticks() -> [(&'static str, f32); 7] {
    [
        ("+6", 1.0),
        ("0", CHANNEL_GAIN_UNITY_NORM),
        ("-3", channel_gain_to_norm(db_to_lin(-3.0))),
        ("-6", channel_gain_to_norm(db_to_lin(-6.0))),
        ("-12", channel_gain_to_norm(db_to_lin(-12.0))),
        ("-24", channel_gain_to_norm(db_to_lin(-24.0))),
        ("-48", channel_gain_to_norm(db_to_lin(-48.0))),
    ]
}

/// Lens-local `f`-Flash badge stamped directly over an interactive element inside `LensView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensFlashBadgeView {
    pub tag: String,
    pub target_kind: u16,
    pub target_index: u32,
    pub label: String,
    pub prefix_matched: bool,
}

/// Top-level immutable Option A Graphic Lens projection (`WorkspaceView.lens`).
#[derive(Clone, Debug, PartialEq)]
pub struct LensView {
    pub node_id: NodeId,
    pub title: String,
    pub kind: LensKind,
    pub kind_label: String,
    pub subtitle: String,
    pub active_radial_target: Option<(u16, u32)>,
    pub flash_badges: Vec<LensFlashBadgeView>,
    pub body: LensBodyView,
}

/// Orchestration entry in the `ConductorOrbit` Lens (`Section`).
#[derive(Clone, Debug, PartialEq)]
pub struct OrbitPartView {
    pub node_id: NodeId,
    pub name: String,
    pub domain: SignalKind,
    pub summary_tag: String,
    pub routing_target: String,
    pub beat_onsets: Vec<f32>,
    pub inherited: bool,
    pub suppressed: bool,
    pub muted_override: Option<bool>,
    pub phase_offset_steps: i16,
    pub transpose_semitones: i8,
    pub selected: bool,
}

/// Inactive musical material available to add to a section inside `ConductorOrbit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandbyPartView {
    pub node_id: NodeId,
    pub name: String,
    pub tag: String,
    pub domain: SignalKind,
}

/// Option A `ConductorOrbit` Lens (`NodeBody::Section`).
#[derive(Clone, Debug, PartialEq)]
pub struct ConductorOrbitLensView {
    pub section_id: NodeId,
    pub bars: u16,
    pub bpm: f64,
    pub meter_label: String,
    pub scale_label: String,
    pub capo: i8,
    pub is_segno: bool,
    pub is_coda: bool,
    pub is_fine: bool,
    pub base_section_name: Option<String>,
    pub parts: Vec<OrbitPartView>,
    pub standby_parts: Vec<StandbyPartView>,
    pub playhead_fraction: Option<f32>,
    pub pin_count: usize,
}

/// Polar melodic continuation petal (`uiopymnbr`) projected inside [`ComposeContinuationView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ComposePetalView {
    pub key: char,
    pub angle_deg: f32,
    pub label: &'static str,
    pub degree_delta: Option<i16>,
    pub preview_label: String,
    pub target_pitches: Vec<u8>,
}

/// Note-head `COMPOSE` continuation radial (`a` inside `PhraseBloom`).
#[derive(Clone, Debug, PartialEq)]
pub struct ComposeContinuationView {
    pub anchor_span_index: Option<usize>,
    pub anchor_tick: u32,
    pub anchor_midi: u8,
    pub dur_ticks: u32,
    pub dur_label: String,
    pub dotted: bool,
    pub petals: Vec<ComposePetalView>,
}

/// Sibling `Notes` ghost span overlaid softly behind the active `PhraseBloom` phrase (`b`/`B`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhraseGhostSpanView {
    pub start_tick: u32,
    pub dur_tick: u32,
    pub midi_pitch: u8,
    pub source_node: NodeId,
    pub source_name: String,
}

/// One rational `960 PPQ` polyphonic note/chord/tuplet span inside `PhraseBloom`.
#[derive(Clone, Debug, PartialEq)]
pub struct PhraseSpanView {
    pub start_tick: u32,
    pub dur_tick: u32,
    pub slot_dur_tick: u32,
    pub gate_dur_tick: u32,
    pub gate_ratio: f32,
    pub step_index: u16,
    pub notes: Vec<PitchSpec>,
    pub midi_notes: Vec<u8>,
    pub midi_pitches: Vec<u8>,
    pub chord_label: Option<String>,
    pub velocity: f32,
    pub probability: f32,
    pub ratchet: u8,
    pub slide: bool,
    pub tie_next: bool,
    pub tuplet_group: Option<TupletGroup>,
    pub locks: Vec<(ParamTarget, f32)>,
}

/// Option A `PhraseBloom` Lens (`NodeBody::Notes`, rational `960 PPQ`).
#[derive(Clone, Debug, PartialEq)]
pub struct PhraseBloomLensView {
    pub node_id: NodeId,
    pub length_bars: u16,
    pub total_ticks: u32,
    pub cursor_tick: u32,
    pub grid_ticks: u32,
    pub grid_label: &'static str,
    pub cursor_midi: u8,
    pub cursor_note_name: String,
    pub focused_span_index: Option<usize>,
    pub velocity_lane_focused: bool,
    pub compose_mode: bool,
    pub compose_radial: Option<ComposeContinuationView>,
    pub tuplet_split_prompt: bool,
    pub ghosts_visible: bool,
    pub ghost_spans: Vec<PhraseGhostSpanView>,
    pub root_pitch_class: u8,
    pub scale_pitch_classes: [bool; 12],
    pub scale_label: String,
    pub pitch_labels: Arc<Vec<String>>,
    pub spans: Vec<PhraseSpanView>,
    pub ghost_steps: Vec<(u16, NodeId)>,
    pub playhead_tick: Option<f32>,
}

/// Option A `WaveformSlice` Lens (`NodeBody::Sampler`).
#[derive(Clone, Debug, PartialEq)]
pub struct WaveformSliceLensView {
    pub node_id: NodeId,
    pub sample_label: Option<String>,
    pub sample_rate: u32,
    pub total_frames: usize,
    pub view_start: usize,
    pub view_end: usize,
    pub peaks: Vec<(f32, f32)>,
    pub overview_peaks: Vec<(f32, f32)>,
    pub ruler_ticks: Vec<(f32, String)>,
    pub sample_start: usize,
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub root_midi: u8,
    pub root_note_name: String,
    /// Controlled by `Z`/`Shift+Z` (keeping lowercase `z` strictly global Pin/Group leader).
    pub zero_snap: bool,
    pub slices: Vec<SliceMarkerView>,
    pub playheads: Vec<usize>,
}

/// Option A `PolyrhythmMatrix` Lens (`NodeBody::Euclidean`).
#[derive(Clone, Debug, PartialEq)]
pub struct PolyrhythmMatrixLensView {
    pub node_id: NodeId,
    pub steps: u8,
    pub pulses: u8,
    pub rotate: i8,
    pub active_steps: Vec<bool>,
    pub pitch_label: String,
    pub gate: f32,
    pub velocity: f32,
    pub playhead_step: Option<u8>,
}

/// Shared analytical DSP Lens payload composing [`crate::leaf::dsp_eval::build_dsp_plot_view`].
#[derive(Clone, Debug, PartialEq)]
pub struct DspLensView {
    pub node_id: NodeId,
    pub curve_samples: Vec<[f32; 2]>,
    pub live_waveform: Vec<f32>,
    pub audition_active: bool,
    pub plot: DspPlotView,
}

/// Option A `AdsrCurve` Lens (`NodeBody::Env`, `NodeBody::Curve`, `NodeBody::Lfo`).
#[derive(Clone, Debug, PartialEq)]
pub struct AdsrCurveLensView {
    pub node_id: NodeId,
    pub curve_samples: Vec<[f32; 2]>,
    pub points: Vec<CurvePointView>,
    pub selected_point: usize,
    pub clock_label: Option<String>,
    pub domain_label: Option<String>,
    pub dsp: Option<DspPlotView>,
}

/// Single incoming vs transformed event diff row inside `TransformDiffLensView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransformDiffEntryView {
    pub step: u16,
    pub input_label: String,
    pub output_label: String,
    pub changed: bool,
}

/// Option A `TransformDiff` Lens (`NodeBody::Transform`).
#[derive(Clone, Debug, PartialEq)]
pub struct TransformDiffLensView {
    pub node_id: NodeId,
    pub source_name: Option<String>,
    pub op_summary: String,
    pub params: Vec<DspParamRowView>,
    pub diffs: Vec<TransformDiffEntryView>,
}

/// Outgoing send route surfaced on Group/Return buses inside `SoundstageMacro`.
#[derive(Clone, Debug, PartialEq)]
pub struct BusSendView {
    pub wire_id: WireId,
    pub target_node: NodeId,
    pub target_name: String,
    pub target_kind: String,
    pub amount_norm: f32,
    pub amount_label: String,
    pub muted: bool,
    pub post_fader: bool,
    pub selected: bool,
}

/// Compact inline FX insert badge shown on a Bus console strip or Confluence chain.
#[derive(Clone, Debug, PartialEq)]
pub struct BusInsertBadgeView {
    pub node_id: NodeId,
    pub name: String,
    pub kind_label: String,
    pub domain: SignalKind,
    pub gr_db: f32,
    pub bypassed: bool,
    pub selected: bool,
}

/// Glowing dashed Aux FX Send arc connecting a Group Bus Medallion to a Return Bus Medallion on `Master Out`.
#[derive(Clone, Debug, PartialEq)]
pub struct MasterAuxSendArcView {
    pub wire_id: WireId,
    pub from_bus_id: NodeId,
    pub to_return_id: NodeId,
    pub amount_norm: f32,
    pub amount_label: String,
    pub pre_fader: bool,
    pub muted: bool,
}

/// Live upstream Group/Return bus strip projected inside the `Master Out` mixing lens.
#[derive(Clone, Debug, PartialEq)]
pub struct BusStripMixView {
    pub node_id: NodeId,
    pub name: String,
    pub role: BusRole,
    pub domain: SignalKind,
    pub gain_db: f32,
    pub gain_label: String,
    pub gain_norm: f32,
    pub pan: f32,
    pub width: f32,
    pub muted: bool,
    pub solo: bool,
    pub peak_l: f32,
    pub peak_r: f32,
    pub peak_hold_l: f32,
    pub peak_hold_r: f32,
    pub hot: bool,
    pub clipped: bool,
    pub send_levels: Vec<(String, f32)>,
    pub inserts: Vec<BusInsertBadgeView>,
    pub selected: bool,
}

/// Live incoming upstream voice/node pouring directly into a Group/Return bus.
#[derive(Clone, Debug, PartialEq)]
pub struct BusFeederView {
    pub wire_id: WireId,
    pub node_id: NodeId,
    pub name: String,
    pub kind_label: String,
    pub domain: SignalKind,
    pub trim_norm: f32,
    pub trim_label: String,
    pub peak: f32,
    pub muted: bool,
    pub solo: bool,
    pub selected: bool,
}

/// Macro fan-out target row inside `SoundstageMacro`.
#[derive(Clone, Debug, PartialEq)]
pub struct MacroTargetView {
    pub wire_id: WireId,
    pub target_node: NodeId,
    pub target_label: String,
    pub amount: f32,
    pub muted: bool,
}

/// Option A `SoundstageMacro` Lens (`NodeBody::Bus`, `NodeBody::Macro`, `NodeBody::Split`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum SoundstageMacroLensView {
    Bus {
        node_id: NodeId,
        role: BusRole,
        controls_hint: &'static str,
        gain_norm: f32,
        gain_label: String,
        pan_norm: f32,
        width_norm: f32,
        muted: bool,
        solo: bool,
        peak_norm: [f32; 2],
        peak_hold_norm: [f32; 2],
        hot: bool,
        clipped: bool,
        gr_db: f32,
        gr_hold_db: f32,
        ceiling_db: f32,
        stereo_correlation: f32,
        master_selected: bool,
        destination_label: Option<String>,
        sends: Vec<BusSendView>,
        bus_strips: Vec<BusStripMixView>,
        feeders: Vec<BusFeederView>,
        inserts: Vec<BusInsertBadgeView>,
        aux_send_arcs: Vec<MasterAuxSendArcView>,
        bus_feeder_counts: BTreeMap<NodeId, usize>,
    },
    Macro {
        node_id: NodeId,
        base_norm: f32,
        effective_norm: f32,
        bipolar: bool,
        value_label: String,
        targets: Vec<MacroTargetView>,
    },
    Split {
        node_id: NodeId,
        zones: Vec<SplitZoneView>,
        selected_zone: usize,
    },
}

/// Typed body variant projected inside [`LensView`].
#[derive(Clone, Debug, PartialEq)]
pub enum LensBodyView {
    ConductorOrbit(ConductorOrbitLensView),
    PhraseBloom(PhraseBloomLensView),
    WaveformSlice(WaveformSliceLensView),
    PolyrhythmMatrix(PolyrhythmMatrixLensView),
    BodeEq(DspLensView),
    AdsrCurve(AdsrCurveLensView),
    Oscilloscope(DspLensView),
    TransferGr(DspLensView),
    SpaceTapModal(DspLensView),
    TransformDiff(TransformDiffLensView),
    SoundstageMacro(SoundstageMacroLensView),
}

/// Project the active Option A Graphic Lens whenever `app.starfield.mode == WorkspaceMode::Lens`.
pub(super) fn build_lens_view(
    app: &App,
    project: &Project,
    eval_ctx: &ControlEvalCtx<'_>,
    cur_step: u64,
    step_fraction: f32,
    telemetry: &AudioTelemetry,
) -> Option<LensView> {
    let frame = app.starfield.active_lens()?;
    let node_id = frame.node_id;
    let node = project.graph.node(node_id)?;
    let kind = lens_kind_for_body(&node.body);
    let audition_active = telemetry.audition_active || app.transport.audition_node.is_some();

    let body = match kind {
        LensKind::ConductorOrbit => LensBodyView::ConductorOrbit(build_conductor_orbit_lens(
            app,
            project,
            node_id,
            cur_step,
            step_fraction,
        )?),
        LensKind::PhraseBloom => LensBodyView::PhraseBloom(build_phrase_bloom_lens(
            app,
            project,
            node_id,
            cur_step,
            step_fraction,
        )?),
        LensKind::WaveformSlice => LensBodyView::WaveformSlice(build_waveform_slice_lens(
            app, project, node_id, telemetry,
        )?),
        LensKind::PolyrhythmMatrix => LensBodyView::PolyrhythmMatrix(build_polyrhythm_lens(
            project, node_id, eval_ctx, cur_step,
        )?),
        LensKind::BodeEq => LensBodyView::BodeEq(build_dsp_lens(
            app,
            project,
            node_id,
            eval_ctx,
            telemetry,
            audition_active,
        )?),
        LensKind::AdsrCurve => LensBodyView::AdsrCurve(build_adsr_curve_lens(
            app,
            project,
            node_id,
            eval_ctx,
            telemetry,
            audition_active,
        )?),
        LensKind::Oscilloscope => LensBodyView::Oscilloscope(build_dsp_lens(
            app,
            project,
            node_id,
            eval_ctx,
            telemetry,
            audition_active,
        )?),
        LensKind::TransferGr => LensBodyView::TransferGr(build_dsp_lens(
            app,
            project,
            node_id,
            eval_ctx,
            telemetry,
            audition_active,
        )?),
        LensKind::SpaceTapModal => LensBodyView::SpaceTapModal(build_dsp_lens(
            app,
            project,
            node_id,
            eval_ctx,
            telemetry,
            audition_active,
        )?),
        LensKind::TransformDiff => {
            LensBodyView::TransformDiff(build_transform_diff_lens(app, project, node_id, eval_ctx)?)
        }
        LensKind::SoundstageMacro => LensBodyView::SoundstageMacro(build_soundstage_macro_lens(
            app, project, node_id, eval_ctx, telemetry,
        )?),
    };

    let active_radial_target = app
        .modals
        .radial()
        .is_some()
        .then_some(app.lens.active_radial_target)
        .flatten();
    let flash_badges = build_lens_flash_badges(project, app.nav.active_section, &app.lens, node_id);

    Some(LensView {
        node_id,
        title: node.name.clone(),
        kind,
        kind_label: node.body.kind_label().to_string(),
        subtitle: kind.title().to_string(),
        active_radial_target,
        flash_badges,
        body,
    })
}

fn build_conductor_orbit_lens(
    app: &App,
    project: &Project,
    section_id: NodeId,
    cur_step: u64,
    step_fraction: f32,
) -> Option<ConductorOrbitLensView> {
    let NodeBody::Section(sec) = &project.graph.node(section_id)?.body else {
        return None;
    };
    let resolved = project.resolve_section_orchestration(section_id).ok()?;
    let inherited_active: BTreeSet<NodeId> = sec
        .base_section
        .and_then(|base| project.resolve_section_orchestration(base).ok())
        .map(|r| r.active_nodes)
        .unwrap_or_default();
    let suppressed: BTreeSet<NodeId> = sec
        .deltas
        .iter()
        .filter_map(|d| match *d {
            cadence_core::graph::SectionDelta::Suppress { node } => Some(node),
            _ => None,
        })
        .collect();

    let mut all_ids: BTreeSet<NodeId> = resolved.active_nodes.clone();
    all_ids.extend(suppressed.iter().copied());
    let ids_vec: Vec<NodeId> = all_ids.iter().copied().collect();
    let sel = app
        .lens
        .orbit_selected_part
        .min(ids_vec.len().saturating_sub(1));

    let time_sig = resolved.time_signature;
    let steps_per_bar =
        u64::from(time_sig.numerator.max(1)) * (16 / u64::from(time_sig.denominator.max(1))).max(1);
    let section_steps = (steps_per_bar * u64::from(resolved.bars.max(1))).max(1);
    let playhead_fraction =
        Some((((cur_step % section_steps) as f32 + step_fraction) / section_steps as f32).fract());

    let parts = ids_vec
        .into_iter()
        .enumerate()
        .map(|(idx, nid)| {
            let phase_offset_steps = resolved.phase_offsets.get(&nid).copied().unwrap_or(0);
            let node = project.graph.node(nid);
            let domain = node.map_or(SignalKind::Events, |n| body_domain(&n.body));
            let summary_tag = orbit_part_summary_tag(node.map(|n| &n.body));
            let routing_target = orbit_part_routing_target(project, nid);
            let beat_onsets = orbit_part_beat_onsets(project, nid, time_sig, phase_offset_steps);
            OrbitPartView {
                node_id: nid,
                name: node.map_or_else(|| format!("Node {nid}"), |n| n.name.clone()),
                domain,
                summary_tag,
                routing_target,
                beat_onsets,
                inherited: inherited_active.contains(&nid),
                suppressed: suppressed.contains(&nid),
                muted_override: resolved.mute_overrides.get(&nid).copied(),
                phase_offset_steps,
                transpose_semitones: resolved.transposes.get(&nid).copied().unwrap_or(0),
                selected: idx == sel,
            }
        })
        .collect();

    let standby_parts = project
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            if all_ids.contains(&nid) {
                return None;
            }
            let is_part = matches!(
                n.body,
                NodeBody::Notes(_)
                    | NodeBody::Euclidean(_)
                    | NodeBody::Transform(_)
                    | NodeBody::Curve(_)
            );
            if !is_part {
                return None;
            }
            Some(StandbyPartView {
                node_id: nid,
                name: n.name.clone(),
                tag: orbit_part_summary_tag(Some(&n.body)),
                domain: body_domain(&n.body),
            })
        })
        .collect();

    Some(ConductorOrbitLensView {
        section_id,
        bars: resolved.bars,
        bpm: resolved.bpm,
        meter_label: format!(
            "{}/{}",
            resolved.time_signature.numerator, resolved.time_signature.denominator
        ),
        scale_label: format!(
            "{} {}",
            cadence_core::music::note_name(resolved.scale.root_midi),
            resolved.scale.label()
        ),
        capo: resolved.capo,
        is_segno: resolved.is_segno,
        is_coda: resolved.is_coda,
        is_fine: resolved.is_fine,
        base_section_name: sec
            .base_section
            .and_then(|b| project.graph.node(b))
            .map(|n| n.name.clone()),
        parts,
        standby_parts,
        playhead_fraction,
        pin_count: resolved.pins.len(),
    })
}

fn orbit_part_summary_tag(body: Option<&NodeBody>) -> String {
    match body {
        Some(NodeBody::Notes(ns)) => format!("{}b", ns.length_bars.max(1)),
        Some(NodeBody::Euclidean(eu)) => format!("{}/{}", eu.pulses, eu.steps),
        Some(NodeBody::Curve(c)) => format!("{}st", c.length_steps),
        Some(NodeBody::Transform(op)) => match op {
            TransformOp::Arp { rate_div, .. } => format!("Arp×{rate_div}"),
            TransformOp::Swing { amount } => format!("Sw {:.0}%", amount * 100.0),
            TransformOp::Transpose { amount, .. } => format!("{amount:+}st"),
            _ => "Xform".into(),
        },
        Some(other) => other.kind_label().to_string(),
        None => "Part".into(),
    }
}

fn orbit_part_routing_target(project: &Project, node_id: NodeId) -> String {
    let mut names: Vec<String> = Vec::new();
    for w in project.graph.wires().values() {
        if w.muted
            || w.from.0 != node_id
            || matches!(w.payload, WirePayload::Score(_) | WirePayload::Activate)
        {
            continue;
        }
        if let Some(dst) = project.graph.node(w.to.0) {
            if !names.iter().any(|existing| existing == &dst.name) {
                names.push(dst.name.clone());
            }
            if names.len() >= 2 {
                break;
            }
        }
    }
    if names.is_empty() {
        project.graph.node(node_id).map_or_else(
            || "Section Part".into(),
            |n| n.body.kind_label().to_string(),
        )
    } else {
        format!("→ {}", names.join(" + "))
    }
}

fn orbit_part_beat_onsets(
    project: &Project,
    node_id: NodeId,
    time_sig: cadence_core::music::TimeSignature,
    phase_offset_steps: i16,
) -> Vec<f32> {
    let Some(node) = project.graph.node(node_id) else {
        return Vec::new();
    };
    let (mut onsets, total_steps): (Vec<f32>, f32) = match &node.body {
        NodeBody::Notes(ns) => {
            let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP) as f32;
            let steps = ns.total_steps(time_sig).max(1) as f32;
            let mut v: Vec<f32> = ns
                .events
                .iter()
                .map(|ev| (ev.start_tick as f32 / total_ticks).rem_euclid(1.0))
                .collect();
            v.sort_by(f32::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            (v, steps)
        }
        NodeBody::Euclidean(eu) => {
            let steps = eu.steps.max(1);
            let v: Vec<f32> = (0..steps)
                .filter(|&s| eu.hit(i64::from(s)))
                .map(|s| f32::from(s) / f32::from(steps))
                .collect();
            (v, f32::from(steps))
        }
        NodeBody::Curve(c) => {
            let steps = f32::from(c.length_steps.max(1));
            let v: Vec<f32> = c
                .points
                .iter()
                .map(|pt| (pt.step_pos / steps).clamp(0.0, 0.999))
                .collect();
            (v, steps)
        }
        NodeBody::Transform(_) => {
            // Inherit onsets from primary upstream generator if patched; else quarter-beat pulses.
            let upstream = project.graph.wires().values().find_map(|w| {
                if !w.muted
                    && w.to.0 == node_id
                    && matches!(w.to.1, InPort::MainIn | InPort::Events)
                {
                    Some(w.from.0)
                } else {
                    None
                }
            });
            if let Some(src_id) = upstream {
                if src_id != node_id {
                    let inherited = orbit_part_beat_onsets(project, src_id, time_sig, 0);
                    if !inherited.is_empty() {
                        (inherited, 16.0)
                    } else {
                        (vec![0.0, 0.25, 0.5, 0.75], 16.0)
                    }
                } else {
                    (vec![0.0, 0.25, 0.5, 0.75], 16.0)
                }
            } else {
                (vec![0.0, 0.25, 0.5, 0.75], 16.0)
            }
        }
        _ => (vec![0.0, 0.25, 0.5, 0.75], 16.0),
    };

    if phase_offset_steps != 0 && total_steps > 0.0 {
        let shift = f32::from(phase_offset_steps) / total_steps;
        for o in &mut onsets {
            *o = (*o + shift).rem_euclid(1.0);
        }
        onsets.sort_by(f32::total_cmp);
    }
    onsets
}

fn build_phrase_bloom_lens(
    app: &App,
    project: &Project,
    node_id: NodeId,
    cur_step: u64,
    step_fraction: f32,
) -> Option<PhraseBloomLensView> {
    let NodeBody::Notes(ns) = &project.graph.node(node_id)?.body else {
        return None;
    };
    let resolved_sec = project.resolve_section(app.nav.active_section).ok();
    let scale = resolved_sec
        .as_ref()
        .map(|r| r.scale.clone())
        .unwrap_or_else(|| project.meta.scale.clone());
    let time_sig = resolved_sec
        .as_ref()
        .map(|r| r.time_signature)
        .unwrap_or(project.meta.time_signature);

    let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP);
    let length_steps = ns.total_steps(time_sig).max(1);
    let cursor_tick = app.lens.phrase_cursor_tick % total_ticks;
    let focused_span_index = find_focused_span_index(ns, cursor_tick);
    let grid_ticks = app.lens.phrase_grid_ticks.max(1);

    let spans = ns
        .events
        .iter()
        .enumerate()
        .map(|(idx, ev)| {
            let midi_pitches = expand_note_span_midi_pitches(ev, &scale);
            let midi_notes = midi_pitches.clone();
            let chord_label = (midi_pitches.len() >= 2)
                .then(|| analyze_chord(&midi_pitches).map(cadence_core::music::ChordAnalysis::name))
                .flatten();
            let next_start = ns
                .events
                .iter()
                .skip(idx + 1)
                .find_map(|nxt| (nxt.start_tick > ev.start_tick).then_some(nxt.start_tick))
                .unwrap_or(total_ticks);
            let next_gap = next_start.saturating_sub(ev.start_tick);
            let natural_slot = if ev.dur_tick == DEFAULT_DUR_TICKS && next_gap >= TICKS_PER_STEP {
                TICKS_PER_STEP
            } else {
                ev.dur_tick.max(next_gap.min(grid_ticks))
            };
            let slot_dur_tick = natural_slot.max(ev.dur_tick);
            let gate_dur_tick = ev.dur_tick;
            let gate_ratio = if ev.tie_next {
                1.0
            } else {
                (gate_dur_tick as f32 / slot_dur_tick.max(1) as f32).clamp(0.05, 1.0)
            };
            PhraseSpanView {
                start_tick: ev.start_tick,
                dur_tick: ev.dur_tick,
                slot_dur_tick,
                gate_dur_tick,
                gate_ratio,
                step_index: ev.step_index(),
                notes: ev.notes.clone(),
                midi_notes,
                midi_pitches,
                chord_label,
                velocity: ev.velocity,
                probability: ev.probability,
                ratchet: ev.ratchet,
                slide: ev.slide,
                tie_next: ev.tie_next,
                tuplet_group: ev.tuplet_group,
                locks: ev.locks.clone(),
            }
        })
        .collect();

    let compose_radial = app
        .lens
        .compose_mode
        .then(|| build_compose_continuation_view(&app.lens, ns, &scale, total_ticks));

    let mut ghost_spans = Vec::new();
    if app.lens.phrase_ghosts_visible {
        let mut sibling_ids: BTreeSet<NodeId> = project
            .resolve_section(app.nav.active_section)
            .map(|r| r.active_nodes)
            .unwrap_or_default();
        if sibling_ids.len() <= 1 {
            for (&nid, n) in project.graph.nodes() {
                if nid != node_id && matches!(n.body, NodeBody::Notes(_)) {
                    sibling_ids.insert(nid);
                }
            }
        }
        for sib_id in sibling_ids {
            if sib_id == node_id {
                continue;
            }
            let Some(sib_node) = project.graph.node(sib_id) else {
                continue;
            };
            let NodeBody::Notes(sib_ns) = &sib_node.body else {
                continue;
            };
            for ev in &sib_ns.events {
                if ev.start_tick >= total_ticks {
                    continue;
                }
                for midi_pitch in expand_note_span_midi_pitches(ev, &scale) {
                    ghost_spans.push(PhraseGhostSpanView {
                        start_tick: ev.start_tick,
                        dur_tick: ev.dur_tick.min(total_ticks.saturating_sub(ev.start_tick)),
                        midi_pitch,
                        source_node: sib_id,
                        source_name: sib_node.name.clone(),
                    });
                }
            }
        }
    }

    let root_pitch_class = scale.root_midi % 12;
    let mut scale_pitch_classes = [false; 12];
    for &iv in &scale.intervals {
        let pc = ((i16::from(root_pitch_class) + i16::from(iv)).rem_euclid(12)) as usize;
        scale_pitch_classes[pc] = true;
    }
    let scale_label = format!(
        "{} {}",
        cadence_core::music::note_name(scale.root_midi),
        scale.label()
    );
    let ghost_steps = LeafController::ghost_reference_hits(
        project,
        app.nav.active_section,
        node_id,
        length_steps,
    );
    let playhead_steps = ((cur_step % u64::from(length_steps)) as f32) + step_fraction;
    let playhead_tick = Some(playhead_steps * TICKS_PER_STEP as f32);

    Some(PhraseBloomLensView {
        node_id,
        length_bars: ns.length_bars,
        total_ticks,
        cursor_tick,
        grid_ticks: app.lens.phrase_grid_ticks,
        grid_label: app.lens.phrase_grid_label(),
        cursor_midi: app.lens.phrase_cursor_midi,
        cursor_note_name: cadence_core::music::note_name(app.lens.phrase_cursor_midi),
        focused_span_index,
        velocity_lane_focused: app.lens.phrase_velocity_lane,
        compose_mode: app.lens.compose_mode,
        compose_radial,
        tuplet_split_prompt: app.lens.tuplet_split_prompt,
        ghosts_visible: app.lens.phrase_ghosts_visible,
        ghost_spans,
        root_pitch_class,
        scale_pitch_classes,
        scale_label,
        pitch_labels: shared_midi_note_labels(),
        spans,
        ghost_steps,
        playhead_tick,
    })
}

fn build_waveform_slice_lens(
    app: &App,
    project: &Project,
    node_id: NodeId,
    telemetry: &AudioTelemetry,
) -> Option<WaveformSliceLensView> {
    let NodeBody::Sampler(sm) = &project.graph.node(node_id)?.body else {
        return None;
    };
    let sample = app.doc.sample_buffer(node_id).map(|a| a.as_ref());
    let win = app.leaf.compute_waveform_window_at(
        node_id,
        sample,
        app.lens.waveform_zoom_power,
        app.lens.waveform_pan,
    );
    let total_frames = sample.map_or(sm.sample_end, |s| s.frames);
    let sample_rate = sample
        .map(|s| s.sample_rate.max(8_000))
        .unwrap_or_else(|| telemetry.sample_rate.max(FALLBACK_SAMPLE_RATE_HZ));
    let ruler_ticks = build_ruler_ticks(win.view_start, win.view_end, sample_rate);
    let sel_slice = app
        .lens
        .selected_slice
        .min(sm.slices.len().saturating_sub(1));
    let slices = sm
        .slices
        .iter()
        .enumerate()
        .map(|(idx, sl)| SliceMarkerView {
            index: idx,
            frame: sl.frame,
            label: sl.label.clone(),
            selected: idx == sel_slice,
        })
        .collect();

    Some(WaveformSliceLensView {
        node_id,
        sample_label: sm.path.clone(),
        sample_rate,
        total_frames,
        view_start: win.view_start,
        view_end: win.view_end,
        peaks: win.peaks,
        overview_peaks: win.overview_peaks,
        ruler_ticks,
        sample_start: sm.sample_start,
        sample_end: if sm.sample_end > 0 {
            sm.sample_end
        } else {
            total_frames
        },
        loop_mode: sm.loop_mode,
        loop_start: sm.loop_start,
        loop_end: sm.loop_end,
        root_midi: sm.root_midi,
        root_note_name: cadence_core::music::note_name(sm.root_midi),
        zero_snap: app.lens.zero_snap,
        slices,
        playheads: telemetry
            .sampler_playheads
            .get(&node_id)
            .cloned()
            .unwrap_or_default(),
    })
}

fn build_polyrhythm_lens(
    project: &Project,
    node_id: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
    cur_step: u64,
) -> Option<PolyrhythmMatrixLensView> {
    let NodeBody::Euclidean(eu) = &project.graph.node(node_id)?.body else {
        return None;
    };
    let mut eff_body = NodeBody::Euclidean(*eu);
    for spec in eff_body.param_specs() {
        if spec.policy != UpdatePolicy::Structural {
            if let Some(eff) = resolve_live_param_norm(
                &project.graph,
                ParamTarget::node(node_id, spec.id),
                eval_ctx,
            ) {
                let _ = eff_body.write_param_norm(spec.id, eff);
            }
        }
    }
    let NodeBody::Euclidean(eff_eu) = eff_body else {
        return None;
    };
    let steps = eff_eu.steps.max(1);
    let active_steps = (0..steps).map(|s| eff_eu.hit(i64::from(s))).collect();
    let pitch_label = match eff_eu.pitch {
        PitchSpec::Midi(m) => cadence_core::music::note_name(m),
        PitchSpec::Degree { degree, .. } => format!("Deg {degree}"),
        PitchSpec::Trigger => "Trigger".into(),
    };
    Some(PolyrhythmMatrixLensView {
        node_id,
        steps,
        pulses: eff_eu.pulses,
        rotate: eff_eu.rotate,
        active_steps,
        pitch_label,
        gate: eff_eu.gate,
        velocity: eff_eu.velocity,
        playhead_step: Some((cur_step % u64::from(steps)) as u8),
    })
}

fn build_dsp_lens(
    app: &App,
    project: &Project,
    node_id: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
    audition_active: bool,
) -> Option<DspLensView> {
    let (curve_samples, live_waveform, plot) = build_dsp_plot_view(
        project,
        node_id,
        app.lens.selected_param,
        eval_ctx,
        telemetry,
        audition_active,
    )?;
    Some(DspLensView {
        node_id,
        curve_samples,
        live_waveform,
        audition_active,
        plot,
    })
}

fn build_adsr_curve_lens(
    app: &App,
    project: &Project,
    node_id: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
    audition_active: bool,
) -> Option<AdsrCurveLensView> {
    let node = project.graph.node(node_id)?;
    if let NodeBody::Curve(c) = &node.body {
        let curve_samples = eval_primary_curve(project, node_id, DEFAULT_CURVE_PLOT_BINS, eval_ctx);
        let sel = app
            .lens
            .selected_breakpoint
            .min(c.points.len().saturating_sub(1));
        let points = c
            .points
            .iter()
            .enumerate()
            .map(|(idx, pt)| CurvePointView {
                index: idx,
                step_pos: pt.step_pos,
                value: pt.value,
                shape: pt.shape,
                selected: idx == sel,
            })
            .collect();
        let clock_label = Some(match c.clock {
            CurveClock::Section => "Section".into(),
            CurveClock::Song => "Song".into(),
            CurveClock::Trigger => "Trigger".into(),
        });
        let domain_label = Some(match c.domain {
            CurveDomain::Unipolar => "0.0 .. +1.0".into(),
            CurveDomain::Bipolar => "-1.0 .. +1.0".into(),
            CurveDomain::Degrees => "-12 .. +12 deg".into(),
        });
        return Some(AdsrCurveLensView {
            node_id,
            curve_samples,
            points,
            selected_point: sel,
            clock_label,
            domain_label,
            dsp: None,
        });
    }

    let (curve_samples, _wave, plot) = build_dsp_plot_view(
        project,
        node_id,
        app.lens.selected_param,
        eval_ctx,
        telemetry,
        audition_active,
    )?;
    Some(AdsrCurveLensView {
        node_id,
        curve_samples,
        points: Vec::new(),
        selected_point: 0,
        clock_label: None,
        domain_label: None,
        dsp: Some(plot),
    })
}

fn build_transform_diff_lens(
    app: &App,
    project: &Project,
    node_id: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
) -> Option<TransformDiffLensView> {
    let node = project.graph.node(node_id)?;
    let NodeBody::Transform(op) = &node.body else {
        return None;
    };

    let source_wire = project.graph.wires().values().find(|w| {
        !w.muted && w.to.0 == node_id && matches!(w.to.1, InPort::MainIn | InPort::Events)
    });
    let source_node = source_wire.and_then(|w| project.graph.node(w.from.0));
    let source_name = source_node.map(|n| n.name.clone());

    let specs = node.body.param_specs();
    let sel = app.lens.selected_param.min(specs.len().saturating_sub(1));
    let params = specs
        .iter()
        .enumerate()
        .map(|(i, spec)| {
            let base = node
                .body
                .read_param_norm(spec.id)
                .unwrap_or(spec.default_norm);
            let eff = resolve_live_param_norm(
                &project.graph,
                ParamTarget::node(node_id, spec.id),
                eval_ctx,
            )
            .unwrap_or(base);
            DspParamRowView {
                tag: spec.tag.as_upper_char().to_string(),
                label: spec.name.to_string(),
                value_label: spec.scale.format(eff),
                base_norm: base,
                effective_norm: eff,
                default_norm: spec.default_norm,
                bipolar: spec.scale.is_bipolar(),
                modulated: (eff - base).abs() > 1e-3,
                selected: i == sel,
            }
        })
        .collect();

    let scale = project
        .resolve_section(app.nav.active_section)
        .map(|r| r.scale)
        .unwrap_or_else(|_| project.meta.scale.clone());
    let mut diffs = Vec::new();
    if let Some(src) = source_node {
        if let NodeBody::Notes(ns) = &src.body {
            for ev in ns.events.iter().take(MAX_TRANSFORM_DIFF_PREVIEW_EVENTS) {
                let in_midi = resolve_pitch_to_midi(ev.primary_pitch(), &scale);
                let input_label = cadence_core::music::note_name(in_midi);
                let (output_label, changed) = preview_transform_note(op, in_midi, ev.velocity);
                diffs.push(TransformDiffEntryView {
                    step: ev.step_index(),
                    input_label,
                    output_label,
                    changed,
                });
            }
        }
    }

    Some(TransformDiffLensView {
        node_id,
        source_name,
        op_summary: format_transform_label(op),
        params,
        diffs,
    })
}

fn preview_transform_note(op: &TransformOp, midi: u8, velocity: f32) -> (String, bool) {
    match op {
        TransformOp::Transpose { amount, mode } => match mode {
            TransposeMode::Semitones => {
                let out = (i16::from(midi) + *amount).clamp(0, 127) as u8;
                (cadence_core::music::note_name(out), out != midi)
            }
            TransposeMode::Degrees => (format!("{amount:+} deg"), *amount != 0),
        },
        TransformOp::Fold {
            low_midi,
            high_midi,
        } => {
            let mut m = midi;
            while m < *low_midi {
                m = m.saturating_add(12);
            }
            while m > *high_midi && m >= 12 {
                m -= 12;
            }
            (cadence_core::music::note_name(m), m != midi)
        }
        TransformOp::Velocity { scale } => {
            let next_vel = (velocity * scale).clamp(0.0, 1.0);
            (
                format!(
                    "{} vel {:.0}%",
                    cadence_core::music::note_name(midi),
                    next_vel * 100.0
                ),
                (*scale - 1.0).abs() > 1e-3,
            )
        }
        TransformOp::Ratchet { count, .. } => (
            format!("{} ×{count}", cadence_core::music::note_name(midi)),
            *count > 1,
        ),
        _ => (format_transform_label(op), true),
    }
}

fn format_transform_label(op: &TransformOp) -> String {
    match op {
        TransformOp::Transpose { amount, mode } => match mode {
            TransposeMode::Semitones => format!("Transpose {amount:+}st"),
            TransposeMode::Degrees => format!("Transpose {amount:+}deg"),
        },
        TransformOp::Fold {
            low_midi,
            high_midi,
        } => format!(
            "Fold {}..{}",
            cadence_core::music::note_name(*low_midi),
            cadence_core::music::note_name(*high_midi)
        ),
        TransformOp::Arp {
            mode,
            rate_div,
            octaves,
            ..
        } => format!("Arp {mode:?} ×{rate_div} ({octaves}oct)"),
        TransformOp::Follow { voice_lead } => {
            if *voice_lead {
                "Follow (Voice-Lead)".into()
            } else {
                "Follow Harmony".into()
            }
        }
        TransformOp::Velocity { scale } => format!("Velocity {:.0}%", scale * 100.0),
        TransformOp::TimeScale { num, den } => format!("TimeScale {num}/{den}"),
        TransformOp::Swing { amount } => format!("Swing {:.0}%", amount * 100.0),
        TransformOp::Rotate { steps } => format!("Rotate {steps:+}"),
        TransformOp::Reverse => "Reverse".into(),
        TransformOp::Ratchet { count, .. } => format!("Ratchet ×{count}"),
        TransformOp::Degrade { prob, .. } => format!("Degrade {:.0}%", prob * 100.0),
        TransformOp::Every { period, .. } => format!("Every {period}"),
        TransformOp::SamplePitch { offset_degrees } => {
            if *offset_degrees == 0 {
                "SamplePitch".into()
            } else {
                format!("SamplePitch {offset_degrees:+}deg")
            }
        }
        TransformOp::Lock { .. } => "Lock".into(),
        TransformOp::Mask => "Mask".into(),
        TransformOp::Shape => "Shape".into(),
        TransformOp::Concat => "Concat".into(),
        TransformOp::Stack => "Stack".into(),
    }
}

fn build_soundstage_macro_lens(
    app: &App,
    project: &Project,
    node_id: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
    telemetry: &AudioTelemetry,
) -> Option<SoundstageMacroLensView> {
    let node = project.graph.node(node_id)?;
    match &node.body {
        NodeBody::Bus(bus) => {
            let resolve_node_param = |nid: NodeId, pid: ParamId, fallback: f32| {
                resolve_live_param_norm(&project.graph, ParamTarget::node(nid, pid), eval_ctx)
                    .or_else(|| {
                        project
                            .graph
                            .node(nid)
                            .and_then(|n| n.body.read_param_norm(pid))
                    })
                    .unwrap_or(fallback)
            };
            let gain_norm = resolve_node_param(node_id, ParamId(0), CHANNEL_GAIN_UNITY_NORM);
            let pan_norm = resolve_node_param(node_id, ParamId(1), 0.5);
            let width_norm = resolve_node_param(node_id, ParamId(2), 0.5);
            let meter = telemetry
                .bus_meters
                .get(&node_id)
                .copied()
                .unwrap_or_default();
            let controls_hint = match bus.role {
                BusRole::Master => MASTER_OUT_CONTROLS_HINT,
                BusRole::Group | BusRole::Return => GROUP_BUS_CONTROLS_HINT,
            };

            let mut inserts = collect_bus_inserts(project, node_id, bus.role, telemetry);
            let (gr_db, gr_hold_db, ceiling_db) =
                resolve_bus_dynamics_summary(project, node_id, &inserts, telemetry);
            let destination_label = if bus.role == BusRole::Master {
                None
            } else {
                resolve_bus_destination_label(project, node_id, &inserts)
            };

            let mut bus_strips: Vec<BusStripMixView> = Vec::new();
            let mut feeders: Vec<BusFeederView> = Vec::new();
            let mut sends =
                collect_bus_sends(project, node_id, bus.role, &app.lens.pre_fader_sends);
            let mut aux_send_arcs: Vec<MasterAuxSendArcView> = Vec::new();
            let mut bus_feeder_counts: BTreeMap<NodeId, usize> = BTreeMap::new();

            let master_selected = if bus.role == BusRole::Master {
                let upstream_buses: Vec<NodeId> = collect_master_console_buses(project, node_id)
                    .into_iter()
                    .filter(|&bid| bid != node_id)
                    .collect();
                let master_slots = collect_master_mix_targets(project, node_id);
                let active_slot = (!master_slots.is_empty())
                    .then(|| master_slots[app.lens.selected_send % master_slots.len()]);

                for &(idx_or_m, ins_id) in inserts
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (i, b.node_id))
                    .collect::<Vec<_>>()
                    .iter()
                {
                    if matches!(
                        active_slot,
                        Some(MasterMixTarget::InlineInsert { bus_id, insert_id, .. })
                            if bus_id == node_id && insert_id == ins_id
                    ) {
                        inserts[idx_or_m].selected = true;
                    }
                }

                let return_set: BTreeSet<NodeId> = upstream_buses
                    .iter()
                    .copied()
                    .filter(|&bid| {
                        matches!(
                            project.graph.node(bid).map(|n| &n.body),
                            Some(NodeBody::Bus(b)) if b.role == BusRole::Return
                        )
                    })
                    .collect();

                for (idx, bid) in upstream_buses.into_iter().enumerate() {
                    let Some(bn) = project.graph.node(bid) else {
                        continue;
                    };
                    let NodeBody::Bus(bspec) = &bn.body else {
                        continue;
                    };
                    let feeder_count = project
                        .graph
                        .wires()
                        .values()
                        .filter(|w| {
                            w.to.0 == bid
                                && matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                                && project.graph.node(w.from.0).is_some()
                        })
                        .count();
                    bus_feeder_counts.insert(bid, feeder_count);

                    let g_norm = resolve_node_param(bid, ParamId(0), CHANNEL_GAIN_UNITY_NORM);
                    let p_norm = resolve_node_param(bid, ParamId(1), 0.5);
                    let w_norm = resolve_node_param(bid, ParamId(2), 0.5);
                    let g_lin = norm_to_channel_gain(g_norm);
                    let g_db = if g_lin > 1e-4 {
                        lin_to_db(g_lin)
                    } else {
                        -60.0
                    };
                    let bm = telemetry.bus_meters.get(&bid).copied().unwrap_or_default();
                    let fallback_act = telemetry.node_activity.get(&bid).copied().unwrap_or(0.0);
                    let raw_l = if bm.output_peak[0] > 0.0 {
                        bm.output_peak[0]
                    } else {
                        fallback_act
                    };
                    let raw_r = if bm.output_peak[1] > 0.0 {
                        bm.output_peak[1]
                    } else {
                        fallback_act * 0.94
                    };
                    let hold_l = bm.output_peak_hold[0].max(raw_l);
                    let hold_r = bm.output_peak_hold[1].max(raw_r);
                    let bus_send_views =
                        collect_bus_sends(project, bid, bspec.role, &app.lens.pre_fader_sends);
                    for sv in &bus_send_views {
                        if return_set.contains(&sv.target_node) {
                            aux_send_arcs.push(MasterAuxSendArcView {
                                wire_id: sv.wire_id,
                                from_bus_id: bid,
                                to_return_id: sv.target_node,
                                amount_norm: sv.amount_norm,
                                amount_label: sv.amount_label.clone(),
                                pre_fader: !sv.post_fader,
                                muted: sv.muted,
                            });
                        }
                    }
                    let strip_sends: Vec<(String, f32)> = bus_send_views
                        .into_iter()
                        .map(|s| (s.target_name, s.amount_norm))
                        .collect();
                    let mut strip_inserts =
                        collect_bus_inserts(project, bid, bspec.role, telemetry);
                    for ins in &mut strip_inserts {
                        if matches!(
                            active_slot,
                            Some(MasterMixTarget::InlineInsert { bus_id, insert_id, .. })
                                if bus_id == bid && insert_id == ins.node_id
                        ) {
                            ins.selected = true;
                        }
                    }
                    let strip_selected = matches!(
                        active_slot,
                        Some(MasterMixTarget::UpstreamBus { strip_index, .. }) if strip_index == idx
                    );
                    bus_strips.push(BusStripMixView {
                        node_id: bid,
                        name: bn.name.clone(),
                        role: bspec.role,
                        domain: body_domain(&bn.body),
                        gain_db: g_db,
                        gain_label: ValueScale::DbFader.format(g_norm),
                        gain_norm: g_norm,
                        pan: (p_norm * 2.0 - 1.0).clamp(-1.0, 1.0),
                        width: (w_norm * 2.0).clamp(0.0, 2.0),
                        muted: bn.muted,
                        solo: bn.solo,
                        peak_l: meter_level_to_norm(raw_l),
                        peak_r: meter_level_to_norm(raw_r),
                        peak_hold_l: meter_level_to_norm(hold_l),
                        peak_hold_r: meter_level_to_norm(hold_r),
                        hot: bm.hot || raw_l > 1.0 || raw_r > 1.0,
                        clipped: bm.clipped,
                        send_levels: strip_sends,
                        inserts: strip_inserts,
                        selected: strip_selected,
                    });
                }
                matches!(active_slot, Some(MasterMixTarget::MasterSelf { .. }))
            } else {
                let mut raw_feeders = collect_bus_feeders(project, node_id, telemetry);
                bus_feeder_counts.insert(node_id, raw_feeders.len());
                let slots = collect_bus_mix_targets(project, node_id);
                let active_slot =
                    (!slots.is_empty()).then(|| slots[app.lens.selected_send % slots.len()]);
                for f in &mut raw_feeders {
                    f.selected = matches!(
                        active_slot,
                        Some(BusMixTarget::Feeder { wire_id, .. }) if wire_id == f.wire_id
                    );
                }
                for ins in &mut inserts {
                    ins.selected = matches!(
                        active_slot,
                        Some(BusMixTarget::InlineInsert { insert_id, .. }) if insert_id == ins.node_id
                    );
                }
                for s in &mut sends {
                    s.selected = matches!(
                        active_slot,
                        Some(BusMixTarget::AuxSend { wire_id, .. }) if wire_id == s.wire_id
                    );
                }
                feeders = raw_feeders;
                matches!(active_slot, Some(BusMixTarget::BusSelf(_)))
            };

            let peak_l = meter_level_to_norm(meter.output_peak[0]);
            let peak_r = meter_level_to_norm(meter.output_peak[1]);
            let width_x = (width_norm * 2.0).clamp(0.0, 2.0);
            let balance_delta = (peak_l - peak_r).abs();
            let stereo_correlation = if width_x <= 0.02 {
                1.0
            } else {
                let width_drop = (width_x - 1.0).max(0.0) * 0.58 + (width_x.min(1.0)) * 0.14;
                (1.0 - width_drop - balance_delta * 0.22).clamp(-1.0, 1.0)
            };

            Some(SoundstageMacroLensView::Bus {
                node_id,
                role: bus.role,
                controls_hint,
                gain_norm,
                gain_label: ValueScale::DbFader.format(gain_norm),
                pan_norm,
                width_norm,
                muted: node.muted,
                solo: node.solo,
                peak_norm: [peak_l, peak_r],
                peak_hold_norm: [
                    meter_level_to_norm(meter.output_peak_hold[0]),
                    meter_level_to_norm(meter.output_peak_hold[1]),
                ],
                hot: meter.hot || meter.output_peak[0] > 1.0 || meter.output_peak[1] > 1.0,
                clipped: meter.clipped,
                gr_db,
                gr_hold_db,
                ceiling_db,
                stereo_correlation,
                master_selected,
                destination_label,
                sends,
                bus_strips,
                feeders,
                inserts,
                aux_send_arcs,
                bus_feeder_counts,
            })
        }
        NodeBody::Macro(mac) => {
            let base_norm = mac.value.clamp(0.0, 1.0);
            let effective_norm = resolve_live_param_norm(
                &project.graph,
                ParamTarget::node(node_id, MacroSpec::PARAM_VALUE),
                eval_ctx,
            )
            .unwrap_or(base_norm)
            .clamp(0.0, 1.0);
            let value_label = ValueScale::Percent {
                bipolar: mac.bipolar,
            }
            .format(effective_norm);
            let targets = project
                .graph
                .wires()
                .iter()
                .filter_map(|(&wid, w)| {
                    if w.from.0 != node_id {
                        return None;
                    }
                    let dst = project.graph.node(w.to.0)?;
                    let p_lbl = match w.to.1 {
                        InPort::Param(pid) => dst.body.param_spec(pid).map_or("Param", |s| s.name),
                        InPort::Cv => "CV",
                        InPort::PwCv => "PW CV",
                        InPort::PitchCv => "Pitch",
                        _ => "In",
                    };
                    let amount = match w.payload {
                        WirePayload::Signal { amount, .. } => amount,
                        _ => 1.0,
                    };
                    Some(MacroTargetView {
                        wire_id: wid,
                        target_node: w.to.0,
                        target_label: format!("{} · {p_lbl}", dst.name),
                        amount,
                        muted: w.muted,
                    })
                })
                .collect();
            Some(SoundstageMacroLensView::Macro {
                node_id,
                base_norm,
                effective_norm,
                bipolar: mac.bipolar,
                value_label,
                targets,
            })
        }
        NodeBody::Split(_) => {
            let wire_ids = LeafController::ordered_split_zones(project, node_id);
            let sel = app.lens.selected_zone.min(wire_ids.len().saturating_sub(1));
            let zones = wire_ids
                .into_iter()
                .enumerate()
                .filter_map(|(idx, wid)| {
                    let wire = project.graph.wire(wid)?;
                    let WirePayload::Events(route) = &wire.payload else {
                        return None;
                    };
                    let target_node = wire.to.0;
                    let (target_name, target_kind) = project
                        .graph
                        .node(target_node)
                        .map(|n| (n.name.clone(), n.body.kind_label().to_string()))
                        .unwrap_or_else(|| (format!("Node {target_node}"), "Target".into()));
                    let key_range_label = if route.low_midi == route.high_midi {
                        cadence_core::music::note_name(route.low_midi)
                    } else {
                        format!(
                            "{}..{}",
                            cadence_core::music::note_name(route.low_midi),
                            cadence_core::music::note_name(route.high_midi)
                        )
                    };
                    let vel_range_label = format!(
                        "{}..{}%",
                        (route.low_vel.clamp(0.0, 1.0) * 100.0).round() as u32,
                        (route.high_vel.clamp(0.0, 1.0) * 100.0).round() as u32
                    );
                    let transpose_label =
                        (route.transpose != 0).then(|| format!("{:+}st", route.transpose));
                    let w_act = telemetry.wire_activity.get(&wid).copied().unwrap_or(0.0);
                    let n_act = telemetry
                        .node_activity
                        .get(&target_node)
                        .copied()
                        .unwrap_or(0.0);
                    Some(SplitZoneView {
                        wire_id: wid,
                        target_node,
                        target_name,
                        target_kind,
                        low_midi: route.low_midi,
                        high_midi: route.high_midi,
                        key_range_label,
                        low_vel: route.low_vel.clamp(0.0, 1.0),
                        high_vel: route.high_vel.clamp(0.0, 1.0),
                        vel_range_label,
                        transpose: route.transpose,
                        transpose_label,
                        choke_group: route.choke_group,
                        muted: wire.muted,
                        activity: w_act.max(n_act).clamp(0.0, 1.0),
                        selected: idx == sel,
                    })
                })
                .collect();
            Some(SoundstageMacroLensView::Split {
                node_id,
                zones,
                selected_zone: sel,
            })
        }
        _ => None,
    }
}

fn collect_bus_sends(
    project: &Project,
    bus_id: NodeId,
    role: BusRole,
    pre_fader_sends: &BTreeSet<WireId>,
) -> Vec<BusSendView> {
    let feeder_nodes: BTreeSet<NodeId> = project
        .graph
        .wires()
        .values()
        .filter_map(|w| {
            (w.to.0 == bus_id && matches!(w.to.1, InPort::AudioIn | InPort::MainIn))
                .then_some(w.from.0)
        })
        .collect();

    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (&wid, w) in project.graph.wires() {
        let direct_from_bus = w.from.0 == bus_id;
        let tapped_from_feeder = !direct_from_bus && feeder_nodes.contains(&w.from.0);
        if !direct_from_bus && !tapped_from_feeder {
            continue;
        }
        let Some(target) = project.graph.node(w.to.0) else {
            continue;
        };
        let valid = if direct_from_bus {
            is_bus_aux_send_destination(&target.body, role)
        } else {
            matches!(
                &target.body,
                NodeBody::Bus(BusSpec {
                    role: BusRole::Return,
                    ..
                })
            )
        };
        if !valid || !seen.insert(wid) {
            continue;
        }
        let amount_norm = w.read_param_norm(ParamId(0)).unwrap_or(1.0);
        let amount_label = w.param_spec(ParamId(0)).map_or_else(
            || format!("{:.0}%", amount_norm * 100.0),
            |s| s.format(amount_norm),
        );
        let is_pre = tapped_from_feeder || pre_fader_sends.contains(&wid);
        out.push(BusSendView {
            wire_id: wid,
            target_node: w.to.0,
            target_name: target.name.clone(),
            target_kind: target.body.kind_label().to_string(),
            amount_norm,
            amount_label,
            muted: w.muted,
            post_fader: !is_pre,
            selected: false,
        });
    }
    out
}

fn collect_bus_inserts(
    project: &Project,
    bus_id: NodeId,
    role: BusRole,
    telemetry: &AudioTelemetry,
) -> Vec<BusInsertBadgeView> {
    collect_bus_inline_insert_ids(project, bus_id, role)
        .into_iter()
        .filter_map(|ins_id| {
            let n = project.graph.node(ins_id)?;
            let gr_db = telemetry
                .dynamics_meters
                .get(&ins_id)
                .map_or(0.0, |d| d.gain_reduction_db);
            let wire_muted = project
                .graph
                .wires()
                .values()
                .any(|w| w.to.0 == ins_id && w.muted);
            Some(BusInsertBadgeView {
                node_id: ins_id,
                name: n.name.clone(),
                kind_label: n.body.kind_label().to_string(),
                domain: body_domain(&n.body),
                gr_db,
                bypassed: n.muted || wire_muted,
                selected: false,
            })
        })
        .collect()
}

fn collect_bus_feeders(
    project: &Project,
    bus_id: NodeId,
    telemetry: &AudioTelemetry,
) -> Vec<BusFeederView> {
    let mut feeders: Vec<BusFeederView> = project
        .graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| {
            if w.to.0 != bus_id || !matches!(w.to.1, InPort::AudioIn | InPort::MainIn) {
                return None;
            }
            let src = project.graph.node(w.from.0)?;
            let trim_norm = w.read_param_norm(ParamId(0)).unwrap_or(1.0);
            let trim_label = w.param_spec(ParamId(0)).map_or_else(
                || format!("{:.0}%", trim_norm * 100.0),
                |s| s.format(trim_norm),
            );
            let raw_peak = telemetry
                .bus_meters
                .get(&w.from.0)
                .map(|m| m.output_peak[0].max(m.output_peak[1]))
                .or_else(|| telemetry.node_activity.get(&w.from.0).copied())
                .or_else(|| telemetry.wire_activity.get(&wid).copied())
                .unwrap_or(0.0);
            Some(BusFeederView {
                wire_id: wid,
                node_id: w.from.0,
                name: src.name.clone(),
                kind_label: src.body.kind_label().to_string(),
                domain: body_domain(&src.body),
                trim_norm: trim_norm.clamp(0.0, 1.0),
                trim_label,
                peak: meter_level_to_norm(raw_peak),
                muted: src.muted || w.muted,
                solo: src.solo,
                selected: false,
            })
        })
        .collect();
    feeders.sort_by_key(|f| f.node_id);
    feeders
}

fn resolve_bus_dynamics_summary(
    project: &Project,
    bus_id: NodeId,
    inserts: &[BusInsertBadgeView],
    telemetry: &AudioTelemetry,
) -> (f32, f32, f32) {
    let mut gr_db = telemetry
        .dynamics_meters
        .get(&bus_id)
        .map_or(0.0, |d| d.gain_reduction_db);
    let mut gr_hold_db = telemetry
        .dynamics_meters
        .get(&bus_id)
        .map_or(0.0, |d| d.gr_hold_db);
    let mut ceiling_db = DEFAULT_MASTER_CEILING_DB;

    for ins in inserts {
        if let Some(n) = project.graph.node(ins.node_id) {
            if let NodeBody::Limiter(lim) = &n.body {
                ceiling_db = lim.ceiling_db;
            }
            if matches!(n.body, NodeBody::Compressor(_) | NodeBody::Limiter(_)) {
                if let Some(dm) = telemetry.dynamics_meters.get(&ins.node_id) {
                    gr_db = gr_db.max(dm.gain_reduction_db);
                    gr_hold_db = gr_hold_db.max(dm.gr_hold_db);
                }
            }
        }
    }
    (gr_db, gr_hold_db.max(gr_db), ceiling_db)
}

fn resolve_bus_destination_label(
    project: &Project,
    bus_id: NodeId,
    inserts: &[BusInsertBadgeView],
) -> Option<String> {
    let tail_id = inserts.last().map_or(bus_id, |ins| ins.node_id);
    let dest_bus = project.graph.wires().values().find_map(|w| {
        if w.muted || w.from.0 != tail_id || !matches!(w.to.1, InPort::AudioIn | InPort::MainIn) {
            return None;
        }
        let dst = project.graph.node(w.to.0)?;
        matches!(dst.body, NodeBody::Bus(_)).then(|| dst.name.clone())
    });
    let dest_name = dest_bus.or_else(|| {
        project
            .graph
            .master_bus_id()
            .and_then(|mid| project.graph.node(mid))
            .map(|n| n.name.clone())
    })?;
    if let Some(first_ins) = inserts.first() {
        Some(format!("{} → {dest_name}", first_ins.name))
    } else {
        Some(dest_name)
    }
}

#[inline]
fn resolve_pitch_to_midi(pitch: PitchSpec, scale: &ScaleSpec) -> u8 {
    match pitch {
        PitchSpec::Midi(m) => m,
        PitchSpec::Degree {
            degree,
            accidental,
            octave,
            ..
        } => scale.degree_to_midi(i16::from(degree), accidental, octave),
        PitchSpec::Trigger => 36,
    }
}

fn build_ruler_ticks(view_start: usize, view_end: usize, sample_rate: u32) -> Vec<(f32, String)> {
    let span = view_end.saturating_sub(view_start);
    if span == 0 {
        return Vec::new();
    }
    let sr = f64::from(sample_rate.max(8_000));
    let total_sec = (span as f64) / sr;
    (0..WAVEFORM_RULER_TICK_COUNT)
        .map(|i| {
            let frac = i as f32 / (WAVEFORM_RULER_TICK_COUNT - 1) as f32;
            let frame = view_start + ((span as f32) * frac).round() as usize;
            let sec = (frame as f64) / sr;
            let label = if total_sec < 1.0 {
                format!("{:.0}ms", sec * 1000.0)
            } else {
                format!("{sec:.2}s")
            };
            (frac, label)
        })
        .collect()
}
