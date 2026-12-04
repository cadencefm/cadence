//! Dynamic step-sampled continuous modulation compiler (`ModLane`s for voice/rig modules
//! and internal `PatchCable` `WireParam`s; `MixerAutomation`s for studio `EffectDevice`s,
//! console `Bus` strips, and auxiliary `Send` `WireParam`s).

use super::compile_mixer::{node_param_to_effect_param, LoweredAudioGraph};
use super::compile_rigs::{scale_wire_to_cable_amount, CompiledVoiceGroup};
use super::control::{
    evaluate_control_node, resolve_signal_wire_payload, resolve_target_norm, sample_curve,
    sample_harmony_degrees, ControlEvalCtx,
};
use super::walk::{ScoreTimeline, SectionSpan};
use crate::graph::{
    out_port_signal, CurveDomain, InPort, NodeBody, NodeId, ParamId, ParamTarget, Project,
    ProjectGraph, SignalKind, WireCurve, WIRE_PARAM_AMOUNT,
};
use crate::mixer::{
    ChannelParam, MixerAutomation, MixerBreakpoint, MixerParamTarget, MAX_MIXER_AUTOMATIONS,
};
use crate::rack::{normalize_cable_amount, InstrumentParam, ModuleKindTag, ModuleParam};
use crate::score::{ModLane, ParamLock, ValueMode};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn resolve_voice_param_lock(
    graph: &ProjectGraph,
    vg: &CompiledVoiceGroup,
    target: ParamTarget,
    norm: f32,
) -> Option<ParamLock> {
    match target {
        ParamTarget::Node { node, param } => {
            let &(zone, module) = vg.node_to_module.get(&node)?;
            let n = graph.node(node)?;
            let spec = n.body.param_spec(param)?;
            let mp = node_param_to_module_param(&n.body, param)?;
            if !mp.is_automatable() {
                return None;
            }
            let denorm = spec.denormalize(norm);
            let value = mp.normalize(denorm);
            Some(ParamLock {
                target: InstrumentParam::Module {
                    zone,
                    module,
                    param: mp,
                },
                value,
            })
        }
        ParamTarget::Wire {
            wire,
            param: WIRE_PARAM_AMOUNT,
        } => {
            let &(zone, cable, tag, port) = vg.wire_to_cable.get(&wire)?;
            let w = graph.wire(wire)?;
            let spec = w.param_spec(WIRE_PARAM_AMOUNT)?;
            let wire_amt = spec.denormalize(norm);
            let cable_amt = scale_wire_to_cable_amount(tag, port, wire_amt);
            Some(ParamLock {
                target: InstrumentParam::Cable { zone, cable },
                value: normalize_cable_amount(tag, port, cable_amt),
            })
        }
        _ => None,
    }
}

pub(crate) fn build_dynamic_mod_lanes(
    project: &Project,
    timeline: &ScoreTimeline,
    lowered: &LoweredAudioGraph,
    bound_nodes: &BTreeSet<NodeId>,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    total_steps: usize,
) -> Vec<ModLane> {
    let graph = &project.graph;
    let mut lanes = Vec::new();
    let pinned_targets = collect_all_pinned_targets(timeline);

    for vg in &lowered.voice_groups {
        let Some(inst) = lowered.instruments.get(usize::from(vg.inst_idx)) else {
            continue;
        };

        for (&nid, &(zone_id, mod_id)) in &vg.node_to_module {
            let Some(node) = graph.node(nid) else {
                continue;
            };
            let zone_root = inst.rack.zone(zone_id).map_or(60, |z| z.root_midi);

            let ext_cv_wires: Vec<_> = graph
                .wires()
                .values()
                .filter(|w| {
                    !w.muted
                        && w.to.0 == nid
                        && matches!(w.to.1, InPort::PitchCv | InPort::Cv | InPort::PwCv)
                        && !vg
                            .zone_members
                            .iter()
                            .any(|(z, m)| *z == zone_id && m.contains(&w.from.0))
                        && graph
                            .node(w.from.0)
                            .and_then(|sn| out_port_signal(&sn.body, w.from.1))
                            == Some(SignalKind::Control)
                })
                .collect();

            for spec in node.body.param_specs() {
                let Some(mp) = node_param_to_module_param(&node.body, spec.id) else {
                    continue;
                };
                if !mp.is_automatable() {
                    continue;
                }
                let target = ParamTarget::node(nid, spec.id);
                let has_param_mod = pinned_targets.contains(&target)
                    || has_incoming_control_wire(graph, nid, InPort::Param(spec.id));
                let matching_cv: Vec<_> = ext_cv_wires
                    .iter()
                    .copied()
                    .filter(|w| cv_port_targets_module_param(&node.body, w.to.1) == Some(mp))
                    .collect();

                if !has_param_mod && matching_cv.is_empty() {
                    continue;
                }

                let mut values = Vec::with_capacity(total_steps);
                for step in 0..total_steps {
                    let (ctx, span_opt) =
                        step_control_ctx(project, timeline, bound_nodes, live_values, step);
                    let base_norm =
                        resolve_target_norm(graph, target, &ctx).unwrap_or(spec.default_norm);
                    let mut denorm = spec.denormalize(base_norm);

                    for w in &matching_cv {
                        let Some((_, amt, _, curve)) = resolve_signal_wire_payload(graph, w, &ctx)
                        else {
                            continue;
                        };
                        denorm = apply_external_cv_offset(
                            graph, w.from.0, w.to.1, mp, denorm, amt, curve, zone_root, span_opt,
                            &ctx,
                        );
                    }

                    let v_norm = mp.normalize(denorm);
                    values.push(v_norm);
                }

                if is_varying(&values) || !matching_cv.is_empty() {
                    lanes.push(ModLane {
                        inst_idx: vg.inst_idx,
                        target: InstrumentParam::Module {
                            zone: zone_id,
                            module: mod_id,
                            param: mp,
                        },
                        mode: ValueMode::Ramp,
                        values,
                    });
                }
            }
        }

        for (&wid, &(zone_id, cable_id, tag, port)) in &vg.wire_to_cable {
            let Some(wire) = graph.wire(wid) else {
                continue;
            };
            let target = ParamTarget::wire(wid, WIRE_PARAM_AMOUNT);
            let has_mod = pinned_targets.contains(&target)
                || has_incoming_control_wire(
                    graph,
                    wire.to.0,
                    InPort::WireParam {
                        wire: wid,
                        param: WIRE_PARAM_AMOUNT,
                    },
                );
            if !has_mod {
                continue;
            }
            let mut values = Vec::with_capacity(total_steps);
            for step in 0..total_steps {
                let (ctx, _) = step_control_ctx(project, timeline, bound_nodes, live_values, step);
                let wire_amt =
                    resolve_signal_wire_payload(graph, wire, &ctx).map_or(1.0, |(_, a, _, _)| a);
                let cable_amt = scale_wire_to_cable_amount(tag, port, wire_amt);
                values.push(normalize_cable_amount(tag, port, cable_amt));
            }
            if is_varying(&values) {
                lanes.push(ModLane {
                    inst_idx: vg.inst_idx,
                    target: InstrumentParam::Cable {
                        zone: zone_id,
                        cable: cable_id,
                    },
                    mode: ValueMode::Ramp,
                    values,
                });
            }
        }
    }

    lanes
}

pub(crate) fn build_dynamic_mixer_automations(
    project: &Project,
    timeline: &ScoreTimeline,
    lowered: &LoweredAudioGraph,
    bound_nodes: &BTreeSet<NodeId>,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    total_steps: usize,
) -> Vec<MixerAutomation> {
    let graph = &project.graph;
    let pinned_targets = collect_all_pinned_targets(timeline);
    let mut automations = Vec::new();

    for (&nid, &(_ch, dev_id, tag)) in &lowered.effect_devices {
        let Some(node) = graph.node(nid) else {
            continue;
        };
        let cv_wires: Vec<_> = graph
            .wires()
            .values()
            .filter(|w| {
                !w.muted
                    && w.to == (nid, InPort::Cv)
                    && graph
                        .node(w.from.0)
                        .and_then(|sn| out_port_signal(&sn.body, w.from.1))
                        == Some(SignalKind::Control)
            })
            .collect();

        for spec in node.body.param_specs() {
            let Some(ep) = node_param_to_effect_param(tag, spec.id) else {
                continue;
            };
            let target = ParamTarget::node(nid, spec.id);
            let cv_mp = cv_port_targets_module_param(&node.body, InPort::Cv)
                .filter(|mp| node_param_to_module_param(&node.body, spec.id) == Some(*mp));
            let has_cv = cv_mp.is_some() && !cv_wires.is_empty();
            if !pinned_targets.contains(&target)
                && !has_incoming_control_wire(graph, nid, InPort::Param(spec.id))
                && !has_cv
            {
                continue;
            }
            let (ep_lo, ep_hi) = ep.range();
            let mut vals = Vec::with_capacity(total_steps);
            for step in 0..total_steps {
                let (ctx, span_opt) =
                    step_control_ctx(project, timeline, bound_nodes, live_values, step);
                let norm = resolve_target_norm(graph, target, &ctx).unwrap_or(spec.default_norm);
                let mut denorm = spec.denormalize(norm);
                if let Some(mp) = cv_mp {
                    for w in &cv_wires {
                        if let Some((_, amt, _, curve)) =
                            resolve_signal_wire_payload(graph, w, &ctx)
                        {
                            denorm = apply_external_cv_offset(
                                graph,
                                w.from.0,
                                InPort::Cv,
                                mp,
                                denorm,
                                amt,
                                curve,
                                60,
                                span_opt,
                                &ctx,
                            );
                        }
                    }
                }
                vals.push(ep.normalize(denorm.clamp(ep_lo, ep_hi)));
            }
            if (is_varying(&vals) || has_cv) && automations.len() < MAX_MIXER_AUTOMATIONS {
                automations.push(values_to_mixer_automation(
                    MixerParamTarget::Device {
                        device_id: dev_id,
                        param: ep,
                    },
                    &vals,
                ));
            }
        }
    }

    for (&nid, &ch_ref) in lowered
        .bus_channels
        .iter()
        .chain(lowered.audio_in_channels.iter())
    {
        let Some(node) = graph.node(nid) else {
            continue;
        };
        let mapping: &[(ParamId, ChannelParam)] = match &node.body {
            NodeBody::Bus(_) => &[
                (crate::graph::BusSpec::PARAM_GAIN, ChannelParam::Gain),
                (crate::graph::BusSpec::PARAM_PAN, ChannelParam::Pan),
            ],
            NodeBody::AudioIn(_) => &[
                (crate::graph::AudioInSpec::PARAM_GAIN, ChannelParam::Gain),
                (crate::graph::AudioInSpec::PARAM_PAN, ChannelParam::Pan),
            ],
            _ => &[],
        };
        for &(pid, ch_param) in mapping {
            let Some(spec) = node.body.param_spec(pid) else {
                continue;
            };
            let target = ParamTarget::node(nid, pid);
            let has_mute_delta = ch_param == ChannelParam::Gain
                && timeline
                    .spans
                    .iter()
                    .any(|sp| sp.mute_overrides.contains_key(&nid));
            if !has_mute_delta
                && !pinned_targets.contains(&target)
                && !has_incoming_control_wire(graph, nid, InPort::Param(pid))
            {
                continue;
            }
            let mut vals = Vec::with_capacity(total_steps);
            for step in 0..total_steps {
                let (ctx, span) =
                    step_control_ctx(project, timeline, bound_nodes, live_values, step);
                let muted = span
                    .and_then(|sp| sp.mute_overrides.get(&nid).copied())
                    .unwrap_or(node.muted);
                if ch_param == ChannelParam::Gain && muted {
                    vals.push(0.0);
                    continue;
                }
                let norm = resolve_target_norm(graph, target, &ctx).unwrap_or(spec.default_norm);
                vals.push(ch_param.normalize(spec.denormalize(norm)));
            }
            if is_varying(&vals) && automations.len() < MAX_MIXER_AUTOMATIONS {
                automations.push(values_to_mixer_automation(
                    MixerParamTarget::Channel {
                        channel: ch_ref,
                        param: ch_param,
                    },
                    &vals,
                ));
            }
        }
    }

    for (&wid, &(src_ch, ret_cid)) in &lowered.send_wires {
        let Some(wire) = graph.wire(wid) else {
            continue;
        };
        let target = ParamTarget::wire(wid, WIRE_PARAM_AMOUNT);
        if !pinned_targets.contains(&target)
            && !has_incoming_control_wire(
                graph,
                wire.to.0,
                InPort::WireParam {
                    wire: wid,
                    param: WIRE_PARAM_AMOUNT,
                },
            )
        {
            continue;
        }
        let mut vals = Vec::with_capacity(total_steps);
        for step in 0..total_steps {
            let (ctx, _) = step_control_ctx(project, timeline, bound_nodes, live_values, step);
            let amt = resolve_signal_wire_payload(graph, wire, &ctx).map_or(0.0, |(_, a, _, _)| a);
            vals.push(amt.clamp(0.0, 1.0));
        }
        if is_varying(&vals) && automations.len() < MAX_MIXER_AUTOMATIONS {
            automations.push(values_to_mixer_automation(
                MixerParamTarget::Send {
                    channel: src_ch,
                    target: ret_cid,
                },
                &vals,
            ));
        }
    }

    automations
}

fn values_to_mixer_automation(target: MixerParamTarget, values: &[f32]) -> MixerAutomation {
    let points = values
        .iter()
        .enumerate()
        .map(|(step, &v)| MixerBreakpoint {
            step: step as u32,
            value: v.clamp(0.0, 1.0),
        })
        .collect();
    MixerAutomation {
        target,
        mode: ValueMode::Ramp,
        points,
    }
}

fn is_varying(values: &[f32]) -> bool {
    let Some(&first) = values.first() else {
        return false;
    };
    values.iter().any(|&v| (v - first).abs() > 1e-5)
}

fn step_control_ctx<'a>(
    project: &'a Project,
    timeline: &'a ScoreTimeline,
    bound_nodes: &'a BTreeSet<NodeId>,
    live_values: Option<&'a BTreeMap<ParamTarget, f32>>,
    step: usize,
) -> (ControlEvalCtx<'a>, Option<&'a SectionSpan>) {
    let s_u64 = step as u64;
    let span = timeline.span_at_step(s_u64);
    let sec_step = span.map_or(step as f64, |sp| (s_u64 - sp.start_step) as f64);
    let ctx = ControlEvalCtx {
        song_step: step as f64,
        section_step: sec_step,
        trigger_step: sec_step.max(0.0),
        bpm: span.map_or(project.meta.bpm, |sp| sp.bpm),
        pins: span.map(|sp| &sp.pins),
        live: live_values,
        active_nodes: span.map(|sp| &sp.active_nodes),
        active_windows: span.map(|sp| &sp.active_windows),
        section_bound_nodes: Some(bound_nodes),
    };
    (ctx, span)
}

fn cv_port_targets_module_param(body: &NodeBody, port: InPort) -> Option<ModuleParam> {
    match (body, port) {
        (NodeBody::Vco(_) | NodeBody::Resonator(_), InPort::PitchCv) => Some(ModuleParam::Tune),
        (NodeBody::Sampler(_), InPort::PitchCv) => Some(ModuleParam::CoarseTune),
        (NodeBody::Vco(_), InPort::PwCv) => Some(ModuleParam::PulseWidth),
        (NodeBody::Filter(_), InPort::Cv) => Some(ModuleParam::Cutoff),
        (NodeBody::Vca(_), InPort::Cv) => Some(ModuleParam::VcaGain),
        (NodeBody::Drive(_), InPort::Cv) => Some(ModuleParam::Drive),
        (NodeBody::Resonator(_), InPort::Cv) => Some(ModuleParam::Brightness),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_external_cv_offset(
    graph: &ProjectGraph,
    src_nid: NodeId,
    port: InPort,
    mp: ModuleParam,
    base_denorm: f32,
    wire_amount: f32,
    curve: WireCurve,
    zone_root_midi: u8,
    span_opt: Option<&SectionSpan>,
    ctx: &ControlEvalCtx<'_>,
) -> f32 {
    if port == InPort::PitchCv {
        if let Some(NodeBody::Curve(cs)) = graph.node(src_nid).map(|n| &n.body) {
            if cs.domain == CurveDomain::Degrees {
                let deg = sample_curve(cs, ctx).round() as i16;
                let h = span_opt
                    .and_then(|s| s.harmony_source)
                    .map_or(0, |hs| sample_harmony_degrees(graph, hs, ctx));
                let midi = span_opt.map_or(
                    (i32::from(zone_root_midi) + i32::from(deg)).clamp(0, 127) as u8,
                    |s| {
                        s.scale
                            .degree_to_midi(1_i16.saturating_add(deg).saturating_add(h), 0, 0)
                    },
                );
                let semi_delta = (f32::from(midi) - f32::from(zone_root_midi)) * wire_amount;
                let (lo, hi) = mp.range();
                return (base_denorm + semi_delta).clamp(lo, hi);
            }
        }
    }

    let sig = curve.eval(evaluate_control_node(graph, src_nid, ctx));
    let (lo, hi) = mp.range();
    match (port, mp) {
        (InPort::PitchCv, _) => (base_denorm + sig * 12.0 * wire_amount).clamp(lo, hi),
        (InPort::PwCv, _) => (base_denorm + sig * 0.20 * wire_amount).clamp(lo, hi),
        (InPort::Cv, ModuleParam::Cutoff) => {
            (base_denorm * (sig * 2.0 * wire_amount).exp2()).clamp(lo, hi)
        }
        (InPort::Cv, ModuleParam::VcaGain) => (base_denorm + sig * wire_amount).clamp(lo, hi),
        (InPort::Cv, ModuleParam::Drive) => (base_denorm + sig * 0.5 * wire_amount).clamp(lo, hi),
        (InPort::Cv, ModuleParam::Brightness) => {
            (base_denorm + sig * 0.35 * wire_amount).clamp(lo, hi)
        }
        _ => base_denorm,
    }
}

pub(crate) fn node_param_to_module_param(body: &NodeBody, pid: ParamId) -> Option<ModuleParam> {
    let idx = usize::from(pid.0);
    let tag = match body {
        NodeBody::Vco(_) => ModuleKindTag::Vco,
        NodeBody::Sampler(_) => ModuleKindTag::Sampler,
        NodeBody::Noise(_) => ModuleKindTag::Noise,
        NodeBody::Env(_) => ModuleKindTag::Env,
        NodeBody::Lfo(_) => ModuleKindTag::Lfo,
        NodeBody::Filter(_) => ModuleKindTag::Filter,
        NodeBody::Drive(_) => ModuleKindTag::Drive,
        NodeBody::LoFi(_) => ModuleKindTag::LoFi,
        NodeBody::Resonator(_) => ModuleKindTag::Resonator,
        NodeBody::Vca(_) => ModuleKindTag::Vca,
        _ => return None,
    };
    tag.params().get(idx).copied()
}

fn has_incoming_control_wire(graph: &ProjectGraph, dst: NodeId, port: InPort) -> bool {
    graph
        .wires()
        .values()
        .any(|w| !w.muted && w.to == (dst, port))
}

fn collect_all_pinned_targets(timeline: &ScoreTimeline) -> BTreeSet<ParamTarget> {
    let mut set = BTreeSet::new();
    for sp in &timeline.spans {
        for &target in sp.pins.keys() {
            set.insert(target);
        }
    }
    set
}
