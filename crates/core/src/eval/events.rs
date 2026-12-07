//! Polymorphic musical event stream evaluation (`Notes` at exact rational `960 PPQ`,
//! `Euclidean`, `PitchSpec::Degree`, polyphonic `NoteSpan.notes` chords, `ChordVoicing`,
//! `tie_next` sustain merging, `ratchet` subdivisions, `slide` legato, per-hit `locks`,
//! section `capo` / `PhaseOffset` / `Transpose`, and deterministic SplitMix64 seeding).

use super::control::{resolve_node_param_denorm, sample_harmony_degrees, ControlEvalCtx};
use super::det_hash;
use super::transforms::{apply_swing_window, apply_transform_op, lcm_period};
use crate::graph::{
    out_port_signal, ChordVoicing, EuclidSpec, EventRoute, InPort, NodeBody, NodeId, NoteSpan,
    NotesSpec, OutPort, ParamId, ParamTarget, PhraseClock, PitchSpec, Project, ProjectGraph,
    ScaleSpec, SignalKind, SmartWire, TransformOp, VariationSpec, WirePayload,
    MAX_BARS_PER_PATTERN, MAX_CHORD_TONES, MAX_DUR_TICKS, MAX_LOCKS_PER_NOTE, MAX_RATCHET,
    MIN_DUR_TICKS, TICKS_PER_STEP, VARIATION_TRANSPOSE_MAX, VARIATION_TRANSPOSE_MIN,
    VARIATION_VEL_SCALE_MAX, VARIATION_VEL_SCALE_MIN,
};
use crate::music::{
    euclidean_hit, steps_to_ticks, ticks_to_steps, ticks_to_steps_f32, TimeSignature,
    MAX_GATE_STEPS, MIN_GATE_STEPS,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_EVENT_DAG_DEPTH: usize = 32;
pub(crate) const EVENT_WINDOW_EPS: f64 = 1e-9;
const DEFAULT_PERIOD_STEPS: f64 = 16.0;
const MIN_PERIOD_STEPS: f64 = 0.25;
const MAX_PERIOD_STEPS: f64 = 8_192.0;
const SWING_LOOKBACK_STEPS: f64 = 1.0;
const SWING_LOOKAHEAD_STEPS: f64 = 0.1;
const SWING_ACTIVE_EPS: f32 = 1e-6;
const EUCLID_ACCENT_STRIDE: i64 = 4;
const EUCLID_ROTATE_MIN: f32 = -64.0;
const EUCLID_ROTATE_MAX: f32 = 64.0;

/// Polymorphic pitch carried through the `Events` transform pipeline before final voice lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvalPitch {
    /// Unpitched rhythmic trigger (resolves to pad `root_midi` or `60` on synthesis targets).
    Trigger,
    /// Explicit MIDI note (`0..=127` after clamping).
    Midi(i16),
    /// Scale-relative degree with diatonic chord voicing and optional chromatic semitone offset.
    Degree {
        degree: i16,
        accidental: i8,
        octave: i8,
        chord: ChordVoicing,
        semitone_offset: i16,
    },
    /// Explicit stacked MIDI voices produced when `Follow(voice_lead=true)` or `Fold`
    /// transforms individual chord tones independently.
    Voices(Vec<u8>),
    /// Polyphonic chord composed of multiple polymorphic pitch elements (e.g. stacked `NoteSpan.notes`),
    /// preserving scale-degree semantics across transforms until final tone resolution.
    Chord(Vec<EvalPitch>),
}

impl EvalPitch {
    #[inline]
    pub fn from_spec(spec: PitchSpec) -> Self {
        Self::from_spec_with_capo(spec, 0)
    }

    /// Lower a single [`PitchSpec`] applying section `capo` strictly to scale-degree pitches
    /// (preserving fixed MIDI note mappings such as drum pads).
    #[inline]
    pub fn from_spec_with_capo(spec: PitchSpec, capo: i8) -> Self {
        match spec {
            PitchSpec::Trigger => Self::Trigger,
            PitchSpec::Midi(m) => Self::Midi(i16::from(m)),
            PitchSpec::Degree {
                degree,
                accidental,
                octave,
                chord,
            } => Self::Degree {
                degree: i16::from(degree),
                accidental,
                octave,
                chord,
                semitone_offset: i16::from(capo),
            },
        }
    }

    /// Lower a polyphonic slice of [`PitchSpec`]s (`NoteSpan.notes`) with section `capo`.
    pub fn from_specs(specs: &[PitchSpec], capo: i8) -> Self {
        match specs {
            [] => Self::Trigger,
            [single] => Self::from_spec_with_capo(*single, capo),
            many => Self::Chord(
                many.iter()
                    .copied()
                    .map(|s| Self::from_spec_with_capo(s, capo))
                    .collect(),
            ),
        }
    }

    /// Shift scale-degree pitches by `harmony_shift` diatonic degrees (recursing into [`Self::Chord`]).
    pub fn apply_harmony_shift(&mut self, harmony_shift: i16) {
        if harmony_shift == 0 {
            return;
        }
        match self {
            Self::Degree { degree, .. } => {
                *degree = degree.saturating_add(harmony_shift);
            }
            Self::Chord(items) => {
                for item in items {
                    item.apply_harmony_shift(harmony_shift);
                }
            }
            Self::Trigger | Self::Midi(_) | Self::Voices(_) => {}
        }
    }

    /// Chromatically transpose all pitched representations by `semitones` (used by `SectionDelta::Transpose`).
    pub fn apply_semitone_transpose(&mut self, semitones: i8) {
        if semitones == 0 {
            return;
        }
        let delta = i16::from(semitones);
        match self {
            Self::Trigger => {}
            Self::Midi(m) => {
                *m = m.saturating_add(delta).clamp(0, 127);
            }
            Self::Degree {
                semitone_offset, ..
            } => {
                *semitone_offset = semitone_offset.saturating_add(delta);
            }
            Self::Voices(tones) => {
                for t in tones {
                    *t = (i32::from(*t) + i32::from(delta)).clamp(0, 127) as u8;
                }
            }
            Self::Chord(items) => {
                for item in items {
                    item.apply_semitone_transpose(semitones);
                }
            }
        }
    }

    /// Resolve pitched tones (`1..=MAX_CHORD_TONES` MIDI notes) against `(scale, harmony_deg)`,
    /// returning `None` for unpitched [`Self::Trigger`] events.
    pub fn resolve_tones(&self, scale: &ScaleSpec, harmony_deg: i16) -> Option<Vec<u8>> {
        match self {
            Self::Trigger => None,
            Self::Midi(m) => Some(vec![(*m).clamp(0, 127) as u8]),
            Self::Degree {
                degree,
                accidental,
                octave,
                chord,
                semitone_offset,
            } => {
                let offsets = chord.degree_offsets();
                let mut tones = Vec::with_capacity(offsets.len());
                for &off in offsets {
                    let eff_deg = degree
                        .saturating_add(harmony_deg)
                        .saturating_add(i16::from(off));
                    let base = scale.degree_to_midi(eff_deg, *accidental, *octave);
                    let shifted = (i32::from(base) + i32::from(*semitone_offset)).clamp(0, 127);
                    tones.push(shifted as u8);
                }
                Some(tones)
            }
            Self::Voices(tones) => {
                if tones.is_empty() {
                    None
                } else {
                    Some(tones.iter().copied().take(MAX_CHORD_TONES).collect())
                }
            }
            Self::Chord(items) => {
                let mut tones = Vec::with_capacity(items.len().min(MAX_CHORD_TONES));
                for item in items {
                    if let Some(sub) = item.resolve_tones(scale, harmony_deg) {
                        for m in sub {
                            if !tones.contains(&m) {
                                tones.push(m);
                                if tones.len() >= MAX_CHORD_TONES {
                                    return Some(tones);
                                }
                            }
                        }
                    }
                }
                if tones.is_empty() {
                    None
                } else {
                    Some(tones)
                }
            }
        }
    }
}

/// One evaluated musical note, chord, or trigger event in continuous section-local 16th-note time.
#[derive(Clone, Debug, PartialEq)]
pub struct EvalEvent {
    /// Section-local onset in 16th-note steps (`song_step = span.start_step as f64 + step_pos`).
    pub step_pos: f64,
    /// Gate length in 16th-note steps (`MIN_GATE_STEPS..=MAX_GATE_STEPS`).
    pub gate: f32,
    /// Polymorphic pitch representation.
    pub pitch: EvalPitch,
    /// Normalized velocity (`0.0..=1.0`).
    pub velocity: f32,
    /// Legato/portamento slide flag.
    pub slide: bool,
    /// Per-hit normalized parameter locks (`(ParamTarget, norm)`).
    pub locks: Vec<(ParamTarget, f32)>,
    /// Originating generator node ID.
    pub source_node: NodeId,
}

/// Evaluation environment for an `Events` subgraph within one [`super::SectionSpan`] (or audition slice).
#[derive(Clone, Copy, Debug)]
pub struct EventEvalEnv<'a> {
    /// Song step of the enclosing section's downbeat (`span.start_step as f64`).
    pub section_start_song_step: f64,
    /// Effective section tempo in BPM.
    pub bpm: f64,
    /// Effective section time signature (used to derive dynamic `NotesSpec` bar tick lengths).
    pub time_signature: TimeSignature,
    /// Effective section scale.
    pub scale: &'a ScaleSpec,
    /// Effective section conductor swing (`0.0..=0.5`).
    pub section_swing: f32,
    /// Effective section capo transposition in semitones (`-12..=+12`, applied to `PitchSpec::Degree`).
    pub capo: i8,
    /// Optional `Control` node wired to `Section.HarmonyIn`.
    pub harmony_source: Option<NodeId>,
    /// Active section parameter `Pin`s.
    pub pins: Option<&'a BTreeMap<ParamTarget, f32>>,
    /// Active live performance parameter overrides.
    pub live: Option<&'a BTreeMap<ParamTarget, f32>>,
    /// Active generator/transform nodes in this section (`None` during standalone/audition eval).
    pub active_nodes: Option<&'a BTreeSet<NodeId>>,
    /// Optional section-local `[start_step, end_step)` sub-windows restricting activated nodes.
    pub active_windows: Option<&'a BTreeMap<NodeId, (u16, u16)>>,
    /// All nodes referenced by any `Section` activation or delta across the project.
    pub section_bound_nodes: Option<&'a BTreeSet<NodeId>>,
    /// Soloed `Events` nodes (`None` when no `Events` node has `solo == true`).
    pub solo_nodes: Option<&'a BTreeSet<NodeId>>,
    /// Section-scoped per-node mute overrides (`SectionDelta::MuteOverride`).
    pub mute_overrides: Option<&'a BTreeMap<NodeId, bool>>,
    /// Section-scoped per-node phase offsets in steps (`SectionDelta::PhaseOffset`).
    pub node_phase_offsets: Option<&'a BTreeMap<NodeId, i16>>,
    /// Section-scoped per-node semitone transpositions (`SectionDelta::Transpose`).
    pub node_transposes: Option<&'a BTreeMap<NodeId, i8>>,
    /// Optional node whose `muted` flag is ignored (used when auditioning a muted generator directly).
    pub unmute_node: Option<NodeId>,
    /// Internal traversal flag tracking whether an enclosing `Transform` was explicitly activated.
    pub ancestor_activated: bool,
}

impl<'a> EventEvalEnv<'a> {
    #[inline]
    pub fn control_ctx(&self, section_step: f64) -> ControlEvalCtx<'a> {
        ControlEvalCtx {
            song_step: (self.section_start_song_step + section_step).max(0.0),
            section_step,
            trigger_step: section_step.max(0.0),
            bpm: self.bpm,
            pins: self.pins,
            live: self.live,
            active_nodes: self.active_nodes,
            active_windows: self.active_windows,
            section_bound_nodes: self.section_bound_nodes,
        }
    }

    #[inline]
    pub fn harmony_at(&self, graph: &ProjectGraph, section_step: f64) -> i16 {
        let Some(src) = self.harmony_source else {
            return 0;
        };
        let cctx = self.control_ctx(section_step);
        sample_harmony_degrees(graph, src, &cctx)
    }

    #[inline]
    pub fn is_node_muted(&self, node_id: NodeId, muted: bool) -> bool {
        if self.unmute_node == Some(node_id) {
            return false;
        }
        self.mute_overrides
            .and_then(|m| m.get(&node_id).copied())
            .unwrap_or(muted)
    }
}

/// Compute the deterministic loop period in 16th-note steps of any `Events` node under `4/4` meter.
pub fn event_node_period_steps(graph: &ProjectGraph, node_id: NodeId) -> Result<f64> {
    event_node_period_steps_in(graph, node_id, TimeSignature::COMMON)
}

/// Compute the deterministic loop period in 16th-note steps of any `Events` node under `time_signature`.
pub fn event_node_period_steps_in(
    graph: &ProjectGraph,
    node_id: NodeId,
    time_signature: TimeSignature,
) -> Result<f64> {
    event_node_period_depth(graph, node_id, time_signature, 0)
}

pub(crate) fn event_node_period_depth(
    graph: &ProjectGraph,
    node_id: NodeId,
    time_signature: TimeSignature,
    depth: usize,
) -> Result<f64> {
    ensure!(
        depth <= MAX_EVENT_DAG_DEPTH,
        "Events DAG depth exceeds {MAX_EVENT_DAG_DEPTH}"
    );
    let node = graph
        .node(node_id)
        .with_context(|| format!("Events node {node_id} missing"))?;
    match &node.body {
        NodeBody::Notes(spec) => {
            let ticks = spec.total_ticks(time_signature).max(MIN_DUR_TICKS);
            Ok(ticks_to_steps(ticks).clamp(MIN_PERIOD_STEPS, MAX_PERIOD_STEPS))
        }
        NodeBody::Euclidean(spec) => Ok(f64::from(spec.steps.max(1))),
        NodeBody::Transform(op) => {
            let Some(main_id) = upstream_event_source(graph, node_id, InPort::MainIn) else {
                return Ok(DEFAULT_PERIOD_STEPS);
            };
            let main_p = event_node_period_depth(graph, main_id, time_signature, depth + 1)?;
            if node.muted {
                return Ok(main_p);
            }
            match op {
                TransformOp::TimeScale { num, den } => {
                    let rate = f64::from((*num).max(1)) / f64::from((*den).max(1));
                    Ok((main_p / rate).clamp(MIN_PERIOD_STEPS, MAX_PERIOD_STEPS))
                }
                TransformOp::Concat => {
                    if let Some(side_id) = upstream_event_source(graph, node_id, InPort::SideIn) {
                        let side_p =
                            event_node_period_depth(graph, side_id, time_signature, depth + 1)?;
                        Ok((main_p + side_p).min(MAX_PERIOD_STEPS))
                    } else {
                        Ok(main_p)
                    }
                }
                TransformOp::Stack | TransformOp::Mask => {
                    let mut acc = main_p;
                    for w in graph.wires().values() {
                        if !w.muted
                            && w.to == (node_id, InPort::SideIn)
                            && graph
                                .node(w.from.0)
                                .and_then(|n| out_port_signal(&n.body, w.from.1))
                                == Some(SignalKind::Events)
                        {
                            let side_p = event_node_period_depth(
                                graph,
                                w.from.0,
                                time_signature,
                                depth + 1,
                            )?;
                            acc = lcm_period(acc, side_p);
                        }
                    }
                    Ok(acc)
                }
                TransformOp::Every { period, .. } => {
                    let mut base_p = main_p;
                    for w in graph.wires().values() {
                        if !w.muted
                            && w.to == (node_id, InPort::SideIn)
                            && graph
                                .node(w.from.0)
                                .and_then(|n| out_port_signal(&n.body, w.from.1))
                                == Some(SignalKind::Events)
                        {
                            let side_p = event_node_period_depth(
                                graph,
                                w.from.0,
                                time_signature,
                                depth + 1,
                            )?;
                            base_p = lcm_period(base_p, side_p);
                        }
                    }
                    Ok((base_p * f64::from((*period).max(1))).min(MAX_PERIOD_STEPS))
                }
                TransformOp::Transpose { .. }
                | TransformOp::Fold { .. }
                | TransformOp::Arp { .. }
                | TransformOp::Follow { .. }
                | TransformOp::Velocity { .. }
                | TransformOp::Swing { .. }
                | TransformOp::Rotate { .. }
                | TransformOp::Reverse
                | TransformOp::Ratchet { .. }
                | TransformOp::Degrade { .. }
                | TransformOp::SamplePitch { .. }
                | TransformOp::Lock { .. }
                | TransformOp::Shape
                | TransformOp::ExtractRhythm { .. }
                | TransformOp::ExtractContour { .. } => Ok(main_p),
            }
        }
        NodeBody::Variation(spec) => {
            if let Some(main_id) = upstream_event_source(graph, node_id, InPort::MainIn) {
                event_node_period_depth(graph, main_id, time_signature, depth + 1)
            } else if !spec.additions.is_empty() {
                let max_end = spec
                    .additions
                    .iter()
                    .map(|s| s.start_tick.saturating_add(s.dur_tick))
                    .max()
                    .unwrap_or(MIN_DUR_TICKS);
                let bar_ticks = time_signature.ticks_per_bar().max(MIN_DUR_TICKS);
                let bars = max_end.div_ceil(bar_ticks).max(1);
                Ok(ticks_to_steps(bars.saturating_mul(bar_ticks))
                    .clamp(MIN_PERIOD_STEPS, MAX_PERIOD_STEPS))
            } else {
                Ok(DEFAULT_PERIOD_STEPS)
            }
        }
        NodeBody::Split(_) => {
            let mut period: Option<f64> = None;
            for w in graph.wires().values() {
                if !w.muted && w.to == (node_id, InPort::Events) {
                    let p = event_node_period_depth(graph, w.from.0, time_signature, depth + 1)?;
                    period = Some(match period {
                        Some(acc) => lcm_period(acc, p),
                        None => p,
                    });
                }
            }
            Ok(period.unwrap_or(DEFAULT_PERIOD_STEPS))
        }
        _ => Ok(DEFAULT_PERIOD_STEPS),
    }
}

/// Evaluate an `Events` node (`Notes`, `Euclidean`, or `Transform` chain) over the half-open
/// section-local 16th-note interval `[win_start, win_end)`, applying section conductor swing
/// when no explicit `TransformOp::Swing` exists in the chain, and section `HarmonyIn` when no
/// explicit `TransformOp::Follow` overrides harmony.
pub fn evaluate_events_window(
    graph: &ProjectGraph,
    node_id: NodeId,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
) -> Result<Vec<EvalEvent>> {
    if win_end <= win_start {
        return Ok(Vec::new());
    }
    let has_swing = chain_has_explicit_swing(graph, node_id, env, 0);
    let has_follow = chain_has_explicit_follow(graph, node_id, env, 0);

    let sub_env = EventEvalEnv {
        harmony_source: if has_follow { None } else { env.harmony_source },
        ..*env
    };

    let mut events = if !has_swing && env.section_swing > SWING_ACTIVE_EPS {
        let raw = evaluate_node_raw(
            graph,
            node_id,
            &sub_env,
            win_start - SWING_LOOKBACK_STEPS,
            win_end + SWING_LOOKAHEAD_STEPS,
            0,
        )?;
        apply_swing_window(raw, env.section_swing, win_start, win_end)
    } else {
        evaluate_node_raw(graph, node_id, &sub_env, win_start, win_end, 0)?
    };

    // Apply section `HarmonyIn` shift to remaining Degree pitches when no `Follow` overrode it.
    if !has_follow && sub_env.harmony_source.is_some() {
        for ev in &mut events {
            let h = sub_env.harmony_at(graph, ev.step_pos);
            if h != 0 {
                ev.pitch.apply_harmony_shift(h);
            }
        }
    }

    sort_eval_events(&mut events);
    Ok(events)
}

/// Filter and transpose `events` through a [`WirePayload::Events`] ([`EventRoute`]).
pub fn filter_events_by_route(
    graph: &ProjectGraph,
    events: Vec<EvalEvent>,
    route: EventRoute,
    env: &EventEvalEnv<'_>,
) -> Vec<EvalEvent> {
    let mut out = Vec::with_capacity(events.len());
    for mut ev in events {
        if !route.matches_velocity(ev.velocity) {
            continue;
        }
        let harmony = env.harmony_at(graph, ev.step_pos);
        match ev.pitch.resolve_tones(env.scale, harmony) {
            None => {
                if !route.is_full_key_range() {
                    continue;
                }
                if let Some(root) = route.root_override {
                    ev.pitch = EvalPitch::Midi(i16::from(route.apply_pitch(root)));
                } else if route.transpose != 0 {
                    ev.pitch = EvalPitch::Midi(i16::from(route.apply_pitch(60)));
                }
            }
            Some(tones) => {
                let matched: Vec<u8> = tones
                    .into_iter()
                    .filter(|&m| route.matches(m, ev.velocity))
                    .map(|m| route.apply_pitch(m))
                    .collect();
                if matched.is_empty() {
                    continue;
                }
                ev.pitch = if matched.len() == 1 {
                    EvalPitch::Midi(i16::from(matched[0]))
                } else {
                    EvalPitch::Voices(matched)
                };
            }
        }
        out.push(ev);
    }
    out
}

/// Evaluate one directed event wire over `[win_start, win_end)`, applying its
/// [`WirePayload::Events`] route filter when present.
pub fn evaluate_event_wire_window(
    graph: &ProjectGraph,
    wire: &SmartWire,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
) -> Result<Vec<EvalEvent>> {
    let events = evaluate_events_window(graph, wire.from.0, env, win_start, win_end)?;
    let WirePayload::Events(route) = wire.payload else {
        return Ok(events);
    };
    let no_harmony_env = EventEvalEnv {
        harmony_source: None,
        ..*env
    };
    let mut filtered = filter_events_by_route(graph, events, route, &no_harmony_env);
    sort_eval_events(&mut filtered);
    Ok(filtered)
}

fn subtree_has_active_node(
    graph: &ProjectGraph,
    node_id: NodeId,
    active: &BTreeSet<NodeId>,
    depth: usize,
) -> bool {
    if depth > MAX_EVENT_DAG_DEPTH {
        return false;
    }
    if active.contains(&node_id) {
        return true;
    }
    graph.wires().values().any(|w| {
        !w.muted
            && w.to.0 == node_id
            && matches!(w.to.1, InPort::MainIn | InPort::SideIn | InPort::Events)
            && graph
                .node(w.from.0)
                .and_then(|n| out_port_signal(&n.body, w.from.1))
                == Some(SignalKind::Events)
            && subtree_has_active_node(graph, w.from.0, active, depth + 1)
    })
}

pub(crate) fn evaluate_port_input_raw(
    graph: &ProjectGraph,
    dst_node_id: NodeId,
    port: InPort,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
    depth: usize,
) -> Result<Vec<EvalEvent>> {
    let mut port_env = *env;
    if let Some(active) = env.active_nodes {
        if active.contains(&dst_node_id) && !env.ancestor_activated {
            let any_feeder_active = graph.wires().values().any(|w| {
                !w.muted
                    && w.to == (dst_node_id, port)
                    && graph
                        .node(w.from.0)
                        .and_then(|n| out_port_signal(&n.body, w.from.1))
                        == Some(SignalKind::Events)
                    && subtree_has_active_node(graph, w.from.0, active, 0)
            });
            if !any_feeder_active {
                port_env.ancestor_activated = true;
            }
        }
    }
    let mut out = Vec::new();
    let mut count = 0usize;
    for w in graph.wires().values() {
        if w.muted
            || w.to != (dst_node_id, port)
            || graph
                .node(w.from.0)
                .and_then(|n| out_port_signal(&n.body, w.from.1))
                != Some(SignalKind::Events)
        {
            continue;
        }
        let mut slice = evaluate_node_raw(graph, w.from.0, &port_env, win_start, win_end, depth)?;
        if let WirePayload::Events(route) = w.payload {
            slice = filter_events_by_route(graph, slice, route, &port_env);
        }
        count += 1;
        if count == 1 {
            out = slice;
        } else {
            out.append(&mut slice);
        }
    }
    if count > 1 {
        sort_eval_events(&mut out);
    }
    Ok(out)
}

pub(crate) fn sort_eval_events(events: &mut [EvalEvent]) {
    events.sort_by(|a, b| {
        a.step_pos
            .total_cmp(&b.step_pos)
            .then_with(|| a.source_node.cmp(&b.source_node))
    });
}

pub(crate) fn upstream_event_source(
    graph: &ProjectGraph,
    node_id: NodeId,
    port: InPort,
) -> Option<NodeId> {
    graph
        .wires()
        .values()
        .find(|w| {
            !w.muted
                && w.to == (node_id, port)
                && graph
                    .node(w.from.0)
                    .and_then(|n| out_port_signal(&n.body, w.from.1))
                    == Some(SignalKind::Events)
        })
        .map(|w| w.from.0)
}

pub(crate) fn upstream_control_source(
    graph: &ProjectGraph,
    node_id: NodeId,
    port: InPort,
) -> Option<NodeId> {
    graph
        .wires()
        .values()
        .find(|w| {
            !w.muted
                && w.to == (node_id, port)
                && graph
                    .node(w.from.0)
                    .and_then(|n| out_port_signal(&n.body, w.from.1))
                    == Some(SignalKind::Control)
        })
        .map(|w| w.from.0)
}

fn chain_has_explicit_swing(
    graph: &ProjectGraph,
    node_id: NodeId,
    env: &EventEvalEnv<'_>,
    depth: usize,
) -> bool {
    if depth > MAX_EVENT_DAG_DEPTH {
        return false;
    }
    let Some(node) = graph.node(node_id) else {
        return false;
    };
    match &node.body {
        NodeBody::Transform(op) => {
            let muted = env.is_node_muted(node_id, node.muted);
            if !muted && matches!(op, TransformOp::Swing { .. }) {
                return true;
            }
            let main_has = upstream_event_source(graph, node_id, InPort::MainIn)
                .is_some_and(|m| chain_has_explicit_swing(graph, m, env, depth + 1));
            let side_has = matches!(
                op,
                TransformOp::Concat | TransformOp::Stack | TransformOp::Every { .. }
            ) && graph.wires().values().any(|w| {
                !w.muted
                    && w.to == (node_id, InPort::SideIn)
                    && graph
                        .node(w.from.0)
                        .and_then(|n| out_port_signal(&n.body, w.from.1))
                        == Some(SignalKind::Events)
                    && chain_has_explicit_swing(graph, w.from.0, env, depth + 1)
            });
            main_has || side_has
        }
        NodeBody::Variation(_) => upstream_event_source(graph, node_id, InPort::MainIn)
            .is_some_and(|m| chain_has_explicit_swing(graph, m, env, depth + 1)),
        NodeBody::Split(_) => graph.wires().values().any(|w| {
            !w.muted
                && w.to == (node_id, InPort::Events)
                && chain_has_explicit_swing(graph, w.from.0, env, depth + 1)
        }),
        _ => false,
    }
}

fn chain_has_explicit_follow(
    graph: &ProjectGraph,
    node_id: NodeId,
    env: &EventEvalEnv<'_>,
    depth: usize,
) -> bool {
    if depth > MAX_EVENT_DAG_DEPTH {
        return false;
    }
    let Some(node) = graph.node(node_id) else {
        return false;
    };
    match &node.body {
        NodeBody::Transform(op) => {
            let muted = env.is_node_muted(node_id, node.muted);
            if !muted
                && matches!(op, TransformOp::Follow { .. })
                && upstream_control_source(graph, node_id, InPort::SideIn).is_some()
            {
                return true;
            }
            upstream_event_source(graph, node_id, InPort::MainIn)
                .is_some_and(|m| chain_has_explicit_follow(graph, m, env, depth + 1))
        }
        NodeBody::Variation(_) => upstream_event_source(graph, node_id, InPort::MainIn)
            .is_some_and(|m| chain_has_explicit_follow(graph, m, env, depth + 1)),
        NodeBody::Split(_) => graph.wires().values().any(|w| {
            !w.muted
                && w.to == (node_id, InPort::Events)
                && chain_has_explicit_follow(graph, w.from.0, env, depth + 1)
        }),
        _ => false,
    }
}

pub(crate) fn evaluate_node_raw(
    graph: &ProjectGraph,
    node_id: NodeId,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
    depth: usize,
) -> Result<Vec<EvalEvent>> {
    ensure!(
        depth <= MAX_EVENT_DAG_DEPTH,
        "Events DAG depth exceeds {MAX_EVENT_DAG_DEPTH}"
    );
    if win_end <= win_start {
        return Ok(Vec::new());
    }
    let node = graph
        .node(node_id)
        .with_context(|| format!("Events node {node_id} missing"))?;
    let muted = env.is_node_muted(node_id, node.muted);
    let is_bound = env
        .section_bound_nodes
        .is_some_and(|b| b.contains(&node_id));
    let is_active_here = env.active_nodes.is_none_or(|a| a.contains(&node_id));

    let phase_shift = if env.ancestor_activated {
        0.0
    } else {
        env.node_phase_offsets
            .and_then(|m| m.get(&node_id).copied())
            .map_or(0.0, f64::from)
    };
    let transpose_st = if env.ancestor_activated {
        0
    } else {
        env.node_transposes
            .and_then(|m| m.get(&node_id).copied())
            .unwrap_or(0)
    };

    let q_start = win_start - phase_shift;
    let q_end = win_end - phase_shift;

    let mut events = match &node.body {
        NodeBody::Notes(spec) => {
            if muted {
                return Ok(Vec::new());
            }
            if env.active_nodes.is_some() && !is_active_here && !env.ancestor_activated {
                return Ok(Vec::new());
            }
            if env.solo_nodes.is_some_and(|s| !s.contains(&node_id)) {
                return Ok(Vec::new());
            }
            eval_notes_spec(node_id, spec, env, q_start, q_end)
        }
        NodeBody::Euclidean(spec) => {
            if muted {
                return Ok(Vec::new());
            }
            if env.active_nodes.is_some() && !is_active_here && !env.ancestor_activated {
                return Ok(Vec::new());
            }
            if env.solo_nodes.is_some_and(|s| !s.contains(&node_id)) {
                return Ok(Vec::new());
            }
            eval_euclid_spec(graph, node_id, spec, env, q_start, q_end)
        }
        NodeBody::Transform(op) => {
            if is_bound && !is_active_here && !env.ancestor_activated {
                return Ok(Vec::new());
            }
            let Some(main_id) = upstream_event_source(graph, node_id, InPort::MainIn) else {
                return Ok(Vec::new());
            };
            let mut sub_env = *env;
            if env.active_nodes.is_some() && is_active_here {
                sub_env.active_windows = None;
            }
            if node.solo {
                sub_env.solo_nodes = None;
            }
            if muted {
                // Bypassed Transform passes `MainIn` straight through unchanged.
                evaluate_port_input_raw(
                    graph,
                    node_id,
                    InPort::MainIn,
                    &sub_env,
                    q_start,
                    q_end,
                    depth + 1,
                )?
            } else {
                apply_transform_op(
                    graph,
                    node_id,
                    op,
                    main_id,
                    &sub_env,
                    q_start,
                    q_end,
                    depth + 1,
                )?
            }
        }
        NodeBody::Variation(spec) => {
            if is_bound && !is_active_here && !env.ancestor_activated {
                return Ok(Vec::new());
            }
            let mut sub_env = *env;
            if env.active_nodes.is_some() && is_active_here {
                sub_env.active_windows = None;
            }
            if node.solo {
                sub_env.solo_nodes = None;
            }
            if muted {
                evaluate_port_input_raw(
                    graph,
                    node_id,
                    InPort::MainIn,
                    &sub_env,
                    q_start,
                    q_end,
                    depth + 1,
                )?
            } else {
                eval_variation_spec(graph, node_id, spec, &sub_env, q_start, q_end, depth + 1)?
            }
        }
        NodeBody::Split(_) => {
            if muted {
                return Ok(Vec::new());
            }
            if is_bound && !is_active_here && !env.ancestor_activated {
                return Ok(Vec::new());
            }
            let mut sub_env = *env;
            if env.active_nodes.is_some() && is_active_here {
                sub_env.active_windows = None;
            }
            if node.solo {
                sub_env.solo_nodes = None;
            }
            evaluate_port_input_raw(
                graph,
                node_id,
                InPort::Events,
                &sub_env,
                q_start,
                q_end,
                depth + 1,
            )?
        }
        _ => return Ok(Vec::new()),
    };

    if phase_shift != 0.0 {
        events.retain_mut(|ev| {
            ev.step_pos += phase_shift;
            ev.step_pos >= win_start - EVENT_WINDOW_EPS && ev.step_pos < win_end - EVENT_WINDOW_EPS
        });
    }
    if !env.ancestor_activated {
        if let Some(&(w_start, w_end)) = env.active_windows.and_then(|m| m.get(&node_id)) {
            let ws = f64::from(w_start);
            let we = f64::from(w_end);
            events.retain(|ev| {
                ev.step_pos >= ws - EVENT_WINDOW_EPS && ev.step_pos < we - EVENT_WINDOW_EPS
            });
        }
    }
    if transpose_st != 0 {
        for ev in &mut events {
            ev.pitch.apply_semitone_transpose(transpose_st);
        }
    }
    Ok(events)
}

fn eval_notes_spec(
    node_id: NodeId,
    spec: &NotesSpec,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
) -> Vec<EvalEvent> {
    if spec.events.is_empty() {
        return Vec::new();
    }
    let total_ticks = spec.total_ticks(env.time_signature).max(MIN_DUR_TICKS);
    let period = ticks_to_steps(total_ticks).max(MIN_PERIOD_STEPS);
    let clock_offset = match spec.clock {
        PhraseClock::Section => 0.0,
        PhraseClock::Song => env.section_start_song_step,
    };
    let c_win_start = win_start + clock_offset;
    let c_win_end = win_end + clock_offset;

    let mut ordered: Vec<&NoteSpan> = spec.events.iter().collect();
    ordered.sort_by_key(|ev| (ev.start_tick, ev.dur_tick));

    // Merge contiguous `tie_next` sustain chains with matching pitch sets into one onset.
    let mut consumed = vec![false; ordered.len()];
    let mut merged: Vec<(&NoteSpan, u32, bool)> = Vec::with_capacity(ordered.len());
    for i in 0..ordered.len() {
        if consumed[i] {
            continue;
        }
        let head = ordered[i];
        let mut eff_dur = head.dur_tick.max(MIN_DUR_TICKS);
        let mut eff_slide = head.slide;
        let mut cur_end = head.start_tick.saturating_add(eff_dur);
        let mut cur_tie = head.tie_next;
        let mut search_from = i + 1;
        while cur_tie {
            let mut found = None;
            for j in search_from..ordered.len() {
                if consumed[j] {
                    continue;
                }
                let cand = ordered[j];
                if cand.start_tick > cur_end {
                    break;
                }
                if cand.start_tick == cur_end && cand.notes == head.notes {
                    found = Some(j);
                    break;
                }
            }
            if let Some(j) = found {
                consumed[j] = true;
                let cont = ordered[j];
                eff_dur = eff_dur.saturating_add(cont.dur_tick).min(MAX_DUR_TICKS);
                cur_end = cont.start_tick.saturating_add(cont.dur_tick);
                eff_slide |= cont.slide;
                cur_tie = cont.tie_next;
                search_from = j + 1;
            } else {
                break;
            }
        }
        merged.push((head, eff_dur, eff_slide));
    }

    let first_cycle = ((c_win_start - 1.0) / period).floor() as i64;
    let last_cycle = ((c_win_end + 1.0) / period).floor() as i64;

    let mut out = Vec::new();
    for cycle in first_cycle..=last_cycle {
        let cycle_origin = (cycle as f64) * period;
        for (ord, &(span_ev, eff_dur_tick, eff_slide)) in merged.iter().enumerate() {
            if span_ev.start_tick >= total_ticks {
                continue;
            }
            if let Some(cond) = span_ev.condition {
                let pass = if cycle >= 0 {
                    u64::from((cycle as u32).saturating_add(1))
                } else {
                    (cycle.rem_euclid(i64::from(cond.every.max(1))) as u64).saturating_add(1)
                };
                if !cond.matches(pass) {
                    continue;
                }
            }
            if span_ev.probability < 1.0 {
                let hash_tick = cycle
                    .saturating_mul(i64::from(total_ticks))
                    .saturating_add(i64::from(span_ev.start_tick));
                if span_ev.probability <= 0.0
                    || det_hash(0, node_id.get(), hash_tick, ord as u32) >= span_ev.probability
                {
                    continue;
                }
            }
            let base_pos = (cycle_origin + ticks_to_steps(span_ev.start_tick)) - clock_offset;
            let base_gate = ticks_to_steps_f32(eff_dur_tick).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
            let base_vel = span_ev.velocity.clamp(0.0, 1.0);
            let pitch = EvalPitch::from_specs(&span_ev.notes, env.capo);
            let r = span_ev.ratchet.clamp(1, MAX_RATCHET);

            if r <= 1 {
                if base_pos >= win_start - EVENT_WINDOW_EPS && base_pos < win_end - EVENT_WINDOW_EPS
                {
                    out.push(EvalEvent {
                        step_pos: base_pos,
                        gate: base_gate,
                        pitch,
                        velocity: base_vel,
                        slide: eff_slide,
                        locks: span_ev.locks.clone(),
                        source_node: node_id,
                    });
                }
            } else {
                let sub_span = ticks_to_steps(eff_dur_tick) / f64::from(r);
                let sub_gate = (base_gate / f32::from(r)).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
                for k in 0..r {
                    let pos = base_pos + f64::from(k) * sub_span;
                    if pos >= win_start - EVENT_WINDOW_EPS && pos < win_end - EVENT_WINDOW_EPS {
                        out.push(EvalEvent {
                            step_pos: pos,
                            gate: sub_gate,
                            pitch: pitch.clone(),
                            velocity: base_vel,
                            slide: eff_slide && (k + 1 == r),
                            locks: span_ev.locks.clone(),
                            source_node: node_id,
                        });
                    }
                }
            }
        }
    }
    out
}

fn eval_euclid_spec(
    graph: &ProjectGraph,
    node_id: NodeId,
    spec: &EuclidSpec,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
) -> Vec<EvalEvent> {
    let steps = u16::from(spec.steps.max(1));
    let first_step = win_start.floor() as i64;
    let last_step = win_end.ceil() as i64;
    let song_step_offset = match spec.clock {
        PhraseClock::Section => 0_i64,
        PhraseClock::Song => env.section_start_song_step.round() as i64,
    };
    let mut out = Vec::new();

    for s in first_step..=last_step {
        let pos = s as f64;
        if pos < win_start - EVENT_WINDOW_EPS || pos >= win_end - EVENT_WINDOW_EPS {
            continue;
        }
        let clock_s = s.saturating_add(song_step_offset);
        let cctx = env.control_ctx(pos);
        let pulses = resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_PULSES, &cctx)
            .map_or(u16::from(spec.pulses), |v| v.round().max(0.0) as u16)
            .min(steps);
        let rotate = resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_ROTATE, &cctx)
            .map_or(i16::from(spec.rotate), |v| {
                v.round().clamp(EUCLID_ROTATE_MIN, EUCLID_ROTATE_MAX) as i16
            });
        if !euclidean_hit(pulses, steps, rotate, clock_s) {
            continue;
        }
        let base_vel = resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_VELOCITY, &cctx)
            .unwrap_or(spec.velocity)
            .clamp(0.0, 1.0);
        let accent = resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_ACCENT, &cctx)
            .unwrap_or(spec.accent)
            .clamp(0.0, 1.0);
        let gate = resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_GATE, &cctx)
            .unwrap_or(spec.gate)
            .clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
        let vel = if accent > 0.0 && clock_s.rem_euclid(EUCLID_ACCENT_STRIDE) == 0 {
            (base_vel + accent * (1.0 - base_vel)).clamp(0.0, 1.0)
        } else {
            base_vel
        };
        let pitch_spec = resolve_euclid_pitch(graph, node_id, spec, &cctx);
        out.push(EvalEvent {
            step_pos: pos,
            gate,
            pitch: EvalPitch::from_spec_with_capo(pitch_spec, env.capo),
            velocity: vel,
            slide: false,
            locks: Vec::new(),
            source_node: node_id,
        });
    }
    out
}

fn resolve_euclid_pitch(
    graph: &ProjectGraph,
    node_id: NodeId,
    spec: &EuclidSpec,
    cctx: &ControlEvalCtx<'_>,
) -> PitchSpec {
    use crate::graph::nodes::NodeSpec;
    let mode_t = ParamTarget::node(node_id, EuclidSpec::PARAM_PITCH_MODE);
    let val_t = ParamTarget::node(node_id, EuclidSpec::PARAM_PITCH_VALUE);
    let has_override = |t: ParamTarget, pid: ParamId| -> bool {
        cctx.pins.is_some_and(|m| m.contains_key(&t))
            || cctx.live.is_some_and(|m| m.contains_key(&t))
            || graph
                .wires()
                .values()
                .any(|w| !w.muted && w.to == (node_id, InPort::Param(pid)))
    };
    let mode_mod = has_override(mode_t, EuclidSpec::PARAM_PITCH_MODE);
    let val_mod = has_override(val_t, EuclidSpec::PARAM_PITCH_VALUE);
    if !mode_mod && !val_mod {
        return spec.pitch;
    }
    let mut temp = *spec;
    if mode_mod {
        if let Some(v) =
            resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_PITCH_MODE, cctx)
        {
            temp.write_denorm_param(EuclidSpec::PARAM_PITCH_MODE.0, v);
        }
    }
    if val_mod {
        if let Some(v) =
            resolve_node_param_denorm(graph, node_id, EuclidSpec::PARAM_PITCH_VALUE, cctx)
        {
            temp.write_denorm_param(EuclidSpec::PARAM_PITCH_VALUE.0, v);
        }
    }
    temp.pitch
}

fn eval_pitch_to_specs(pitch: &EvalPitch, scale: &ScaleSpec) -> Vec<PitchSpec> {
    match pitch {
        EvalPitch::Trigger => vec![PitchSpec::Trigger],
        EvalPitch::Midi(m) => vec![PitchSpec::Midi((*m).clamp(0, 127) as u8)],
        EvalPitch::Degree {
            degree,
            accidental,
            octave,
            chord,
            semitone_offset,
        } => {
            if *semitone_offset == 0
                && (-64..=64).contains(degree)
                && *degree != 0
                && (-6..=6).contains(accidental)
                && (-5..=5).contains(octave)
                && chord.voice_count() <= MAX_CHORD_TONES
            {
                vec![PitchSpec::Degree {
                    degree: *degree as i8,
                    accidental: *accidental,
                    octave: *octave,
                    chord: *chord,
                }]
            } else {
                pitch
                    .resolve_tones(scale, 0)
                    .unwrap_or_default()
                    .into_iter()
                    .take(MAX_CHORD_TONES)
                    .map(PitchSpec::Midi)
                    .collect()
            }
        }
        EvalPitch::Voices(tones) => tones
            .iter()
            .copied()
            .take(MAX_CHORD_TONES)
            .map(PitchSpec::Midi)
            .collect(),
        EvalPitch::Chord(items) => {
            let mut specs = Vec::new();
            let mut voice_count = 0usize;
            for item in items {
                for ps in eval_pitch_to_specs(item, scale) {
                    let vc = match ps {
                        PitchSpec::Degree { chord, .. } => chord.voice_count(),
                        PitchSpec::Midi(_) | PitchSpec::Trigger => 1,
                    };
                    if voice_count + vc <= MAX_CHORD_TONES && specs.len() < MAX_CHORD_TONES {
                        voice_count += vc;
                        specs.push(ps);
                    }
                }
            }
            if specs.is_empty() {
                pitch.resolve_tones(scale, 0).map_or_else(
                    || vec![PitchSpec::Trigger],
                    |ts| {
                        ts.into_iter()
                            .take(MAX_CHORD_TONES)
                            .map(PitchSpec::Midi)
                            .collect()
                    },
                )
            } else {
                specs
            }
        }
    }
}

/// Evaluate one full bar-aligned cycle period of any `Events` node (`Notes`, `Euclidean`,
/// `Transform`, or `Split`) into an editable rational `960 PPQ` [`NotesSpec`].
pub fn bake_events_node_to_notes_spec(
    project: &Project,
    section_id: Option<NodeId>,
    node_id: NodeId,
) -> Result<NotesSpec> {
    use crate::graph::nodes::NodeSpec;

    let node = project
        .graph
        .node(node_id)
        .with_context(|| format!("Events node {node_id} does not exist"))?;
    ensure!(
        out_port_signal(&node.body, OutPort::Out) == Some(SignalKind::Events),
        "Node '{}' ({node_id}) does not emit Events",
        node.name
    );

    let sec_id = section_id.unwrap_or(project.start_section);
    let resolved = if project
        .graph
        .node(sec_id)
        .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
    {
        Some(project.resolve_section(sec_id)?)
    } else {
        None
    };

    let section_start_song_step = super::walk::walk_score(project)
        .ok()
        .and_then(|tl| {
            tl.spans
                .iter()
                .find(|s| s.section_id == sec_id)
                .map(|s| s.start_step as f64)
        })
        .unwrap_or(0.0);

    let bpm = resolved.as_ref().map_or(project.meta.bpm, |r| r.bpm);
    let time_signature = resolved
        .as_ref()
        .map_or(project.meta.time_signature, |r| r.time_signature);
    let scale = resolved.as_ref().map_or(&project.meta.scale, |r| &r.scale);
    let section_swing = resolved.as_ref().map_or(project.meta.swing, |r| r.swing);
    let capo = resolved.as_ref().map_or(0, |r| r.capo);
    let harmony_source = resolved.as_ref().and_then(|r| r.harmony_source);

    let env = EventEvalEnv {
        section_start_song_step,
        bpm,
        time_signature,
        scale,
        section_swing,
        capo,
        harmony_source,
        pins: resolved.as_ref().map(|r| &r.pins),
        live: None,
        active_nodes: None,
        active_windows: None,
        section_bound_nodes: None,
        solo_nodes: None,
        mute_overrides: resolved.as_ref().map(|r| &r.mute_overrides),
        node_phase_offsets: resolved.as_ref().map(|r| &r.phase_offsets),
        node_transposes: resolved.as_ref().map(|r| &r.transposes),
        unmute_node: Some(node_id),
        ancestor_activated: true,
    };

    let raw_period = event_node_period_steps_in(&project.graph, node_id, time_signature)?;
    let spb = time_signature.steps_per_bar().max(1) as f64;
    let bar_aligned = lcm_period(raw_period, spb);
    let aligned_bars = (bar_aligned / spb).ceil();
    let length_bars = if aligned_bars <= f64::from(MAX_BARS_PER_PATTERN) {
        aligned_bars.clamp(1.0, f64::from(MAX_BARS_PER_PATTERN)) as u16
    } else {
        (raw_period / spb)
            .ceil()
            .clamp(1.0, f64::from(MAX_BARS_PER_PATTERN)) as u16
    };
    let bake_steps = f64::from(length_bars) * spb;
    let evaluated = evaluate_events_window(&project.graph, node_id, &env, 0.0, bake_steps)?;

    let mut spec = NotesSpec {
        length_bars,
        events: Vec::with_capacity(evaluated.len().min(4_096)),
        ..NotesSpec::default()
    };
    let max_ticks = spec.total_ticks(time_signature).max(MIN_DUR_TICKS);

    for ev in evaluated.into_iter().take(4_096) {
        if !ev.step_pos.is_finite() || ev.step_pos < -EVENT_WINDOW_EPS {
            continue;
        }
        let start_tick = steps_to_ticks(ev.step_pos.max(0.0)).min(max_ticks.saturating_sub(1));
        let dur_tick = steps_to_ticks(f64::from(ev.gate)).clamp(MIN_DUR_TICKS, MAX_DUR_TICKS);
        let notes = eval_pitch_to_specs(&ev.pitch, scale);
        if notes.is_empty() {
            continue;
        }
        let locks: Vec<(ParamTarget, f32)> = ev
            .locks
            .into_iter()
            .filter(|&(t, v)| v.is_finite() && project.graph.is_valid_param_target(t, true))
            .take(MAX_LOCKS_PER_NOTE)
            .map(|(t, v)| (t, v.clamp(0.0, 1.0)))
            .collect();

        let mut span =
            NoteSpan::chord(start_tick, dur_tick, notes).with_velocity(ev.velocity.clamp(0.0, 1.0));
        span.slide = ev.slide;
        span.locks = locks;
        spec.events.push(span);
    }

    spec.validate_spec()?;
    Ok(spec)
}

fn eval_variation_spec(
    graph: &ProjectGraph,
    node_id: NodeId,
    spec: &VariationSpec,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
    depth: usize,
) -> Result<Vec<EvalEvent>> {
    let period = event_node_period_depth(graph, node_id, env.time_signature, depth)
        .unwrap_or(DEFAULT_PERIOD_STEPS)
        .max(MIN_PERIOD_STEPS);
    let max_delta_steps = spec
        .overrides
        .iter()
        .map(|ov| ticks_to_steps(ov.tick_delta.unsigned_abs()))
        .fold(0.0_f64, f64::max);

    let upstream = evaluate_port_input_raw(
        graph,
        node_id,
        InPort::MainIn,
        env,
        win_start - max_delta_steps,
        win_end + max_delta_steps,
        depth,
    )?;

    let mut out = Vec::with_capacity(upstream.len() + spec.additions.len());
    for mut ev in upstream {
        let local_step = ev.step_pos.rem_euclid(period);
        let ev_tick = (local_step * f64::from(TICKS_PER_STEP)).round() as u32;
        if spec.muted_ticks.iter().any(|&mt| mt.abs_diff(ev_tick) <= 2) {
            continue;
        }
        if let Some(ov) = spec
            .overrides
            .iter()
            .find(|ov| ov.target_tick.abs_diff(ev_tick) <= 2)
        {
            if ov.tick_delta != 0 {
                ev.step_pos += f64::from(ov.tick_delta) / f64::from(TICKS_PER_STEP);
            }
            if ov.transpose_semitones != 0 {
                ev.pitch.apply_semitone_transpose(ov.transpose_semitones);
            }
            if let Some(v) = ov.velocity {
                ev.velocity = v.clamp(0.01, 1.0);
            }
            if let Some(gs) = ov.gate_scale {
                ev.gate = (ev.gate * gs).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
            }
        }
        if ev.step_pos < win_start - EVENT_WINDOW_EPS || ev.step_pos >= win_end - EVENT_WINDOW_EPS {
            continue;
        }
        let cctx = env.control_ctx(ev.step_pos);
        let tr = resolve_node_param_denorm(graph, node_id, VariationSpec::PARAM_TRANSPOSE, &cctx)
            .map_or(spec.transpose, |v| {
                v.round().clamp(
                    f32::from(VARIATION_TRANSPOSE_MIN),
                    f32::from(VARIATION_TRANSPOSE_MAX),
                ) as i8
            });
        let vs =
            resolve_node_param_denorm(graph, node_id, VariationSpec::PARAM_VELOCITY_SCALE, &cctx)
                .unwrap_or(spec.velocity_scale)
                .clamp(VARIATION_VEL_SCALE_MIN, VARIATION_VEL_SCALE_MAX);
        if tr != 0 {
            ev.pitch.apply_semitone_transpose(tr);
        }
        ev.velocity = (ev.velocity * vs).clamp(0.0, 1.0);
        if ev.velocity > 0.0 {
            out.push(ev);
        }
    }

    if !spec.additions.is_empty() {
        let spb = env.time_signature.steps_per_bar().max(1) as f64;
        let length_bars = ((period / spb)
            .ceil()
            .clamp(1.0, f64::from(MAX_BARS_PER_PATTERN))) as u16;
        let add_notes = NotesSpec {
            length_bars,
            events: spec.additions.clone(),
            ..NotesSpec::default()
        };
        let mut added = eval_notes_spec(node_id, &add_notes, env, win_start, win_end);
        for ev in &mut added {
            let cctx = env.control_ctx(ev.step_pos);
            let tr =
                resolve_node_param_denorm(graph, node_id, VariationSpec::PARAM_TRANSPOSE, &cctx)
                    .map_or(spec.transpose, |v| {
                        v.round().clamp(
                            f32::from(VARIATION_TRANSPOSE_MIN),
                            f32::from(VARIATION_TRANSPOSE_MAX),
                        ) as i8
                    });
            let vs = resolve_node_param_denorm(
                graph,
                node_id,
                VariationSpec::PARAM_VELOCITY_SCALE,
                &cctx,
            )
            .unwrap_or(spec.velocity_scale)
            .clamp(VARIATION_VEL_SCALE_MIN, VARIATION_VEL_SCALE_MAX);
            if tr != 0 {
                ev.pitch.apply_semitone_transpose(tr);
            }
            ev.velocity = (ev.velocity * vs).clamp(0.0, 1.0);
        }
        added.retain(|ev| ev.velocity > 0.0);
        out.append(&mut added);
    }

    sort_eval_events(&mut out);
    Ok(out)
}

/// Multi-hop evaluation result carrying the upstream causal chain, contributing root material
/// event streams, and final evaluated output events over a bounded section/pass window.
#[derive(Clone, Debug, PartialEq)]
pub struct ProvenanceEval {
    pub target: NodeId,
    pub window_steps: f64,
    /// Ordered causal upstream nodes leading into `target` (root materials first, `target` last).
    pub chain_nodes: Vec<NodeId>,
    /// Contributing root Material/Generator inputs (`(source_node_id, evaluated_events)`).
    pub inputs: Vec<(NodeId, Vec<EvalEvent>)>,
    /// Final evaluated events emitted by `target` over `[win_start, win_end)`.
    pub outputs: Vec<EvalEvent>,
}

fn collect_event_provenance_chain(
    graph: &ProjectGraph,
    node_id: NodeId,
    depth: usize,
    visited: &mut BTreeSet<NodeId>,
    chain_out: &mut Vec<NodeId>,
    roots_out: &mut Vec<NodeId>,
) {
    if depth > MAX_EVENT_DAG_DEPTH || !visited.insert(node_id) {
        return;
    }
    let Some(node) = graph.node(node_id) else {
        return;
    };
    let mut parents: Vec<NodeId> = graph
        .wires()
        .values()
        .filter(|w| {
            !w.muted
                && w.to.0 == node_id
                && matches!(w.to.1, InPort::MainIn | InPort::SideIn | InPort::Events)
                && graph
                    .node(w.from.0)
                    .and_then(|n| out_port_signal(&n.body, w.from.1))
                    == Some(SignalKind::Events)
        })
        .map(|w| w.from.0)
        .collect();
    parents.sort();
    parents.dedup();
    for p in parents {
        collect_event_provenance_chain(graph, p, depth + 1, visited, chain_out, roots_out);
    }
    if matches!(node.body, NodeBody::Notes(_) | NodeBody::Euclidean(_)) {
        roots_out.push(node_id);
    }
    chain_out.push(node_id);
}

/// Evaluate any arbitrary-depth `Events` node (`Notes`, `Euclidean`, `Transform`, `Variation`,
/// `Split`) over `[win_start, win_end)` in section/pass context, returning full multi-hop
/// provenance (`chain_nodes`, contributing root `inputs`, and final `outputs`).
pub fn evaluate_events_window_with_provenance(
    project: &Project,
    section_id: Option<NodeId>,
    pass: Option<u8>,
    target: NodeId,
    win_start: f64,
    win_end: f64,
) -> Result<ProvenanceEval> {
    let node = project
        .graph
        .node(target)
        .with_context(|| format!("Events node {target} does not exist"))?;
    ensure!(
        out_port_signal(&node.body, OutPort::Out) == Some(SignalKind::Events),
        "Node '{}' ({target}) does not emit Events",
        node.name
    );

    let sec_id = section_id.unwrap_or(project.start_section);
    let resolved = if project
        .graph
        .node(sec_id)
        .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
    {
        Some(project.resolve_section_for_pass(sec_id, pass)?)
    } else {
        None
    };
    let section_start_song_step = super::walk::walk_score(project)
        .ok()
        .and_then(|tl| {
            tl.spans
                .iter()
                .find(|s| {
                    s.section_id == sec_id && pass.is_none_or(|p| u16::from(p) == s.pass_index)
                })
                .or_else(|| tl.spans.iter().find(|s| s.section_id == sec_id))
                .map(|s| s.start_step as f64)
        })
        .unwrap_or(0.0);

    let bpm = resolved.as_ref().map_or(project.meta.bpm, |r| r.bpm);
    let time_signature = resolved
        .as_ref()
        .map_or(project.meta.time_signature, |r| r.time_signature);
    let scale = resolved.as_ref().map_or(&project.meta.scale, |r| &r.scale);
    let section_swing = resolved.as_ref().map_or(project.meta.swing, |r| r.swing);
    let capo = resolved.as_ref().map_or(0, |r| r.capo);
    let harmony_source = resolved.as_ref().and_then(|r| r.harmony_source);

    let env = EventEvalEnv {
        section_start_song_step,
        bpm,
        time_signature,
        scale,
        section_swing,
        capo,
        harmony_source,
        pins: resolved.as_ref().map(|r| &r.pins),
        live: None,
        active_nodes: None,
        active_windows: None,
        section_bound_nodes: None,
        solo_nodes: None,
        mute_overrides: resolved.as_ref().map(|r| &r.mute_overrides),
        node_phase_offsets: resolved.as_ref().map(|r| &r.phase_offsets),
        node_transposes: resolved.as_ref().map(|r| &r.transposes),
        unmute_node: Some(target),
        ancestor_activated: true,
    };

    let mut visited = BTreeSet::new();
    let mut chain_nodes = Vec::new();
    let mut root_ids = Vec::new();
    collect_event_provenance_chain(
        &project.graph,
        target,
        0,
        &mut visited,
        &mut chain_nodes,
        &mut root_ids,
    );

    let mut inputs = Vec::with_capacity(root_ids.len());
    for root_id in root_ids {
        let root_evs = evaluate_events_window(&project.graph, root_id, &env, win_start, win_end)?;
        inputs.push((root_id, root_evs));
    }
    let outputs = evaluate_events_window(&project.graph, target, &env, win_start, win_end)?;

    Ok(ProvenanceEval {
        target,
        window_steps: (win_end - win_start).max(0.0),
        chain_nodes,
        inputs,
        outputs,
    })
}

/// Trace downstream from `events_node` (through `Transform`/`Variation` hops) to any `Split`
/// drum/kit router and return a MIDI-note-to-pad-label map (e.g. `36 -> "BD"`, `38 -> "SD"`,
/// `42 -> "CH"`, `46 -> "OH"`).
pub fn resolve_kit_pad_labels(graph: &ProjectGraph, events_node: NodeId) -> BTreeMap<u8, String> {
    let mut labels = BTreeMap::new();
    let mut visited = BTreeSet::from([events_node]);
    let mut queue = std::collections::VecDeque::from([(events_node, 0usize)]);
    let mut split_ids = Vec::new();

    while let Some((cur, depth)) = queue.pop_front() {
        if depth > MAX_EVENT_DAG_DEPTH {
            continue;
        }
        if graph
            .node(cur)
            .is_some_and(|n| matches!(n.body, NodeBody::Split(_)))
        {
            split_ids.push(cur);
            continue;
        }
        for w in graph.wires().values() {
            if w.muted || w.from.0 != cur {
                continue;
            }
            if matches!(w.to.1, InPort::MainIn | InPort::SideIn | InPort::Events)
                && graph.node(w.to.0).is_some_and(|n| {
                    matches!(
                        n.body,
                        NodeBody::Transform(_) | NodeBody::Variation(_) | NodeBody::Split(_)
                    )
                })
                && visited.insert(w.to.0)
            {
                queue.push_back((w.to.0, depth + 1));
            }
        }
    }

    for split_id in split_ids {
        for w in graph.wires().values() {
            if w.muted || w.from != (split_id, OutPort::Out) {
                continue;
            }
            let WirePayload::Events(route) = w.payload else {
                continue;
            };
            if route.low_midi != route.high_midi {
                continue;
            }
            if let Some(dst) = graph.node(w.to.0) {
                let short = concise_kit_pad_label(&dst.name);
                labels.entry(route.low_midi).or_insert(short);
            }
        }
    }
    labels
}

fn concise_kit_pad_label(name: &str) -> String {
    let trimmed = name.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("kick") || lower == "bd" {
        "BD".into()
    } else if lower.contains("snare") || lower == "sd" {
        "SD".into()
    } else if lower.contains("closed") || lower.contains("ch ") || lower == "ch" {
        "CH".into()
    } else if lower.contains("open") || lower.contains("oh ") || lower == "oh" {
        "OH".into()
    } else if lower.contains("clap") || lower == "cp" {
        "CP".into()
    } else if lower.contains("rim") || lower == "rs" {
        "RS".into()
    } else if lower.contains("hat") || lower == "hh" {
        "HH".into()
    } else {
        trimmed.chars().take(6).collect()
    }
}
