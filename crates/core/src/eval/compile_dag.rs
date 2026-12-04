//! Topological audio `StreamOp` schedule, `Limiter` lookahead Plugin Delay Compensation (PDC),
//! group-bus cycle sanitization, and studio `EffectParam` parameter mapping.

use super::compile_rigs::CompiledVoiceGroup;
use crate::graph::{BusRole, GroupId, Node, NodeId, ParamId};
use crate::mixer::{Channel, ChannelKind, ChannelRef, EffectKind, EffectKindTag, Mixer};
use std::collections::{BTreeMap, BTreeSet};

/// Topologically ordered audio stream operation in [`super::ExecutionPlan`].
#[derive(Clone, Debug, PartialEq)]
pub enum StreamOp {
    VoiceGroup {
        inst_idx: u8,
        channel_id: u64,
        group_id: Option<GroupId>,
        members: BTreeSet<NodeId>,
    },
    AudioInput {
        node_id: NodeId,
        channel_id: u64,
    },
    EffectInsert {
        node_id: NodeId,
        device_id: u64,
        channel: ChannelRef,
        pdc_frames: usize,
    },
    ParallelSend {
        from_channel: u64,
        to_return: u64,
        amount: f32,
        pdc_delay_frames: usize,
    },
    BusMix {
        node_id: NodeId,
        channel: ChannelRef,
        role: BusRole,
        pdc_delay_frames: usize,
    },
}

pub(super) fn sanitize_group_cycles(channels: &mut [Channel]) {
    for i in 0..channels.len() {
        if channels[i].kind != ChannelKind::Group {
            continue;
        }
        let mut visited = BTreeSet::from([channels[i].id]);
        let mut cur = channels[i].output;
        let mut cyclic = false;
        while let ChannelRef::Channel(nid) = cur {
            if !visited.insert(nid) {
                cyclic = true;
                break;
            }
            let Some(ch) = channels.iter().find(|c| c.id == nid) else {
                break;
            };
            if ch.kind != ChannelKind::Group {
                break;
            }
            cur = ch.output;
        }
        if cyclic {
            channels[i].output = ChannelRef::Master;
        }
    }
}

pub(super) fn build_stream_dag_and_pdc(
    mixer: &Mixer,
    voice_groups: &[CompiledVoiceGroup],
    audio_in_channels: &BTreeMap<NodeId, ChannelRef>,
    bus_nodes: &[(NodeId, &Node, crate::graph::BusSpec)],
    bus_channels: &BTreeMap<NodeId, ChannelRef>,
    effect_devices: &BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)>,
    limiter_lookahead: usize,
) -> (Vec<StreamOp>, usize) {
    let mut ops = Vec::new();
    let mut ch_latency: BTreeMap<u64, usize> = BTreeMap::new();
    let dev_to_node: BTreeMap<u64, NodeId> = effect_devices
        .iter()
        .map(|(&nid, &(_, dev_id, _))| (dev_id, nid))
        .collect();

    for vg in voice_groups {
        let members = vg
            .zone_members
            .iter()
            .flat_map(|(_, m)| m.iter().copied())
            .collect();
        ops.push(StreamOp::VoiceGroup {
            inst_idx: vg.inst_idx,
            channel_id: vg.channel_id,
            group_id: vg.group_id,
            members,
        });
        let lat = emit_channel_insert_ops(
            mixer,
            vg.channel_id,
            &dev_to_node,
            limiter_lookahead,
            &mut ops,
        );
        ch_latency.insert(vg.channel_id, lat);
    }

    for (&nid, &ch_ref) in audio_in_channels {
        if let ChannelRef::Channel(cid) = ch_ref {
            ops.push(StreamOp::AudioInput {
                node_id: nid,
                channel_id: cid,
            });
            let lat =
                emit_channel_insert_ops(mixer, cid, &dev_to_node, limiter_lookahead, &mut ops);
            ch_latency.insert(cid, lat);
        }
    }

    let mut remaining_groups: Vec<(NodeId, u64)> = bus_nodes
        .iter()
        .filter_map(|&(nid, _, b)| {
            (b.role == BusRole::Group)
                .then(|| bus_channels.get(&nid))
                .flatten()
                .and_then(|&r| match r {
                    ChannelRef::Channel(cid) => Some((nid, cid)),
                    ChannelRef::Master => None,
                })
        })
        .collect();
    let mut emitted_groups = BTreeSet::new();
    for _ in 0..=remaining_groups.len() {
        let mut next_rem = Vec::new();
        for (nid, cid) in remaining_groups {
            let ready = mixer.channels.iter().all(|c| {
                c.output != ChannelRef::Channel(cid)
                    || c.kind != ChannelKind::Group
                    || emitted_groups.contains(&c.id)
            });
            if ready {
                let max_in = mixer
                    .channels
                    .iter()
                    .filter(|c| c.output == ChannelRef::Channel(cid))
                    .map(|c| ch_latency.get(&c.id).copied().unwrap_or(0))
                    .max()
                    .unwrap_or(0);
                ops.push(StreamOp::BusMix {
                    node_id: nid,
                    channel: ChannelRef::Channel(cid),
                    role: BusRole::Group,
                    pdc_delay_frames: max_in,
                });
                let ins =
                    emit_channel_insert_ops(mixer, cid, &dev_to_node, limiter_lookahead, &mut ops);
                ch_latency.insert(cid, max_in + ins);
                emitted_groups.insert(cid);
            } else {
                next_rem.push((nid, cid));
            }
        }
        if next_rem.is_empty() {
            break;
        }
        remaining_groups = next_rem;
    }

    for ch in &mixer.channels {
        if ch.kind != ChannelKind::Return {
            continue;
        }
        let max_send_in = mixer
            .channels
            .iter()
            .filter(|src| src.sends.iter().any(|s| s.target == ch.id))
            .map(|src| ch_latency.get(&src.id).copied().unwrap_or(0))
            .max()
            .unwrap_or(0);
        for src in &mixer.channels {
            for s in &src.sends {
                if s.target == ch.id {
                    let src_lat = ch_latency.get(&src.id).copied().unwrap_or(0);
                    ops.push(StreamOp::ParallelSend {
                        from_channel: src.id,
                        to_return: ch.id,
                        amount: s.amount,
                        pdc_delay_frames: max_send_in.saturating_sub(src_lat),
                    });
                }
            }
        }
        if let Some(&(nid, _, _)) = bus_nodes
            .iter()
            .find(|&&(nid, _, _)| bus_channels.get(&nid) == Some(&ChannelRef::Channel(ch.id)))
        {
            ops.push(StreamOp::BusMix {
                node_id: nid,
                channel: ChannelRef::Channel(ch.id),
                role: BusRole::Return,
                pdc_delay_frames: max_send_in,
            });
        }
        let ins = emit_channel_insert_ops(mixer, ch.id, &dev_to_node, limiter_lookahead, &mut ops);
        ch_latency.insert(ch.id, max_send_in + ins);
    }

    let max_master_in = mixer
        .channels
        .iter()
        .filter(|c| c.output == ChannelRef::Master)
        .map(|c| ch_latency.get(&c.id).copied().unwrap_or(0))
        .max()
        .unwrap_or(0);
    let mut master_ins_lat = 0usize;
    for dev in &mixer.master.inserts {
        let pdc = if !dev.bypassed && matches!(dev.kind, EffectKind::Limiter(_)) {
            limiter_lookahead
        } else {
            0
        };
        master_ins_lat += pdc;
        if let Some(&nid) = dev_to_node.get(&dev.id) {
            ops.push(StreamOp::EffectInsert {
                node_id: nid,
                device_id: dev.id,
                channel: ChannelRef::Master,
                pdc_frames: pdc,
            });
        }
    }
    if let Some(&(m_nid, _, _)) = bus_nodes
        .iter()
        .find(|&&(_, _, b)| b.role == BusRole::Master)
    {
        ops.push(StreamOp::BusMix {
            node_id: m_nid,
            channel: ChannelRef::Master,
            role: BusRole::Master,
            pdc_delay_frames: max_master_in,
        });
    }

    (ops, max_master_in + master_ins_lat)
}

fn emit_channel_insert_ops(
    mixer: &Mixer,
    cid: u64,
    dev_to_node: &BTreeMap<u64, NodeId>,
    limiter_lookahead: usize,
    ops: &mut Vec<StreamOp>,
) -> usize {
    let Some(ch) = mixer.channel(cid) else {
        return 0;
    };
    let mut lat = 0usize;
    for dev in &ch.inserts {
        let pdc = if !dev.bypassed && matches!(dev.kind, EffectKind::Limiter(_)) {
            limiter_lookahead
        } else {
            0
        };
        lat += pdc;
        if let Some(&nid) = dev_to_node.get(&dev.id) {
            ops.push(StreamOp::EffectInsert {
                node_id: nid,
                device_id: dev.id,
                channel: ChannelRef::Channel(cid),
                pdc_frames: pdc,
            });
        }
    }
    lat
}

pub(crate) fn node_param_to_effect_param(
    tag: EffectKindTag,
    pid: ParamId,
) -> Option<crate::mixer::EffectParam> {
    use crate::mixer::EffectParam as EP;
    match (tag, pid.0) {
        (EffectKindTag::Eq, 0) => Some(EP::Hpf),
        (EffectKindTag::Eq, 1) => Some(EP::Low),
        (EffectKindTag::Eq, 2) => Some(EP::Mid),
        (EffectKindTag::Eq, 3) => Some(EP::MidFreq),
        (EffectKindTag::Eq, 4) => Some(EP::MidQ),
        (EffectKindTag::Eq, 5) => Some(EP::High),
        (EffectKindTag::Compressor, 0) => Some(EP::Threshold),
        (EffectKindTag::Compressor, 1) => Some(EP::Ratio),
        (EffectKindTag::Compressor, 2) => Some(EP::Attack),
        (EffectKindTag::Compressor, 3) => Some(EP::Release),
        (EffectKindTag::Compressor, 4) => Some(EP::Makeup),
        (EffectKindTag::Compressor, 5) => Some(EP::Mix),
        (EffectKindTag::Limiter, 0) => Some(EP::Ceiling),
        (EffectKindTag::Limiter, 1) => Some(EP::InputDrive),
        (EffectKindTag::Limiter, 2) => Some(EP::Release),
        (EffectKindTag::Limiter, 3) => Some(EP::Mix),
        (EffectKindTag::Chorus, 0) => Some(EP::Rate),
        (EffectKindTag::Chorus, 1) => Some(EP::Depth),
        (EffectKindTag::Chorus, 2) => Some(EP::Width),
        (EffectKindTag::Chorus, 3) => Some(EP::Mix),
        (EffectKindTag::Delay, 0) => Some(EP::DelayMode),
        (EffectKindTag::Delay, 1) => Some(EP::Time),
        (EffectKindTag::Delay, 2) => Some(EP::Feedback),
        (EffectKindTag::Delay, 3) => Some(EP::Mix),
        (EffectKindTag::Reverb, 0) => Some(EP::Size),
        (EffectKindTag::Reverb, 1) => Some(EP::Decay),
        (EffectKindTag::Reverb, 2) => Some(EP::Damping),
        (EffectKindTag::Reverb, 3) => Some(EP::Predelay),
        (EffectKindTag::Reverb, 4) => Some(EP::Width),
        (EffectKindTag::Reverb, 5) => Some(EP::Mix),
        (EffectKindTag::Filter, 0) => Some(EP::FilterMode),
        (EffectKindTag::Filter, 1) => Some(EP::Cutoff),
        (EffectKindTag::Filter, 2) => Some(EP::Resonance),
        (EffectKindTag::Filter, 3) => Some(EP::Drive),
        (EffectKindTag::Filter, 6) => Some(EP::Mix),
        (EffectKindTag::Filter, 7) => Some(EP::EnvPattern),
        (EffectKindTag::Filter, 8) => Some(EP::EnvAmount),
        (EffectKindTag::Filter, 9) => Some(EP::EnvDecay),
        (EffectKindTag::Drive, 0) => Some(EP::DriveMode),
        (EffectKindTag::Drive, 1) => Some(EP::Drive),
        (EffectKindTag::Drive, 2) => Some(EP::Asymmetry),
        (EffectKindTag::Drive, 3) => Some(EP::Tone),
        (EffectKindTag::Drive, 4) => Some(EP::Output),
        (EffectKindTag::Drive, 5) => Some(EP::Mix),
        _ => None,
    }
}
