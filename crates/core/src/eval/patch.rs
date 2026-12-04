//! Fast Tier-0 (`UpdatePolicy::Continuous`) and Tier-1 (`UpdatePolicy::OnTrigger`)
//! in-place [`ExecutionPlan`] patching (`patch_execution_plan_param`).
//!
//! Avoids whole-song graph DFS validation, score timeline walking, audio-graph
//! lowering, and `SampleBank` rebuilds when a single parameter is sculpted.

use super::compile::ExecutionPlan;
use super::compile_dag::{node_param_to_effect_param, StreamOp};
use super::compile_modulation::node_param_to_module_param;
use super::compile_zone::scale_wire_to_cable_amount;
use super::control::{resolve_signal_wire_payload, resolve_target_norm, ControlEvalCtx};
use crate::graph::{
    InPort, NodeBody, NodeId, ParamTarget, Project, UpdatePolicy, WIRE_PARAM_AMOUNT,
};
use crate::mixer::{ChannelParam, ChannelRef, MixerParamTarget};
use crate::rack::{normalize_cable_amount, InstrumentParam};
use crate::runtime::LiveParamPatch;
use std::collections::BTreeMap;

/// Result of attempting a fast in-place parameter patch on an existing [`ExecutionPlan`].
#[derive(Clone, Debug, PartialEq)]
pub enum PlanPatchOutcome {
    /// Tier 0 (`Continuous`): `plan.score` was patched in-place and these RT updates
    /// can be pushed lock-free via `AudioRuntime::set_live_param` with zero score recompile
    /// and zero heap publication.
    Tier0Live(Vec<LiveParamPatch>),
    /// Tier 1 (`OnTrigger`): `plan.score` was patched in-place reusing compiled timeline,
    /// events, mixer, and unmodified lanes (skipping full `Project::validate` DFS and
    /// `SampleBank` rebuild).
    Tier1ScorePatched,
    /// Tier 2 (`Structural`): topology, timeline, or modulation graph changed; caller must
    /// run a full `compile_execution_plan_with_context`.
    NeedsFullCompile,
}

fn build_init_ctx<'a>(
    plan: &'a ExecutionPlan,
    project: &'a Project,
    live_values: Option<&'a BTreeMap<ParamTarget, f32>>,
) -> ControlEvalCtx<'a> {
    let first_span = plan.timeline.spans.first();
    ControlEvalCtx {
        song_step: 0.0,
        section_step: 0.0,
        trigger_step: 0.0,
        bpm: first_span.map_or(project.meta.bpm, |s| s.bpm),
        pins: first_span.map(|s| &s.pins),
        live: live_values,
        active_nodes: first_span.map(|s| &s.active_nodes),
        active_windows: first_span.map(|s| &s.active_windows),
        section_bound_nodes: None,
    }
}

fn has_mixer_automation(plan: &ExecutionPlan, target: MixerParamTarget) -> bool {
    plan.score
        .mixer
        .automations
        .iter()
        .any(|a| a.target == target)
}

fn has_mod_lane(plan: &ExecutionPlan, inst_idx: u8, target: InstrumentParam) -> bool {
    plan.score
        .mod_lanes
        .iter()
        .any(|l| l.inst_idx == inst_idx && l.target == target)
}

/// Attempt to patch `target` directly inside `plan.score` without full recompilation.
///
/// - **Tier 0 (`Continuous`):** Patches `plan.score` in-place and returns `Tier0Live(patches)`
///   for lock-free `AudioRuntime::set_live_param` push (`< 0.1 ms`).
/// - **Tier 1 (`OnTrigger`):** Patches `plan.score` in-place reusing compiled timeline,
///   events, mixer, and unmodified lanes (`< 1 ms`).
/// - **Tier 2 (`Structural`):** Returns `NeedsFullCompile`.
pub fn patch_execution_plan_param(
    plan: &mut ExecutionPlan,
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    target: ParamTarget,
) -> PlanPatchOutcome {
    // Handle `Macro` fan-out cleanly when all downstream targets are Tier-0 continuous.
    if let ParamTarget::Node { node, .. } = target {
        if let Some(n) = project.graph.node(node) {
            if matches!(n.body, NodeBody::Macro(_)) {
                return patch_macro_fanout(plan, project, live_values, node);
            }
        }
    }

    patch_single_target(plan, project, live_values, target)
}

fn patch_macro_fanout(
    plan: &mut ExecutionPlan,
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    macro_id: NodeId,
) -> PlanPatchOutcome {
    let mut downstream = Vec::new();
    for wire in project.graph.wires().values() {
        if wire.muted || wire.from.0 != macro_id {
            continue;
        }
        match wire.to.1 {
            InPort::Param(param) => downstream.push(ParamTarget::node(wire.to.0, param)),
            InPort::WireParam {
                wire: target_wire,
                param,
            } => downstream.push(ParamTarget::wire(target_wire, param)),
            _ => return PlanPatchOutcome::NeedsFullCompile,
        }
    }
    if downstream.is_empty() {
        return PlanPatchOutcome::Tier0Live(Vec::new());
    }

    let mut combined = Vec::with_capacity(downstream.len());
    for sub_target in downstream {
        match patch_single_target(plan, project, live_values, sub_target) {
            PlanPatchOutcome::Tier0Live(patches) => combined.extend(patches),
            PlanPatchOutcome::Tier1ScorePatched | PlanPatchOutcome::NeedsFullCompile => {
                return PlanPatchOutcome::NeedsFullCompile;
            }
        }
    }
    PlanPatchOutcome::Tier0Live(combined)
}

fn patch_single_target(
    plan: &mut ExecutionPlan,
    project: &Project,
    live_values: Option<&BTreeMap<ParamTarget, f32>>,
    target: ParamTarget,
) -> PlanPatchOutcome {
    let graph = &project.graph;

    match target {
        ParamTarget::Node { node, param } => {
            let Some(n) = graph.node(node) else {
                return PlanPatchOutcome::NeedsFullCompile;
            };
            let Some(spec) = n.body.param_spec(param) else {
                return PlanPatchOutcome::NeedsFullCompile;
            };
            if spec.policy == UpdatePolicy::Structural {
                return PlanPatchOutcome::NeedsFullCompile;
            }

            let init_ctx = build_init_ctx(plan, project, live_values);
            let resolved_norm =
                resolve_target_norm(graph, target, &init_ctx).unwrap_or(spec.default_norm);
            let denorm = spec.denormalize(resolved_norm);

            // 1. Console `Bus` (`gain`, `pan`) or `AudioIn` (`gain`, `pan`).
            if let Some(ch_ref) = find_bus_or_audio_in_channel(plan, node) {
                let strip_field = match (&n.body, param) {
                    (NodeBody::Bus(_), crate::graph::BusSpec::PARAM_GAIN)
                    | (NodeBody::AudioIn(_), crate::graph::AudioInSpec::PARAM_GAIN) => {
                        Some(ChannelParam::Gain)
                    }
                    (NodeBody::Bus(_), crate::graph::BusSpec::PARAM_PAN)
                    | (NodeBody::AudioIn(_), crate::graph::AudioInSpec::PARAM_PAN) => {
                        Some(ChannelParam::Pan)
                    }
                    _ => None,
                };
                if let Some(ch_param) = strip_field {
                    if has_mixer_automation(
                        plan,
                        MixerParamTarget::Channel {
                            channel: ch_ref,
                            param: ch_param,
                        },
                    ) || (ch_param == ChannelParam::Gain
                        && has_mixer_automation(
                            plan,
                            MixerParamTarget::ChannelGainScale { channel: ch_ref },
                        ))
                    {
                        return PlanPatchOutcome::NeedsFullCompile;
                    }
                    let strip = match ch_ref {
                        ChannelRef::Master => Some(&mut plan.score.mixer.master.strip),
                        ChannelRef::Channel(cid) => plan
                            .score
                            .mixer
                            .channels
                            .iter_mut()
                            .find(|c| c.id == cid)
                            .map(|c| &mut c.strip),
                    };
                    if let Some(strip) = strip {
                        let patch = match ch_param {
                            ChannelParam::Gain => {
                                strip.gain = denorm;
                                LiveParamPatch::MixerGain {
                                    channel: ch_ref,
                                    gain: denorm,
                                }
                            }
                            ChannelParam::Pan => {
                                strip.pan = denorm;
                                LiveParamPatch::MixerPan {
                                    channel: ch_ref,
                                    pan: denorm,
                                }
                            }
                        };
                        return PlanPatchOutcome::Tier0Live(vec![patch]);
                    }
                }
            }

            // 2. Studio `EffectInsert` (`Eq`, `Compressor`, `Limiter`, `Chorus`, `Delay`, `Reverb`, stream `Filter`/`Drive`).
            if let Some((ch_ref, dev_id)) = find_effect_insert(plan, node) {
                let dev_tag = find_effect_device_mut(&mut plan.score.mixer, ch_ref, dev_id)
                    .map(|d| d.kind.tag());
                if let Some(tag) = dev_tag {
                    if let Some(ep) = node_param_to_effect_param(tag, param) {
                        if has_mixer_automation(
                            plan,
                            MixerParamTarget::Device {
                                device_id: dev_id,
                                param: ep,
                            },
                        ) {
                            return PlanPatchOutcome::NeedsFullCompile;
                        }
                        let (lo, hi) = ep.range();
                        let clamped = denorm.clamp(lo, hi);
                        let ep_norm = ep.normalize(clamped);
                        if let Some(dev) =
                            find_effect_device_mut(&mut plan.score.mixer, ch_ref, dev_id)
                        {
                            ep.write_kind_native(&mut dev.kind, clamped);
                            if spec.policy == UpdatePolicy::Continuous && !ep.is_discrete() {
                                return PlanPatchOutcome::Tier0Live(vec![
                                    LiveParamPatch::EffectParam {
                                        device_id: dev_id,
                                        param: ep,
                                        norm: ep_norm,
                                    },
                                ]);
                            }
                            return PlanPatchOutcome::Tier1ScorePatched;
                        }
                    }
                }
            }

            // 3. Voice/rig modular DSP node (`Vco`, `Sampler`, `Noise`, `Env`, `Lfo`, `Filter`, `Drive`, `LoFi`, `Resonator`, `Vca`).
            if let Some((vg_idx, zone_id, mod_id)) = find_voice_module(plan, node) {
                if let Some(mp) = node_param_to_module_param(&n.body, param) {
                    let inst_idx = plan.voice_groups[vg_idx].inst_idx;
                    let inst_id = plan.voice_groups[vg_idx].inst_id;
                    let target_ip = InstrumentParam::Module {
                        zone: zone_id,
                        module: mod_id,
                        param: mp,
                    };
                    if has_mod_lane(plan, inst_idx, target_ip) {
                        return PlanPatchOutcome::NeedsFullCompile;
                    }
                    if let Some(inst) = plan.score.instruments.get_mut(usize::from(inst_idx)) {
                        if let Some(zone) = inst.rack.zone_mut(zone_id) {
                            if let Some(module) = zone.module_mut(mod_id) {
                                if module.kind.write_native(mp, denorm).is_ok() {
                                    if spec.policy == UpdatePolicy::Continuous
                                        && mp.is_automatable()
                                        && !mp.is_frame_based()
                                    {
                                        return PlanPatchOutcome::Tier0Live(vec![
                                            LiveParamPatch::VoiceModuleParam {
                                                inst_id,
                                                zone_id,
                                                module_id: mod_id,
                                                param: mp,
                                                norm: mp.normalize(denorm),
                                            },
                                        ]);
                                    }
                                    return PlanPatchOutcome::Tier1ScorePatched;
                                }
                            }
                        }
                    }
                }
            }

            PlanPatchOutcome::NeedsFullCompile
        }
        ParamTarget::Wire { wire, param } => {
            if param != WIRE_PARAM_AMOUNT {
                return PlanPatchOutcome::NeedsFullCompile;
            }
            let Some(w) = graph.wire(wire) else {
                return PlanPatchOutcome::NeedsFullCompile;
            };
            let resolved_wire_amt = {
                let init_ctx = build_init_ctx(plan, project, live_values);
                resolve_signal_wire_payload(graph, w, &init_ctx).map_or(1.0, |(_, a, _, _)| a)
            };

            // 1. Auxiliary Send wire (`Bus` -> `Return`).
            if let Some(&(ch_ref, ret_id)) = plan.send_wires.get(&wire) {
                if has_mixer_automation(
                    plan,
                    MixerParamTarget::Send {
                        channel: ch_ref,
                        target: ret_id,
                    },
                ) {
                    return PlanPatchOutcome::NeedsFullCompile;
                }
                let amount = resolved_wire_amt.clamp(0.0, 1.0);
                if let ChannelRef::Channel(cid) = ch_ref {
                    if let Some(ch) = plan.score.mixer.channels.iter_mut().find(|c| c.id == cid) {
                        if let Some(send) = ch.sends.iter_mut().find(|s| s.target == ret_id) {
                            send.amount = amount;
                            for op in &mut plan.stream_ops {
                                if let StreamOp::ParallelSend {
                                    from_channel,
                                    to_return,
                                    amount: op_amt,
                                    ..
                                } = op
                                {
                                    if *from_channel == cid && *to_return == ret_id {
                                        *op_amt = amount;
                                    }
                                }
                            }
                            return PlanPatchOutcome::Tier0Live(vec![LiveParamPatch::MixerSend {
                                channel: ch_ref,
                                target: ret_id,
                                amount,
                            }]);
                        }
                    }
                }
            }

            // 2. Internal modular voice `PatchCable` amount.
            for vg in &plan.voice_groups {
                if let Some(&(zone_id, cable_id, tag, port)) = vg.wire_to_cable.get(&wire) {
                    let target_ip = InstrumentParam::Cable {
                        zone: zone_id,
                        cable: cable_id,
                    };
                    if has_mod_lane(plan, vg.inst_idx, target_ip) {
                        return PlanPatchOutcome::NeedsFullCompile;
                    }
                    let cable_amt = scale_wire_to_cable_amount(tag, port, resolved_wire_amt);
                    let norm = normalize_cable_amount(tag, port, cable_amt);
                    if let Some(inst) = plan.score.instruments.get_mut(usize::from(vg.inst_idx)) {
                        if let Some(zone) = inst.rack.zone_mut(zone_id) {
                            if let Some(cable) = zone.cables.iter_mut().find(|c| c.id == cable_id) {
                                cable.amount = cable_amt;
                                return PlanPatchOutcome::Tier0Live(vec![
                                    LiveParamPatch::VoiceCableAmount {
                                        inst_id: vg.inst_id,
                                        zone_id,
                                        cable_id,
                                        norm,
                                    },
                                ]);
                            }
                        }
                    }
                }
            }

            PlanPatchOutcome::NeedsFullCompile
        }
    }
}

fn find_bus_or_audio_in_channel(plan: &ExecutionPlan, nid: NodeId) -> Option<ChannelRef> {
    plan.stream_ops.iter().find_map(|op| match *op {
        StreamOp::BusMix {
            node_id, channel, ..
        } if node_id == nid => Some(channel),
        StreamOp::AudioInput {
            node_id,
            channel_id,
        } if node_id == nid => Some(ChannelRef::Channel(channel_id)),
        _ => None,
    })
}

fn find_effect_insert(plan: &ExecutionPlan, nid: NodeId) -> Option<(ChannelRef, u64)> {
    plan.stream_ops.iter().find_map(|op| match *op {
        StreamOp::EffectInsert {
            node_id,
            device_id,
            channel,
            ..
        } if node_id == nid => Some((channel, device_id)),
        _ => None,
    })
}

fn find_effect_device_mut(
    mixer: &mut crate::mixer::Mixer,
    channel: ChannelRef,
    device_id: u64,
) -> Option<&mut crate::mixer::EffectDevice> {
    match channel {
        ChannelRef::Master => mixer.master.inserts.iter_mut().find(|d| d.id == device_id),
        ChannelRef::Channel(cid) => mixer
            .channels
            .iter_mut()
            .find(|c| c.id == cid)?
            .inserts
            .iter_mut()
            .find(|d| d.id == device_id),
    }
}

fn find_voice_module(plan: &ExecutionPlan, nid: NodeId) -> Option<(usize, u16, u16)> {
    plan.voice_groups.iter().enumerate().find_map(|(idx, vg)| {
        vg.node_to_module
            .get(&nid)
            .map(|&(zone_id, mod_id)| (idx, zone_id, mod_id))
    })
}
