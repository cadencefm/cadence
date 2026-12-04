//! Analytical `Control` signal evaluation (`Curve`, `Macro`, `Lfo`, `Env`), `WireParam`
//! depth resolution, harmonic degree sampling, and the Single Parameter Evaluation Law.

use super::bar_map::step_seconds_at_bpm;
use super::det_hash;
use crate::dsp::{eval_lfo_shape_f64, ModularEnv};
use crate::graph::{
    resolve_effective_param, CombineMode, CurveClock, CurveSpec, InPort, IncomingControlWire,
    MacroSpec, NodeBody, NodeId, ParamId, ParamTarget, ProjectGraph, SmartWire, WireCurve,
    WirePayload, WIRE_PARAM_AMOUNT, WIRE_PARAM_CURVE, WIRE_PARAM_MODE, WIRE_PARAM_RANGE_MAX,
    WIRE_PARAM_RANGE_MIN,
};
use crate::music::{MAX_DEGREE, MIN_DEGREE};
use crate::rack::{LfoModule, LfoShape, LFO_DIVISIONS};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CONTROL_DEPTH: usize = 10;

/// Temporal and performance context for evaluating `Control` streams and effective parameters.
#[derive(Clone, Copy, Debug)]
pub struct ControlEvalCtx<'a> {
    /// Global 16th-note song step (`>= 0.0`).
    pub song_step: f64,
    /// Section-local 16th-note step (`song_step - span.start_step`; negative on anacrusis pickup).
    pub section_step: f64,
    /// Trigger-local 16th-note step (`>= 0.0`, elapsed since generator/note trigger).
    pub trigger_step: f64,
    /// Active tempo in BPM.
    pub bpm: f64,
    /// Active section parameter `Pin`s (`SectionDelta::Pin`).
    pub pins: Option<&'a BTreeMap<ParamTarget, f32>>,
    /// Active live performance parameter overrides (`LiveValue`).
    pub live: Option<&'a BTreeMap<ParamTarget, f32>>,
    /// Active nodes in the enclosing section (`None` when evaluating outside section gating).
    pub active_nodes: Option<&'a BTreeSet<NodeId>>,
    /// Optional section-local `[start_step, end_step)` sub-windows restricting activated nodes.
    pub active_windows: Option<&'a BTreeMap<NodeId, (u16, u16)>>,
    /// Nodes explicitly bound to section activation/deltas across the project.
    pub section_bound_nodes: Option<&'a BTreeSet<NodeId>>,
}

impl<'a> ControlEvalCtx<'a> {
    #[inline]
    pub const fn at_song_step(song_step: f64, bpm: f64) -> Self {
        Self {
            song_step,
            section_step: song_step,
            trigger_step: song_step,
            bpm,
            pins: None,
            live: None,
            active_nodes: None,
            active_windows: None,
            section_bound_nodes: None,
        }
    }

    #[inline]
    pub fn with_section(
        mut self,
        section_step: f64,
        pins: Option<&'a BTreeMap<ParamTarget, f32>>,
    ) -> Self {
        self.section_step = section_step;
        self.trigger_step = section_step.max(0.0);
        self.pins = pins;
        self
    }

    #[inline]
    pub const fn with_live(mut self, live: Option<&'a BTreeMap<ParamTarget, f32>>) -> Self {
        self.live = live;
        self
    }

    #[inline]
    pub const fn with_activation(
        mut self,
        active_nodes: Option<&'a BTreeSet<NodeId>>,
        section_bound_nodes: Option<&'a BTreeSet<NodeId>>,
    ) -> Self {
        self.active_nodes = active_nodes;
        self.section_bound_nodes = section_bound_nodes;
        self
    }

    #[inline]
    pub const fn with_active_windows(
        mut self,
        active_windows: Option<&'a BTreeMap<NodeId, (u16, u16)>>,
    ) -> Self {
        self.active_windows = active_windows;
        self
    }
}

/// Sample a [`CurveSpec`] under `ctx` honoring its [`CurveClock`] (`Section` | `Song` | `Trigger`).
#[inline]
pub fn sample_curve(curve: &CurveSpec, ctx: &ControlEvalCtx<'_>) -> f32 {
    let phase = match curve.clock {
        CurveClock::Section => ctx.section_step as f32,
        CurveClock::Song => ctx.song_step as f32,
        CurveClock::Trigger => ctx.trigger_step as f32,
    };
    curve.sample(phase)
}

/// Analytically evaluate an [`LfoModule`] at `ctx` (supporting both free-running `Hz` and
/// tempo-synced `division_steps`, `retrigger`, and unipolar `[0, 1]` vs bipolar `[-1, 1]`).
pub fn sample_lfo(
    graph: &ProjectGraph,
    node_id: NodeId,
    base: &LfoModule,
    ctx: &ControlEvalCtx<'_>,
) -> f32 {
    let rate_hz = resolve_node_param_denorm(graph, node_id, LfoModule::PARAM_RATE, ctx)
        .unwrap_or(base.rate_hz)
        .clamp(0.01, 40.0);
    let step_coord = if base.retrigger {
        ctx.section_step
    } else {
        ctx.song_step
    };
    let (cycle_idx, phase) = if base.sync {
        let div = resolve_node_param_denorm(graph, node_id, LfoModule::PARAM_DIVISION, ctx)
            .map_or(f64::from(base.division_steps), |idx| {
                let i = (idx.round().max(0.0) as usize).min(LFO_DIVISIONS.len() - 1);
                f64::from(LFO_DIVISIONS[i])
            })
            .max(0.0625);
        let cycles = step_coord / div;
        (cycles.floor() as i64, cycles.rem_euclid(1.0))
    } else {
        let sec = step_coord * step_seconds_at_bpm(ctx.bpm);
        let cycles = sec * f64::from(rate_hz);
        (cycles.floor() as i64, cycles.rem_euclid(1.0))
    };

    let bipolar = match base.shape {
        LfoShape::SampleHold => det_hash(0, node_id.get(), cycle_idx, 0x517C) * 2.0 - 1.0,
        shape => eval_lfo_shape_f64(shape, phase, 0.0) as f32,
    };

    if base.bipolar {
        bipolar.clamp(-1.0, 1.0)
    } else {
        ((bipolar + 1.0) * 0.5).clamp(0.0, 1.0)
    }
}

/// Evaluate the output signal of any `Control` source node (`Curve`, `Macro`, `Lfo`, `Env`) at `ctx`.
pub fn evaluate_control_node(
    graph: &ProjectGraph,
    node_id: NodeId,
    ctx: &ControlEvalCtx<'_>,
) -> f32 {
    evaluate_control_node_depth(graph, node_id, ctx, None, 0)
}

fn evaluate_control_node_depth(
    graph: &ProjectGraph,
    node_id: NodeId,
    ctx: &ControlEvalCtx<'_>,
    external_signals: Option<&BTreeMap<NodeId, f32>>,
    depth: usize,
) -> f32 {
    if depth > MAX_CONTROL_DEPTH {
        return 0.0;
    }
    if let Some(&ext) = external_signals.and_then(|s| s.get(&node_id)) {
        return ext;
    }
    let Some(node) = graph.node(node_id) else {
        return 0.0;
    };
    if node.muted {
        return 0.0;
    }
    if let (Some(active), Some(bound)) = (ctx.active_nodes, ctx.section_bound_nodes) {
        if bound.contains(&node_id) && !active.contains(&node_id) {
            return 0.0;
        }
    }
    if let Some(&(w_start, w_end)) = ctx.active_windows.and_then(|m| m.get(&node_id)) {
        if ctx.section_step < f64::from(w_start) || ctx.section_step >= f64::from(w_end) {
            return 0.0;
        }
    }
    match &node.body {
        NodeBody::Curve(curve) => sample_curve(curve, ctx),
        NodeBody::Macro(mac) => {
            let eff_norm = resolve_target_norm_depth(
                graph,
                ParamTarget::node(node_id, MacroSpec::PARAM_VALUE),
                ctx,
                external_signals,
                depth + 1,
            )
            .unwrap_or(mac.value);
            MacroSpec::signal_output(eff_norm, mac.bipolar)
        }
        NodeBody::Lfo(lfo) => sample_lfo(graph, node_id, lfo, ctx),
        NodeBody::Env(env) => {
            let step_sec = step_seconds_at_bpm(ctx.bpm);
            let elapsed_ms = (ctx.trigger_step.max(0.0) * step_sec * 1_000.0)
                .round()
                .clamp(0.0, 10_000.0) as usize;
            let gate_ms = (4.0 * step_sec * 1_000.0).round().max(1.0) as usize;
            let params = env.to_dsp_params();
            let mut me = ModularEnv::new(1_000.0, params);
            let mut out = 0.0_f64;
            for i in 0..=elapsed_ms {
                if i == gate_ms {
                    me.release();
                }
                out = me.next(params.sustain);
                if me.is_done() {
                    break;
                }
            }
            (out as f32).clamp(0.0, 1.0)
        }
        _ => 0.0,
    }
}

/// Sample a harmonic degree shift (`MIN_DEGREE..=MAX_DEGREE`) from a `HarmonyIn` or `Follow.SideIn` node.
pub fn sample_harmony_degrees(
    graph: &ProjectGraph,
    source_id: NodeId,
    ctx: &ControlEvalCtx<'_>,
) -> i16 {
    let Some(node) = graph.node(source_id) else {
        return 0;
    };
    if node.muted {
        return 0;
    }
    let raw = match &node.body {
        NodeBody::Curve(curve) => sample_curve(curve, ctx),
        NodeBody::Macro(_) | NodeBody::Lfo(_) | NodeBody::Env(_) => {
            evaluate_control_node(graph, source_id, ctx) * 7.0
        }
        _ => 0.0,
    };
    if !raw.is_finite() {
        return 0;
    }
    (raw.round() as i32).clamp(i32::from(MIN_DEGREE), i32::from(MAX_DEGREE)) as i16
}

/// Evaluate the effective normalized `[0.0, 1.0]` value of `target` (`Node` or `Wire` parameter)
/// at `ctx`, honoring `Base -> Section Pin -> LiveValue -> ordered SmartWires` and dynamic `WireParam`s.
pub fn resolve_target_norm(
    graph: &ProjectGraph,
    target: ParamTarget,
    ctx: &ControlEvalCtx<'_>,
) -> Option<f32> {
    resolve_target_norm_depth(graph, target, ctx, None, 0)
}

pub(crate) fn resolve_target_norm_with_signals(
    graph: &ProjectGraph,
    target: ParamTarget,
    ctx: &ControlEvalCtx<'_>,
    external_signals: Option<&BTreeMap<NodeId, f32>>,
) -> Option<f32> {
    resolve_target_norm_depth(graph, target, ctx, external_signals, 0)
}

/// Evaluate and denormalize `ParamTarget::Node { node, param }` into its native physical domain at `ctx`.
pub fn resolve_node_param_denorm(
    graph: &ProjectGraph,
    node_id: NodeId,
    param_id: ParamId,
    ctx: &ControlEvalCtx<'_>,
) -> Option<f32> {
    let spec = graph.node(node_id)?.body.param_spec(param_id)?;
    let norm = resolve_target_norm(graph, ParamTarget::node(node_id, param_id), ctx)?;
    Some(spec.denormalize(norm))
}

/// Resolved `WirePayload::Signal` parameters (`(mode, amount, range, curve)`).
pub type ResolvedSignalWire = (CombineMode, f32, Option<(f32, f32)>, WireCurve);

/// Resolve the effective `WirePayload::Signal` parameters (`mode`, `amount`, `range`, `curve`)
/// of `wire` at `ctx`, applying any `Section` pins, `LiveValue`s, or `InPort::WireParam` modulators.
pub fn resolve_signal_wire_payload(
    graph: &ProjectGraph,
    wire: &SmartWire,
    ctx: &ControlEvalCtx<'_>,
) -> Option<ResolvedSignalWire> {
    resolve_signal_wire_payload_depth(graph, wire, ctx, None, 0)
}

fn resolve_signal_wire_payload_depth(
    graph: &ProjectGraph,
    wire: &SmartWire,
    ctx: &ControlEvalCtx<'_>,
    external_signals: Option<&BTreeMap<NodeId, f32>>,
    depth: usize,
) -> Option<ResolvedSignalWire> {
    let WirePayload::Signal {
        mode,
        amount,
        range,
        curve,
    } = wire.payload
    else {
        return None;
    };

    let eff_amount = resolve_wire_subparam(
        graph,
        wire,
        WIRE_PARAM_AMOUNT,
        amount,
        ctx,
        external_signals,
        depth,
    );
    let eff_mode =
        resolve_wire_subparam_opt(graph, wire, WIRE_PARAM_MODE, ctx, external_signals, depth)
            .map_or(mode, |v| {
                CombineMode::from_index(v.round().max(0.0) as usize)
            });
    let eff_curve =
        resolve_wire_subparam_opt(graph, wire, WIRE_PARAM_CURVE, ctx, external_signals, depth)
            .map_or(
                curve,
                |v| WireCurve::from_index(v.round().max(0.0) as usize),
            );

    let has_rmin = has_wire_subparam_mod(graph, wire, WIRE_PARAM_RANGE_MIN, ctx);
    let has_rmax = has_wire_subparam_mod(graph, wire, WIRE_PARAM_RANGE_MAX, ctx);
    let eff_range = if range.is_some() || has_rmin || has_rmax {
        let (base_lo, base_hi) = range.unwrap_or((0.0, 1.0));
        let lo = resolve_wire_subparam(
            graph,
            wire,
            WIRE_PARAM_RANGE_MIN,
            base_lo,
            ctx,
            external_signals,
            depth,
        )
        .clamp(0.0, 1.0);
        let hi = resolve_wire_subparam(
            graph,
            wire,
            WIRE_PARAM_RANGE_MAX,
            base_hi,
            ctx,
            external_signals,
            depth,
        )
        .clamp(0.0, 1.0);
        Some((lo.min(hi), lo.max(hi)))
    } else {
        None
    };

    Some((eff_mode, eff_amount, eff_range, eff_curve))
}

fn has_wire_subparam_mod(
    graph: &ProjectGraph,
    wire: &SmartWire,
    param: ParamId,
    ctx: &ControlEvalCtx<'_>,
) -> bool {
    let target = ParamTarget::wire(wire.id, param);
    if ctx.pins.is_some_and(|p| p.contains_key(&target))
        || ctx.live.is_some_and(|l| l.contains_key(&target))
    {
        return true;
    }
    let dest = (
        wire.to.0,
        InPort::WireParam {
            wire: wire.id,
            param,
        },
    );
    graph.wires().values().any(|w| !w.muted && w.to == dest)
}

fn resolve_wire_subparam_opt(
    graph: &ProjectGraph,
    wire: &SmartWire,
    param: ParamId,
    ctx: &ControlEvalCtx<'_>,
    external_signals: Option<&BTreeMap<NodeId, f32>>,
    depth: usize,
) -> Option<f32> {
    if !has_wire_subparam_mod(graph, wire, param, ctx) {
        return None;
    }
    let target = ParamTarget::wire(wire.id, param);
    let norm = resolve_target_norm_depth(graph, target, ctx, external_signals, depth + 1)?;
    wire.param_spec(param).map(|s| s.denormalize(norm))
}

fn resolve_wire_subparam(
    graph: &ProjectGraph,
    wire: &SmartWire,
    param: ParamId,
    fallback: f32,
    ctx: &ControlEvalCtx<'_>,
    external_signals: Option<&BTreeMap<NodeId, f32>>,
    depth: usize,
) -> f32 {
    resolve_wire_subparam_opt(graph, wire, param, ctx, external_signals, depth).unwrap_or(fallback)
}

fn resolve_target_norm_depth(
    graph: &ProjectGraph,
    target: ParamTarget,
    ctx: &ControlEvalCtx<'_>,
    external_signals: Option<&BTreeMap<NodeId, f32>>,
    depth: usize,
) -> Option<f32> {
    if depth > MAX_CONTROL_DEPTH {
        return None;
    }
    let pin = ctx.pins.and_then(|m| m.get(&target).copied());
    let lv = ctx.live.and_then(|m| m.get(&target).copied());
    let (base, dest) = match target {
        ParamTarget::Node { node, param } => {
            let n = graph.node(node)?;
            let dest = (node, InPort::Param(param));
            if let NodeBody::Section(sec) = &n.body {
                if (param.0 == 1 && sec.bpm.is_none()) || (param.0 == 2 && sec.swing.is_none()) {
                    let has_wire = graph.wires().values().any(|w| !w.muted && w.to == dest);
                    if pin.is_none() && lv.is_none() && !has_wire {
                        return None;
                    }
                    let spec = n.body.param_spec(param)?;
                    let inherited_base = if param.0 == 1 {
                        spec.normalize(ctx.bpm as f32)
                    } else {
                        spec.normalize(0.0)
                    };
                    (inherited_base, dest)
                } else {
                    (n.body.read_param_norm(param)?, dest)
                }
            } else {
                (n.body.read_param_norm(param)?, dest)
            }
        }
        ParamTarget::Wire { wire, param } => {
            let w = graph.wire(wire)?;
            (
                w.read_param_norm(param)?,
                (w.to.0, InPort::WireParam { wire, param }),
            )
        }
    };

    let mut incoming = Vec::new();
    for (&wid, wire) in graph.wires() {
        if wire.muted || wire.to != dest {
            continue;
        }
        let Some((mode, amount, range, curve)) =
            resolve_signal_wire_payload_depth(graph, wire, ctx, external_signals, depth)
        else {
            continue;
        };
        let signal =
            evaluate_control_node_depth(graph, wire.from.0, ctx, external_signals, depth + 1);
        incoming.push(IncomingControlWire {
            wire_id: wid,
            signal,
            mode,
            amount,
            range,
            curve,
        });
    }
    Some(resolve_effective_param(base, pin, lv, &incoming))
}
