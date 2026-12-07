//! Console `Bus`, studio `EffectDevice` insert/parallel routing, and channel graph assembly.

pub(crate) use super::compile_dag::node_param_to_effect_param;
pub use super::compile_dag::StreamOp;
use super::compile_dag::{build_stream_dag_and_pdc, sanitize_group_cycles};
use super::compile_rigs::{
    alloc_id, count_audio, is_modular_body, is_stream_filter_or_drive, lower_voice_groups_and_rigs,
    partition_continuous_rigs, resolve_cloned_body, sanitize_channel_name, CompiledVoiceGroup,
};
use super::control::ControlEvalCtx;
use crate::dsp::limiter_lookahead_frames;
use crate::graph::{
    BusRole, GroupScope, InPort, Node, NodeBody, NodeId, OutPort, Project, ProjectGraph, WireId,
};
use crate::mixer::{
    Channel, ChannelKind, ChannelRef, ChannelSend, ChannelStrip, DrivePatch, EffectDevice,
    EffectKind, EffectKindTag, FilterPatch, LiveFlags, MasterChannel, Mixer, MAX_AUDIO_CHANNELS,
    MAX_EFFECT_DEVICES, MAX_GROUP_BUSES as MAX_MIXER_GROUPS, MAX_INSERTS, MAX_RETURNS, MAX_SENDS,
};
use crate::rack::{DriveModule, FilterModule};
use crate::score::ScoreInstrument;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct LoweredAudioGraph {
    pub instruments: Vec<ScoreInstrument>,
    pub mixer: Mixer,
    pub voice_groups: Vec<CompiledVoiceGroup>,
    pub stream_ops: Vec<StreamOp>,
    pub master_pdc_frames: usize,
    pub bus_channels: BTreeMap<NodeId, ChannelRef>,
    pub audio_in_channels: BTreeMap<NodeId, ChannelRef>,
    pub effect_devices: BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)>,
    pub send_wires: BTreeMap<WireId, (ChannelRef, u64)>,
}

pub(crate) fn lower_audio_graph(
    project: &Project,
    init_ctx: &ControlEvalCtx<'_>,
    sample_rate: u32,
    filter_grooves: std::sync::Arc<[crate::filter_patterns::CompiledFilterPattern]>,
) -> Result<LoweredAudioGraph> {
    let graph = &project.graph;
    let lookahead = limiter_lookahead_frames(f64::from(sample_rate.max(8_000)));

    let mut grouped_voice_nodes = BTreeSet::new();
    let mut explicit_groups = Vec::new();
    for (&gid, grp) in graph.groups() {
        if matches!(grp.scope, GroupScope::Poly { .. }) {
            for &nid in &grp.members {
                if graph.node(nid).is_some_and(|n| is_modular_body(&n.body)) {
                    grouped_voice_nodes.insert(nid);
                }
            }
            explicit_groups.push((gid, grp));
        }
    }

    // Collect all owned `BusSpec::inserts` BEFORE classifying nodes so that `Filter`,
    // `Drive`, or `LoFi` nodes owned as bus inserts are always treated as studio effects
    // rather than leaking into `candidate_mod_nodes` as standalone voice rigs.
    let mut owned_insert_owner: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    for (&nid, node) in graph.nodes() {
        if let NodeBody::Bus(bus) = &node.body {
            for &fx_nid in &bus.inserts {
                owned_insert_owner.insert(fx_nid, nid);
            }
        }
    }

    let mut studio_effect_nodes = BTreeSet::new();
    let mut bus_nodes = Vec::new();
    let mut master_node_id = None;
    let mut audio_in_nodes = Vec::new();
    let mut candidate_mod_nodes = BTreeSet::new();

    for (&nid, node) in graph.nodes() {
        if grouped_voice_nodes.contains(&nid) {
            continue;
        }
        match &node.body {
            NodeBody::Bus(bus) => {
                if bus.role == BusRole::Master {
                    master_node_id = Some(nid);
                }
                bus_nodes.push((nid, node, bus.clone()));
            }
            NodeBody::AudioIn(_) => audio_in_nodes.push((nid, node)),
            NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_) => {
                studio_effect_nodes.insert(nid);
            }
            NodeBody::Filter(_) | NodeBody::Drive(_) | NodeBody::LoFi(_)
                if owned_insert_owner.contains_key(&nid) =>
            {
                studio_effect_nodes.insert(nid);
            }
            NodeBody::Filter(_) | NodeBody::Drive(_) => {
                if is_stream_filter_or_drive(graph, nid, &grouped_voice_nodes) {
                    studio_effect_nodes.insert(nid);
                } else {
                    candidate_mod_nodes.insert(nid);
                }
            }
            body if is_modular_body(body) => {
                candidate_mod_nodes.insert(nid);
            }
            _ => {}
        }
    }

    let continuous_components = partition_continuous_rigs(graph, &candidate_mod_nodes);

    let mut next_channel_id = 1_u64;
    let mut next_device_id = 1_u64;
    let mut channels: Vec<Channel> = Vec::new();
    let mut flags = LiveFlags::default();
    let mut bus_channels: BTreeMap<NodeId, ChannelRef> = BTreeMap::new();
    let mut group_bus_count = 0usize;
    let mut return_bus_count = 0usize;
    let mut master_strip = ChannelStrip::default();

    for (nid, node, bus) in &bus_nodes {
        let nid = *nid;
        let eff_bus = match resolve_cloned_body(graph, node, init_ctx) {
            NodeBody::Bus(b) => b,
            _ => bus.clone(),
        };
        match eff_bus.role {
            BusRole::Master => {
                master_strip = ChannelStrip {
                    gain: eff_bus.gain,
                    pan: eff_bus.pan,
                };
                if node.muted {
                    flags.master_muted = true;
                }
                bus_channels.insert(nid, ChannelRef::Master);
            }
            BusRole::Group if group_bus_count < MAX_MIXER_GROUPS => {
                let cid = alloc_id(&mut next_channel_id);
                group_bus_count += 1;
                let mut ch =
                    Channel::new(cid, ChannelKind::Group, sanitize_channel_name(&node.name));
                ch.strip = ChannelStrip {
                    gain: eff_bus.gain,
                    pan: eff_bus.pan,
                };
                apply_node_mute_solo(node, cid, &mut flags);
                channels.push(ch);
                bus_channels.insert(nid, ChannelRef::Channel(cid));
            }
            BusRole::Return if return_bus_count < MAX_RETURNS => {
                let cid = alloc_id(&mut next_channel_id);
                return_bus_count += 1;
                let mut ch =
                    Channel::new(cid, ChannelKind::Return, sanitize_channel_name(&node.name));
                ch.strip = ChannelStrip {
                    gain: eff_bus.gain,
                    pan: eff_bus.pan,
                };
                apply_node_mute_solo(node, cid, &mut flags);
                channels.push(ch);
                bus_channels.insert(nid, ChannelRef::Channel(cid));
            }
            _ => {
                bus_channels.insert(nid, ChannelRef::Master);
            }
        }
    }

    let (instruments, voice_groups) = lower_voice_groups_and_rigs(
        graph,
        &explicit_groups,
        &continuous_components,
        init_ctx,
        &mut next_channel_id,
        &mut channels,
        &mut flags,
    )?;

    let mut audio_in_channels = BTreeMap::new();
    for (nid, node) in audio_in_nodes {
        if count_audio(&channels) >= MAX_AUDIO_CHANNELS {
            break;
        }
        let NodeBody::AudioIn(spec) = resolve_cloned_body(graph, node, init_ctx) else {
            continue;
        };
        let cid = alloc_id(&mut next_channel_id);
        let mut ch = Channel::new(cid, ChannelKind::Audio, sanitize_channel_name(&node.name));
        ch.strip = ChannelStrip {
            gain: spec.gain,
            pan: spec.pan,
        };
        apply_node_mute_solo(node, cid, &mut flags);
        channels.push(ch);
        audio_in_channels.insert(nid, ChannelRef::Channel(cid));
    }

    let mut master_inserts: Vec<EffectDevice> = Vec::new();
    let mut effect_devices: BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)> = BTreeMap::new();
    let mut send_wires: BTreeMap<WireId, (ChannelRef, u64)> = BTreeMap::new();

    // Attach owned `BusSpec::inserts` chains onto their owning Bus / Master channels first
    // so no upstream voice or group bus can ever steal or duplicate another bus's inserts.
    for (bid, _node, bus) in &bus_nodes {
        let Some(&host_ch) = bus_channels.get(bid) else {
            continue;
        };
        for &fx_nid in &bus.inserts {
            attach_single_effect_to_channel(
                graph,
                host_ch,
                fx_nid,
                init_ctx,
                &mut channels,
                &mut master_inserts,
                &mut next_device_id,
                &mut effect_devices,
            );
        }
    }

    for vg in &voice_groups {
        let members: BTreeSet<NodeId> = vg
            .zone_members
            .iter()
            .flat_map(|(_, m)| m.iter().copied())
            .collect();
        let out_edges = outgoing_stream_wires(graph, &members);
        route_channel_branches(
            graph,
            vg.channel_id,
            &out_edges,
            &studio_effect_nodes,
            &owned_insert_owner,
            &bus_channels,
            init_ctx,
            &mut channels,
            &mut master_inserts,
            &mut next_channel_id,
            &mut next_device_id,
            &mut return_bus_count,
            &mut effect_devices,
            &mut send_wires,
        );
    }

    for (&nid, &ch_ref) in &audio_in_channels {
        if let ChannelRef::Channel(cid) = ch_ref {
            let out_edges = outgoing_stream_wires(graph, &BTreeSet::from([nid]));
            route_channel_branches(
                graph,
                cid,
                &out_edges,
                &studio_effect_nodes,
                &owned_insert_owner,
                &bus_channels,
                init_ctx,
                &mut channels,
                &mut master_inserts,
                &mut next_channel_id,
                &mut next_device_id,
                &mut return_bus_count,
                &mut effect_devices,
                &mut send_wires,
            );
        }
    }

    for (nid, _node, bus) in &bus_nodes {
        let nid = *nid;
        let Some(&ChannelRef::Channel(cid)) = bus_channels.get(&nid) else {
            continue;
        };
        let out_edges = outgoing_stream_wires(graph, &BTreeSet::from([nid]));
        if bus.role == BusRole::Return {
            if let Some(&(_, first_dst, _, _)) = out_edges.first() {
                attach_linear_effects_to_channel(
                    graph,
                    ChannelRef::Channel(cid),
                    first_dst,
                    &studio_effect_nodes,
                    &owned_insert_owner,
                    &bus_channels,
                    init_ctx,
                    &mut channels,
                    &mut master_inserts,
                    &mut next_channel_id,
                    &mut next_device_id,
                    &mut return_bus_count,
                    &mut effect_devices,
                    &mut send_wires,
                );
            }
        } else {
            route_channel_branches(
                graph,
                cid,
                &out_edges,
                &studio_effect_nodes,
                &owned_insert_owner,
                &bus_channels,
                init_ctx,
                &mut channels,
                &mut master_inserts,
                &mut next_channel_id,
                &mut next_device_id,
                &mut return_bus_count,
                &mut effect_devices,
                &mut send_wires,
            );
        }
    }

    if let Some(m_id) = master_node_id {
        attach_shared_master_effects(
            graph,
            m_id,
            &studio_effect_nodes,
            &owned_insert_owner,
            init_ctx,
            &mut master_inserts,
            &mut next_device_id,
            &mut effect_devices,
        );
    }

    sanitize_group_cycles(&mut channels);

    let mixer = Mixer {
        master: MasterChannel {
            strip: master_strip,
            inserts: master_inserts,
        },
        channels,
        automations: Vec::new(),
        ducks: Vec::new(),
        flags,
        filter_env_triggers: Vec::new(),
        filter_grooves,
    };

    let (stream_ops, master_pdc_frames) = build_stream_dag_and_pdc(
        &mixer,
        &voice_groups,
        &audio_in_channels,
        &bus_nodes,
        &bus_channels,
        &effect_devices,
        lookahead,
    );

    Ok(LoweredAudioGraph {
        instruments,
        mixer,
        voice_groups,
        stream_ops,
        master_pdc_frames,
        bus_channels,
        audio_in_channels,
        effect_devices,
        send_wires,
    })
}

fn body_to_effect_kind(body: &NodeBody) -> Option<EffectKind> {
    match body {
        NodeBody::Eq(p) => Some(EffectKind::Eq(*p)),
        NodeBody::Compressor(p) => Some(EffectKind::Compressor(*p)),
        NodeBody::Limiter(p) => Some(EffectKind::Limiter(*p)),
        NodeBody::Chorus(p) => Some(EffectKind::Chorus(*p)),
        NodeBody::Delay(p) => Some(EffectKind::Delay(*p)),
        NodeBody::Reverb(p) => Some(EffectKind::Reverb(*p)),
        NodeBody::Filter(FilterModule {
            mode,
            cutoff_hz,
            resonance,
            drive,
            mix,
            env_pattern,
            env_amount,
            env_decay_ms,
            ..
        }) => Some(EffectKind::Filter(FilterPatch {
            mode: *mode,
            cutoff_hz: cutoff_hz.clamp(20.0, 20_000.0),
            resonance: *resonance,
            drive: *drive,
            mix: *mix,
            env_pattern: (*env_pattern)
                .min((crate::filter_patterns::FILTER_ENV_PATTERN_COUNT - 1) as u8),
            env_node_id: None,
            env_amount: env_amount.clamp(-4.0, 4.0),
            env_decay_ms: env_decay_ms.clamp(15.0, 1_500.0),
        })),
        NodeBody::Drive(DriveModule {
            mode,
            drive,
            asymmetry,
            tone_hz,
            output_db,
            mix,
        }) => Some(EffectKind::Drive(DrivePatch {
            mode: *mode,
            drive: *drive,
            asymmetry: *asymmetry,
            tone_hz: *tone_hz,
            output_db: *output_db,
            mix: *mix,
        })),
        _ => None,
    }
}

fn outgoing_stream_wires(
    graph: &ProjectGraph,
    members: &BTreeSet<NodeId>,
) -> Vec<(WireId, NodeId, f32, bool)> {
    let mut out = Vec::new();
    for (&wid, w) in graph.wires() {
        if !w.muted
            && members.contains(&w.from.0)
            && !members.contains(&w.to.0)
            && w.from.1 == OutPort::Out
            && w.to.1 == InPort::AudioIn
        {
            let amt = match w.payload {
                crate::graph::WirePayload::Signal { amount, .. } => amount,
                _ => 1.0,
            };
            out.push((wid, w.to.0, amt, w.pre_fader));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn route_channel_branches(
    graph: &ProjectGraph,
    src_channel_id: u64,
    out_edges: &[(WireId, NodeId, f32, bool)],
    studio_effect_nodes: &BTreeSet<NodeId>,
    owned_insert_owner: &BTreeMap<NodeId, NodeId>,
    bus_channels: &BTreeMap<NodeId, ChannelRef>,
    init_ctx: &ControlEvalCtx<'_>,
    channels: &mut Vec<Channel>,
    master_inserts: &mut Vec<EffectDevice>,
    next_channel_id: &mut u64,
    next_device_id: &mut u64,
    return_bus_count: &mut usize,
    effect_devices: &mut BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)>,
    send_wires: &mut BTreeMap<WireId, (ChannelRef, u64)>,
) {
    if out_edges.is_empty() {
        if let Some(ch) = channels.iter_mut().find(|c| c.id == src_channel_id) {
            ch.strip.gain = 0.0;
        }
        return;
    }

    let mut primary_chosen = false;
    for &(wid, dst_nid, raw_amt, pre_fader) in out_edges {
        if let Some(&ChannelRef::Channel(ret_cid)) = bus_channels.get(&dst_nid) {
            if channels
                .iter()
                .any(|c| c.id == ret_cid && c.kind == ChannelKind::Return)
            {
                add_send_on_channel(
                    channels,
                    src_channel_id,
                    ret_cid,
                    raw_amt,
                    pre_fader,
                    wid,
                    send_wires,
                );
                continue;
            }
        }

        if !primary_chosen {
            primary_chosen = true;
            if out_edges.len() == 1 {
                if let Some(ch) = channels.iter_mut().find(|c| c.id == src_channel_id) {
                    ch.strip.gain =
                        (ch.strip.gain * raw_amt.max(0.0)).clamp(0.0, crate::dsp::MAX_CHANNEL_GAIN);
                }
            }
            let terminal = attach_linear_effects_to_channel(
                graph,
                ChannelRef::Channel(src_channel_id),
                dst_nid,
                studio_effect_nodes,
                owned_insert_owner,
                bus_channels,
                init_ctx,
                channels,
                master_inserts,
                next_channel_id,
                next_device_id,
                return_bus_count,
                effect_devices,
                send_wires,
            );
            set_channel_output(channels, src_channel_id, terminal);
        } else if *return_bus_count < MAX_RETURNS {
            let ret_cid = alloc_id(next_channel_id);
            *return_bus_count += 1;
            channels.push(Channel::new(
                ret_cid,
                ChannelKind::Return,
                format!("Par {ret_cid}"),
            ));
            let _ = attach_linear_effects_to_channel(
                graph,
                ChannelRef::Channel(ret_cid),
                dst_nid,
                studio_effect_nodes,
                owned_insert_owner,
                bus_channels,
                init_ctx,
                channels,
                master_inserts,
                next_channel_id,
                next_device_id,
                return_bus_count,
                effect_devices,
                send_wires,
            );
            add_send_on_channel(
                channels,
                src_channel_id,
                ret_cid,
                raw_amt,
                pre_fader,
                wid,
                send_wires,
            );
        }
    }
}

fn add_send_on_channel(
    channels: &mut [Channel],
    src_cid: u64,
    ret_cid: u64,
    raw_amt: f32,
    pre_fader: bool,
    wid: WireId,
    send_wires: &mut BTreeMap<WireId, (ChannelRef, u64)>,
) {
    let Some(ch) = channels.iter_mut().find(|c| c.id == src_cid) else {
        return;
    };
    if ch.kind == ChannelKind::Return
        || ch.sends.len() >= MAX_SENDS
        || ch.sends.iter().any(|s| s.target == ret_cid)
    {
        return;
    }
    ch.sends.push(ChannelSend {
        target: ret_cid,
        amount: raw_amt.clamp(0.0, 1.0),
        pre_fader,
    });
    send_wires.insert(wid, (ChannelRef::Channel(src_cid), ret_cid));
}

fn set_channel_output(channels: &mut [Channel], src_cid: u64, out: ChannelRef) {
    let ok = match out {
        ChannelRef::Master => true,
        ChannelRef::Channel(id) => channels
            .iter()
            .any(|c| c.id == id && c.kind == ChannelKind::Group && id != src_cid),
    };
    if let Some(ch) = channels.iter_mut().find(|c| c.id == src_cid) {
        if ch.kind != ChannelKind::Return && ok {
            ch.output = out;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn attach_single_effect_to_channel(
    graph: &ProjectGraph,
    host_channel: ChannelRef,
    fx_nid: NodeId,
    init_ctx: &ControlEvalCtx<'_>,
    channels: &mut [Channel],
    master_inserts: &mut Vec<EffectDevice>,
    next_device_id: &mut u64,
    effect_devices: &mut BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)>,
) -> bool {
    if effect_devices.contains_key(&fx_nid) || (*next_device_id as usize) > MAX_EFFECT_DEVICES {
        return false;
    }
    let Some(fx_node) = graph.node(fx_nid) else {
        return false;
    };
    let Some(kind) = body_to_effect_kind(&resolve_cloned_body(graph, fx_node, init_ctx)) else {
        return false;
    };
    let can_push = match host_channel {
        ChannelRef::Master => master_inserts.len() < MAX_INSERTS,
        ChannelRef::Channel(cid) => channels
            .iter()
            .find(|c| c.id == cid)
            .is_some_and(|c| c.inserts.len() < MAX_INSERTS),
    };
    if !can_push {
        return false;
    }
    let tag = kind.tag();
    let dev_id = alloc_id(next_device_id);
    let dev = EffectDevice {
        id: dev_id,
        name: sanitize_channel_name(&fx_node.name),
        bypassed: fx_node.muted,
        kind,
    };
    match host_channel {
        ChannelRef::Master => master_inserts.push(dev),
        ChannelRef::Channel(cid) => {
            if let Some(ch) = channels.iter_mut().find(|c| c.id == cid) {
                ch.inserts.push(dev);
            }
        }
    }
    effect_devices.insert(fx_nid, (host_channel, dev_id, tag));
    true
}

#[allow(clippy::too_many_arguments)]
fn attach_linear_effects_to_channel(
    graph: &ProjectGraph,
    host_channel: ChannelRef,
    start_nid: NodeId,
    studio_effect_nodes: &BTreeSet<NodeId>,
    owned_insert_owner: &BTreeMap<NodeId, NodeId>,
    bus_channels: &BTreeMap<NodeId, ChannelRef>,
    init_ctx: &ControlEvalCtx<'_>,
    channels: &mut Vec<Channel>,
    master_inserts: &mut Vec<EffectDevice>,
    next_channel_id: &mut u64,
    next_device_id: &mut u64,
    return_bus_count: &mut usize,
    effect_devices: &mut BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)>,
    send_wires: &mut BTreeMap<WireId, (ChannelRef, u64)>,
) -> ChannelRef {
    let mut cur = start_nid;
    let mut visited = BTreeSet::new();

    while studio_effect_nodes.contains(&cur) && visited.insert(cur) {
        if let Some(&owner_bus) = owned_insert_owner.get(&cur) {
            return bus_channels
                .get(&owner_bus)
                .copied()
                .unwrap_or(ChannelRef::Master);
        }
        if effect_devices.contains_key(&cur) {
            break;
        }
        let in_count = graph
            .wires()
            .values()
            .filter(|w| !w.muted && w.to == (cur, InPort::AudioIn))
            .count();
        if in_count > 1 {
            break;
        }
        let _ = attach_single_effect_to_channel(
            graph,
            host_channel,
            cur,
            init_ctx,
            channels,
            master_inserts,
            next_device_id,
            effect_devices,
        );

        let fx_out = outgoing_stream_wires(graph, &BTreeSet::from([cur]));
        let mut main_edges: Vec<(WireId, NodeId, f32, bool)> = Vec::new();
        for (wid, dst_nid, raw_amt, pre_fader) in fx_out {
            if let Some(&ChannelRef::Channel(ret_cid)) = bus_channels.get(&dst_nid) {
                if channels
                    .iter()
                    .any(|c| c.id == ret_cid && c.kind == ChannelKind::Return)
                {
                    if let ChannelRef::Channel(host_cid) = host_channel {
                        add_send_on_channel(
                            channels, host_cid, ret_cid, raw_amt, pre_fader, wid, send_wires,
                        );
                    }
                    continue;
                }
            }
            main_edges.push((wid, dst_nid, raw_amt, pre_fader));
        }

        if main_edges.is_empty() {
            return ChannelRef::Master;
        }
        // Honor any secondary parallel non-Return branches exiting a serial FX node.
        if let ChannelRef::Channel(host_cid) = host_channel {
            for &(wid, par_dst, raw_amt, pre_fader) in main_edges.iter().skip(1) {
                if *return_bus_count >= MAX_RETURNS {
                    break;
                }
                let ret_cid = alloc_id(next_channel_id);
                *return_bus_count += 1;
                channels.push(Channel::new(
                    ret_cid,
                    ChannelKind::Return,
                    format!("Par {ret_cid}"),
                ));
                let _ = attach_linear_effects_to_channel(
                    graph,
                    ChannelRef::Channel(ret_cid),
                    par_dst,
                    studio_effect_nodes,
                    owned_insert_owner,
                    bus_channels,
                    init_ctx,
                    channels,
                    master_inserts,
                    next_channel_id,
                    next_device_id,
                    return_bus_count,
                    effect_devices,
                    send_wires,
                );
                add_send_on_channel(
                    channels, host_cid, ret_cid, raw_amt, pre_fader, wid, send_wires,
                );
            }
        }
        cur = main_edges[0].1;
    }

    bus_channels
        .get(&cur)
        .copied()
        .unwrap_or(ChannelRef::Master)
}

#[allow(clippy::too_many_arguments)]
fn attach_shared_master_effects(
    graph: &ProjectGraph,
    master_nid: NodeId,
    studio_effect_nodes: &BTreeSet<NodeId>,
    owned_insert_owner: &BTreeMap<NodeId, NodeId>,
    init_ctx: &ControlEvalCtx<'_>,
    master_inserts: &mut Vec<EffectDevice>,
    next_device_id: &mut u64,
    effect_devices: &mut BTreeMap<NodeId, (ChannelRef, u64, EffectKindTag)>,
) {
    let mut chain = Vec::new();
    let mut cur = master_nid;
    let mut visited = BTreeSet::new();
    while visited.insert(cur) {
        let incoming: Vec<NodeId> = graph
            .wires()
            .values()
            .filter(|w| !w.muted && w.to == (cur, InPort::AudioIn))
            .map(|w| w.from.0)
            .collect();
        if incoming.len() != 1 {
            break;
        }
        let src = incoming[0];
        if !studio_effect_nodes.contains(&src)
            || effect_devices.contains_key(&src)
            || owned_insert_owner.contains_key(&src)
        {
            break;
        }
        chain.push(src);
        cur = src;
    }
    chain.reverse();
    for fx_nid in chain {
        let _ = attach_single_effect_to_channel(
            graph,
            ChannelRef::Master,
            fx_nid,
            init_ctx,
            &mut [],
            master_inserts,
            next_device_id,
            effect_devices,
        );
    }
}

fn apply_node_mute_solo(node: &Node, cid: u64, flags: &mut LiveFlags) {
    if node.muted {
        let _ = flags.set_channel_muted(ChannelRef::Channel(cid), true);
    }
    if node.solo {
        let _ = flags.set_channel_solo(ChannelRef::Channel(cid), true);
    }
}
