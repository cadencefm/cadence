//! Unidirectional Option A Graphic Lens view projections (`LensView`, `LensBodyView`)
//! covering all 25 [`cadence_core::graph::NodeBody`] kinds and composing
//! [`crate::leaf::dsp_eval`] directly with zero duplicated DSP math.

use super::{
    meter_level_to_norm, shared_midi_note_labels, AudioTelemetry, CurvePointView, DspParamRowView,
    DspPlotView, SliceMarkerView, SplitZoneView,
};
use crate::leaf::dsp_eval::{build_dsp_plot_view, eval_primary_curve, DEFAULT_CURVE_PLOT_BINS};
use crate::leaf::LeafController;
use crate::lens::{lens_kind_for_body, LensKind};
use crate::score_walk::resolve_live_param_norm;
use crate::App;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{
    BusRole, CurveClock, CurveDomain, InPort, MacroSpec, NodeBody, NodeId, ParamId, ParamTarget,
    PitchSpec, Project, ScaleSpec, TransformOp, TransposeMode, TupletGroup, UpdatePolicy,
    ValueScale, WireId, WirePayload, TICKS_PER_STEP,
};
use cadence_core::music::analyze_chord;
use cadence_core::sampler::SampleLoopMode;
use std::collections::BTreeSet;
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

/// Top-level immutable Option A Graphic Lens projection (`WorkspaceView.lens`).
#[derive(Clone, Debug, PartialEq)]
pub struct LensView {
    pub node_id: NodeId,
    pub title: String,
    pub kind: LensKind,
    pub kind_label: String,
    pub subtitle: String,
    pub body: LensBodyView,
}

/// Orchestration entry in the `ConductorOrbit` Lens (`Section`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrbitPartView {
    pub node_id: NodeId,
    pub name: String,
    pub inherited: bool,
    pub suppressed: bool,
    pub muted_override: Option<bool>,
    pub phase_offset_steps: i16,
    pub transpose_semitones: i8,
    pub selected: bool,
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
    pub pin_count: usize,
}

/// One rational `960 PPQ` polyphonic note/chord/tuplet span inside `PhraseBloom`.
#[derive(Clone, Debug, PartialEq)]
pub struct PhraseSpanView {
    pub start_tick: u32,
    pub dur_tick: u32,
    pub step_index: u16,
    pub notes: Vec<PitchSpec>,
    pub midi_notes: Vec<u8>,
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
    pub velocity_lane_focused: bool,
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
        peak_norm: [f32; 2],
        peak_hold_norm: [f32; 2],
        hot: bool,
        clipped: bool,
        gr_db: f32,
        sends: Vec<BusSendView>,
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
        LensKind::ConductorOrbit => {
            LensBodyView::ConductorOrbit(build_conductor_orbit_lens(app, project, node_id)?)
        }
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

    Some(LensView {
        node_id,
        title: node.name.clone(),
        kind,
        kind_label: node.body.kind_label().to_string(),
        subtitle: kind.title().to_string(),
        body,
    })
}

fn build_conductor_orbit_lens(
    app: &App,
    project: &Project,
    section_id: NodeId,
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
    let ids_vec: Vec<NodeId> = all_ids.into_iter().collect();
    let sel = app
        .lens
        .orbit_selected_part
        .min(ids_vec.len().saturating_sub(1));

    let parts = ids_vec
        .into_iter()
        .enumerate()
        .map(|(idx, nid)| OrbitPartView {
            node_id: nid,
            name: project
                .graph
                .node(nid)
                .map_or_else(|| format!("Node {nid}"), |n| n.name.clone()),
            inherited: inherited_active.contains(&nid),
            suppressed: suppressed.contains(&nid),
            muted_override: resolved.mute_overrides.get(&nid).copied(),
            phase_offset_steps: resolved.phase_offsets.get(&nid).copied().unwrap_or(0),
            transpose_semitones: resolved.transposes.get(&nid).copied().unwrap_or(0),
            selected: idx == sel,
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
        pin_count: resolved.pins.len(),
    })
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
    let spans = ns
        .events
        .iter()
        .map(|ev| {
            let midi_notes: Vec<u8> = ev
                .notes
                .iter()
                .map(|p| resolve_pitch_to_midi(*p, &scale))
                .collect();
            let chord_label = (midi_notes.len() >= 2)
                .then(|| analyze_chord(&midi_notes).map(cadence_core::music::ChordAnalysis::name))
                .flatten();
            PhraseSpanView {
                start_tick: ev.start_tick,
                dur_tick: ev.dur_tick,
                step_index: ev.step_index(),
                notes: ev.notes.clone(),
                midi_notes,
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
        cursor_tick: app.lens.phrase_cursor_tick % total_ticks,
        grid_ticks: app.lens.phrase_grid_ticks,
        grid_label: app.lens.phrase_grid_label(),
        cursor_midi: app.lens.phrase_cursor_midi,
        cursor_note_name: cadence_core::music::note_name(app.lens.phrase_cursor_midi),
        velocity_lane_focused: app.lens.phrase_velocity_lane,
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
    let win = app.leaf.compute_waveform_window(node_id, sample);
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
            let resolve = |pid: ParamId, fallback: f32| {
                resolve_live_param_norm(&project.graph, ParamTarget::node(node_id, pid), eval_ctx)
                    .or_else(|| node.body.read_param_norm(pid))
                    .unwrap_or(fallback)
            };
            let gain_norm = resolve(ParamId(0), cadence_core::dsp::CHANNEL_GAIN_UNITY_NORM);
            let pan_norm = resolve(ParamId(1), 0.5);
            let width_norm = resolve(ParamId(2), 0.5);
            let meter = telemetry
                .bus_meters
                .get(&node_id)
                .copied()
                .unwrap_or_default();
            let gr_db = telemetry
                .dynamics_meters
                .get(&node_id)
                .map_or(0.0, |d| d.gain_reduction_db);
            let controls_hint = match bus.role {
                BusRole::Master => MASTER_OUT_CONTROLS_HINT,
                BusRole::Group | BusRole::Return => GROUP_BUS_CONTROLS_HINT,
            };

            let sends = project
                .graph
                .wires()
                .iter()
                .filter_map(|(&wid, w)| {
                    if w.from.0 != node_id {
                        return None;
                    }
                    let target = project.graph.node(w.to.0)?;
                    let is_fx_or_return = matches!(
                        &target.body,
                        NodeBody::Reverb(_)
                            | NodeBody::Delay(_)
                            | NodeBody::Chorus(_)
                            | NodeBody::Bus(cadence_core::graph::BusSpec {
                                role: BusRole::Return,
                                ..
                            })
                    );
                    if !is_fx_or_return {
                        return None;
                    }
                    let amount_norm = w.read_param_norm(ParamId(0)).unwrap_or(1.0);
                    let amount_label = w.param_spec(ParamId(0)).map_or_else(
                        || format!("{:.0}%", amount_norm * 100.0),
                        |s| s.format(amount_norm),
                    );
                    Some(BusSendView {
                        wire_id: wid,
                        target_node: w.to.0,
                        target_name: target.name.clone(),
                        target_kind: target.body.kind_label().to_string(),
                        amount_norm,
                        amount_label,
                        muted: w.muted,
                    })
                })
                .collect();

            Some(SoundstageMacroLensView::Bus {
                node_id,
                role: bus.role,
                controls_hint,
                gain_norm,
                gain_label: ValueScale::DbFader.format(gain_norm),
                pan_norm,
                width_norm,
                peak_norm: [
                    meter_level_to_norm(meter.output_peak[0]),
                    meter_level_to_norm(meter.output_peak[1]),
                ],
                peak_hold_norm: [
                    meter_level_to_norm(meter.output_peak_hold[0]),
                    meter_level_to_norm(meter.output_peak_hold[1]),
                ],
                hot: meter.hot || meter.output_peak[0] > 1.0 || meter.output_peak[1] > 1.0,
                clipped: meter.clipped,
                gr_db,
                sends,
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
