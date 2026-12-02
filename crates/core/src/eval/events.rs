//! Polymorphic musical event stream evaluation (`Notes`, `Euclidean`, `PitchSpec::Degree`,
//! `ChordVoicing`, `micro` sub-step offsets, `ratchet` subdivisions, `slide` legato, per-hit
//! `locks`, and deterministic SplitMix64 seeding).

use super::control::{resolve_node_param_denorm, sample_harmony_degrees, ControlEvalCtx};
use super::det_hash;
use super::transforms::{apply_swing_window, apply_transform_op, lcm_period};
use crate::graph::{
    ChordVoicing, EuclidSpec, EventRoute, InPort, NodeBody, NodeId, NotesSpec, ParamId,
    ParamTarget, PitchSpec, ProjectGraph, ScaleSpec, SmartWire, TransformOp, WirePayload,
};
use crate::music::{euclidean_hit, MAX_GATE_STEPS, MIN_GATE_STEPS};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_EVENT_DAG_DEPTH: usize = 32;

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
}

impl EvalPitch {
    pub fn from_spec(spec: PitchSpec) -> Self {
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
                semitone_offset: 0,
            },
        }
    }

    /// Resolve pitched tones (`1..=8` MIDI notes) against `(scale, harmony_deg)`,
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
                    Some(tones.clone())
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
    /// Effective section scale.
    pub scale: &'a ScaleSpec,
    /// Effective section conductor swing (`0.0..=0.5`).
    pub section_swing: f32,
    /// Optional `Control` node wired to `Section.HarmonyIn`.
    pub harmony_source: Option<NodeId>,
    /// Active section parameter `Pin`s.
    pub pins: Option<&'a BTreeMap<ParamTarget, f32>>,
    /// Active live performance parameter overrides.
    pub live: Option<&'a BTreeMap<ParamTarget, f32>>,
    /// Active generator/transform nodes in this section (`None` during standalone/audition eval).
    pub active_nodes: Option<&'a BTreeSet<NodeId>>,
    /// All nodes referenced by any `Section` activation or delta across the project.
    pub section_bound_nodes: Option<&'a BTreeSet<NodeId>>,
    /// Soloed `Events` nodes (`None` when no `Events` node has `solo == true`).
    pub solo_nodes: Option<&'a BTreeSet<NodeId>>,
    /// Section-scoped per-node mute overrides (`SectionDelta::MuteOverride`).
    pub mute_overrides: Option<&'a BTreeMap<NodeId, bool>>,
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

/// Compute the deterministic loop period in 16th-note steps of any `Events` node.
pub fn event_node_period_steps(graph: &ProjectGraph, node_id: NodeId) -> Result<f64> {
    event_node_period_depth(graph, node_id, 0)
}

pub(crate) fn event_node_period_depth(
    graph: &ProjectGraph,
    node_id: NodeId,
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
            let step_scale = 4.0 / f64::from(spec.step_div.max(1));
            Ok((f64::from(spec.length_steps.max(1)) * step_scale).max(0.25))
        }
        NodeBody::Euclidean(spec) => Ok(f64::from(spec.steps.max(1))),
        NodeBody::Transform(op) => {
            let Some(main_id) = upstream_event_source(graph, node_id, InPort::MainIn) else {
                return Ok(16.0);
            };
            let main_p = event_node_period_depth(graph, main_id, depth + 1)?;
            if node.muted {
                return Ok(main_p);
            }
            match op {
                TransformOp::TimeScale { num, den } => {
                    let rate = f64::from((*num).max(1)) / f64::from((*den).max(1));
                    Ok((main_p / rate).clamp(0.25, 8_192.0))
                }
                TransformOp::Concat => {
                    if let Some(side_id) = upstream_event_source(graph, node_id, InPort::SideIn) {
                        let side_p = event_node_period_depth(graph, side_id, depth + 1)?;
                        Ok((main_p + side_p).min(8_192.0))
                    } else {
                        Ok(main_p)
                    }
                }
                TransformOp::Stack | TransformOp::Mask => {
                    if let Some(side_id) = upstream_event_source(graph, node_id, InPort::SideIn) {
                        let side_p = event_node_period_depth(graph, side_id, depth + 1)?;
                        Ok(lcm_period(main_p, side_p))
                    } else {
                        Ok(main_p)
                    }
                }
                TransformOp::Every { period, .. } => {
                    Ok((main_p * f64::from((*period).max(1))).min(8_192.0))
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
                | TransformOp::Shape => Ok(main_p),
            }
        }
        NodeBody::Split(_) => {
            let mut period: Option<f64> = None;
            for w in graph.wires().values() {
                if !w.muted && w.to == (node_id, InPort::Events) {
                    let p = event_node_period_depth(graph, w.from.0, depth + 1)?;
                    period = Some(match period {
                        Some(acc) => lcm_period(acc, p),
                        None => p,
                    });
                }
            }
            Ok(period.unwrap_or(16.0))
        }
        _ => Ok(16.0),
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

    let mut events = if !has_swing && env.section_swing > 1e-6 {
        let raw = evaluate_node_raw(graph, node_id, &sub_env, win_start - 1.0, win_end + 0.1, 0)?;
        apply_swing_window(raw, env.section_swing, win_start, win_end)
    } else {
        evaluate_node_raw(graph, node_id, &sub_env, win_start, win_end, 0)?
    };

    // Apply section `HarmonyIn` shift to remaining Degree pitches when no `Follow` overrode it.
    if !has_follow && sub_env.harmony_source.is_some() {
        for ev in &mut events {
            let h = sub_env.harmony_at(graph, ev.step_pos);
            if h != 0 {
                if let EvalPitch::Degree { degree, .. } = &mut ev.pitch {
                    *degree = degree.saturating_add(h);
                }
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

pub(crate) fn evaluate_port_input_raw(
    graph: &ProjectGraph,
    dst_node_id: NodeId,
    port: InPort,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
    depth: usize,
) -> Result<Vec<EvalEvent>> {
    let mut out = Vec::new();
    let mut count = 0usize;
    for w in graph.wires().values() {
        if w.muted || w.to != (dst_node_id, port) {
            continue;
        }
        let mut slice = evaluate_node_raw(graph, w.from.0, env, win_start, win_end, depth)?;
        if let WirePayload::Events(route) = w.payload {
            slice = filter_events_by_route(graph, slice, route, env);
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
        .find(|w| !w.muted && w.to == (node_id, port))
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
        .find(|w| !w.muted && w.to == (node_id, port))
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
            let side_has = matches!(op, TransformOp::Concat | TransformOp::Stack)
                && upstream_event_source(graph, node_id, InPort::SideIn)
                    .is_some_and(|s| chain_has_explicit_swing(graph, s, env, depth + 1));
            main_has || side_has
        }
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

    match &node.body {
        NodeBody::Notes(spec) => {
            if muted {
                return Ok(Vec::new());
            }
            if env.active_nodes.is_some()
                && !is_active_here
                && (is_bound || !env.ancestor_activated)
            {
                return Ok(Vec::new());
            }
            if env.solo_nodes.is_some_and(|s| !s.contains(&node_id)) {
                return Ok(Vec::new());
            }
            Ok(eval_notes_spec(node_id, spec, win_start, win_end))
        }
        NodeBody::Euclidean(spec) => {
            if muted {
                return Ok(Vec::new());
            }
            if env.active_nodes.is_some()
                && !is_active_here
                && (is_bound || !env.ancestor_activated)
            {
                return Ok(Vec::new());
            }
            if env.solo_nodes.is_some_and(|s| !s.contains(&node_id)) {
                return Ok(Vec::new());
            }
            Ok(eval_euclid_spec(
                graph, node_id, spec, env, win_start, win_end,
            ))
        }
        NodeBody::Transform(op) => {
            if is_bound && !is_active_here {
                return Ok(Vec::new());
            }
            let Some(main_id) = upstream_event_source(graph, node_id, InPort::MainIn) else {
                return Ok(Vec::new());
            };
            let mut sub_env = *env;
            if env.active_nodes.is_some() && is_active_here {
                sub_env.ancestor_activated = true;
            }
            if node.solo {
                sub_env.solo_nodes = None;
            }
            if muted {
                // Bypassed Transform passes `MainIn` straight through unchanged.
                return evaluate_port_input_raw(
                    graph,
                    node_id,
                    InPort::MainIn,
                    &sub_env,
                    win_start,
                    win_end,
                    depth + 1,
                );
            }
            apply_transform_op(
                graph,
                node_id,
                op,
                main_id,
                &sub_env,
                win_start,
                win_end,
                depth + 1,
            )
        }
        NodeBody::Split(_) => {
            if muted {
                return Ok(Vec::new());
            }
            if is_bound && !is_active_here {
                return Ok(Vec::new());
            }
            let mut sub_env = *env;
            if env.active_nodes.is_some() && is_active_here {
                sub_env.ancestor_activated = true;
            }
            if node.solo {
                sub_env.solo_nodes = None;
            }
            evaluate_port_input_raw(
                graph,
                node_id,
                InPort::Events,
                &sub_env,
                win_start,
                win_end,
                depth + 1,
            )
        }
        _ => Ok(Vec::new()),
    }
}

fn eval_notes_spec(
    node_id: NodeId,
    spec: &NotesSpec,
    win_start: f64,
    win_end: f64,
) -> Vec<EvalEvent> {
    if spec.events.is_empty() {
        return Vec::new();
    }
    let step_scale = 4.0 / f64::from(spec.step_div.max(1));
    let len_steps = spec.length_steps.max(1);
    let period = f64::from(len_steps) * step_scale;

    let mut ordered: Vec<&crate::graph::NoteSpan> = spec.events.iter().collect();
    ordered.sort_by_key(|ev| (ev.step, ev.micro));

    let first_cycle = ((win_start - step_scale) / period).floor() as i64;
    let last_cycle = ((win_end + step_scale) / period).floor() as i64;

    let mut out = Vec::new();
    for cycle in first_cycle..=last_cycle {
        let cycle_origin = (cycle as f64) * period;
        for (ord, span_ev) in ordered.iter().enumerate() {
            if span_ev.probability < 1.0 {
                let hash_step = cycle
                    .saturating_mul(i64::from(len_steps))
                    .saturating_add(i64::from(span_ev.step));
                if span_ev.probability <= 0.0
                    || det_hash(0, node_id.get(), hash_step, ord as u32) >= span_ev.probability
                {
                    continue;
                }
            }
            let pat_pos = f64::from(span_ev.step) + (f64::from(span_ev.micro) / 100.0);
            let base_pos = cycle_origin + pat_pos * step_scale;
            let base_gate =
                (span_ev.gate * (step_scale as f32)).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
            let base_vel = span_ev.velocity.clamp(0.0, 1.0);
            let pitch = EvalPitch::from_spec(span_ev.pitch);
            let r = span_ev.ratchet.clamp(1, 8);

            if r <= 1 {
                if base_pos >= win_start - 1e-9 && base_pos < win_end - 1e-9 {
                    out.push(EvalEvent {
                        step_pos: base_pos,
                        gate: base_gate,
                        pitch,
                        velocity: base_vel,
                        slide: span_ev.slide,
                        locks: span_ev.locks.clone(),
                        source_node: node_id,
                    });
                }
            } else {
                let sub_span = step_scale / f64::from(r);
                let sub_gate = (base_gate / f32::from(r)).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
                for k in 0..r {
                    let pos = base_pos + f64::from(k) * sub_span;
                    if pos >= win_start - 1e-9 && pos < win_end - 1e-9 {
                        out.push(EvalEvent {
                            step_pos: pos,
                            gate: sub_gate,
                            pitch: pitch.clone(),
                            velocity: base_vel,
                            slide: span_ev.slide && (k + 1 == r),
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
    let mut out = Vec::new();

    for s in first_step..=last_step {
        let pos = s as f64;
        if pos < win_start - 1e-9 || pos >= win_end - 1e-9 {
            continue;
        }
        let cctx = env.control_ctx(pos);
        let pulses = resolve_node_param_denorm(graph, node_id, ParamId(0), &cctx)
            .map_or(u16::from(spec.pulses), |v| v.round().max(0.0) as u16)
            .min(steps);
        let rotate = resolve_node_param_denorm(graph, node_id, ParamId(2), &cctx)
            .map_or(i16::from(spec.rotate), |v| {
                v.round().clamp(-64.0, 64.0) as i16
            });
        if !euclidean_hit(pulses, steps, rotate, s) {
            continue;
        }
        let base_vel = resolve_node_param_denorm(graph, node_id, ParamId(3), &cctx)
            .unwrap_or(spec.velocity)
            .clamp(0.0, 1.0);
        let accent = resolve_node_param_denorm(graph, node_id, ParamId(4), &cctx)
            .unwrap_or(spec.accent)
            .clamp(0.0, 1.0);
        let gate = resolve_node_param_denorm(graph, node_id, ParamId(5), &cctx)
            .unwrap_or(spec.gate)
            .clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
        let vel = if accent > 0.0 && s.rem_euclid(4) == 0 {
            (base_vel + accent * (1.0 - base_vel)).clamp(0.0, 1.0)
        } else {
            base_vel
        };
        let pitch_spec = resolve_euclid_pitch(graph, node_id, spec, &cctx);
        out.push(EvalEvent {
            step_pos: pos,
            gate,
            pitch: EvalPitch::from_spec(pitch_spec),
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
