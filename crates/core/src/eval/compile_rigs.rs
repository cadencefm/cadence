//! Synthesis subgraph partitioning, transparent `Split` pad auto-packing, and lowering into
//! `ScoreInstrument`s (`GroupScope::Poly`, auto-packed multi-zone `Split` kits/multisamplers,
//! and continuous/cross-port modular rigs).

pub(crate) use super::compile_zone::{
    alloc_id, count_audio, resolve_cloned_body, sanitize_channel_name, scale_wire_to_cable_amount,
};
use super::compile_zone::{build_rack_zone, filter_modular_members, infer_zone_root_midi};
use super::control::ControlEvalCtx;
use super::events::MAX_EVENT_DAG_DEPTH;
use crate::graph::{
    BusRole, EventRoute, GroupId, GroupScope, InPort, NodeBody, NodeId, OutPort, ProjectGraph,
    WireId, WirePayload, MAX_ZONE_MEMBERS,
};
use crate::mixer::{Channel, ChannelKind, ChannelRef, LiveFlags, MAX_AUDIO_CHANNELS};
use crate::rack::{
    compile_zone_graph, InPort as RackInPort, ModuleKindTag, RackPatch, VoiceMode, VoiceSettings,
    MAX_ZONES,
};
use crate::score::{ScoreInstrument, MAX_INSTRUMENTS};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) const GROUP_INST_ID_BIT: u64 = 1_u64 << 30;
const PACKED_SPLIT_INST_ID_BIT: u64 = 1_u64 << 29;

/// One lowered synthesis/sampler voice group, auto-packed `Split` kit/multisampler, or continuous rig.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledVoiceGroup {
    pub inst_idx: u8,
    pub inst_id: u64,
    pub channel_id: u64,
    pub group_id: Option<GroupId>,
    pub poly_voices: Option<u8>,
    pub is_continuous_rig: bool,
    pub ungated_drone: bool,
    pub zone_members: Vec<(u16, BTreeSet<NodeId>)>,
    pub node_to_module: BTreeMap<NodeId, (u16, u16)>,
    pub wire_to_cable: BTreeMap<WireId, (u16, u16, ModuleKindTag, RackInPort)>,
}

pub(crate) fn is_modular_body(body: &NodeBody) -> bool {
    matches!(
        body,
        NodeBody::Vco(_)
            | NodeBody::Sampler(_)
            | NodeBody::Noise(_)
            | NodeBody::Env(_)
            | NodeBody::Lfo(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
            | NodeBody::Vca(_)
    )
}

fn is_audio_modular_body(body: &NodeBody) -> bool {
    matches!(
        body,
        NodeBody::Vco(_)
            | NodeBody::Sampler(_)
            | NodeBody::Noise(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
            | NodeBody::Vca(_)
    )
}

fn is_modular_port(port: InPort) -> bool {
    matches!(
        port,
        InPort::AudioIn
            | InPort::PitchCv
            | InPort::TrigIn
            | InPort::FmIn
            | InPort::PwCv
            | InPort::Cv
    )
}

pub(crate) fn is_stream_filter_or_drive(
    graph: &ProjectGraph,
    nid: NodeId,
    grouped_voice_nodes: &BTreeSet<NodeId>,
) -> bool {
    let mut has_stream_audio_in = false;
    for w in graph.wires().values() {
        if w.muted {
            continue;
        }
        if w.to.0 == nid {
            if matches!(
                w.to.1,
                InPort::Cv | InPort::PitchCv | InPort::TrigIn | InPort::FmIn | InPort::PwCv
            ) && graph.node(w.from.0).is_some_and(|sn| {
                !grouped_voice_nodes.contains(&w.from.0) && is_modular_body(&sn.body)
            }) {
                return false;
            }
            if w.to.1 == InPort::AudioIn {
                let Some(src) = graph.node(w.from.0) else {
                    continue;
                };
                if grouped_voice_nodes.contains(&w.from.0)
                    || matches!(
                        src.body,
                        NodeBody::AudioIn(_)
                            | NodeBody::Bus(_)
                            | NodeBody::Eq(_)
                            | NodeBody::Compressor(_)
                            | NodeBody::Limiter(_)
                            | NodeBody::Chorus(_)
                            | NodeBody::Delay(_)
                            | NodeBody::Reverb(_)
                    )
                {
                    has_stream_audio_in = true;
                } else if is_modular_body(&src.body)
                    && !matches!(src.body, NodeBody::Filter(_) | NodeBody::Drive(_))
                {
                    return false;
                } else if matches!(src.body, NodeBody::Filter(_) | NodeBody::Drive(_))
                    && is_stream_filter_or_drive(graph, w.from.0, grouped_voice_nodes)
                {
                    has_stream_audio_in = true;
                }
            }
        }
        if w.from.0 == nid
            && matches!(
                w.to.1,
                InPort::FmIn | InPort::PwCv | InPort::PitchCv | InPort::Cv
            )
            && !grouped_voice_nodes.contains(&w.to.0)
            && graph
                .node(w.to.0)
                .is_some_and(|dn| is_modular_body(&dn.body))
        {
            return false;
        }
    }
    has_stream_audio_in
}

pub(crate) fn partition_continuous_rigs(
    graph: &ProjectGraph,
    candidates: &BTreeSet<NodeId>,
) -> Vec<BTreeSet<NodeId>> {
    let mut visited = BTreeSet::new();
    let mut comps = Vec::new();

    for &start in candidates {
        if visited.contains(&start) {
            continue;
        }
        let mut comp = BTreeSet::new();
        let mut queue = VecDeque::from([start]);
        visited.insert(start);
        while let Some(cur) = queue.pop_front() {
            comp.insert(cur);
            for w in graph.wires().values() {
                if w.muted || !is_modular_port(w.to.1) {
                    continue;
                }
                if w.from.0 == cur && candidates.contains(&w.to.0) && visited.insert(w.to.0) {
                    queue.push_back(w.to.0);
                } else if w.to.0 == cur
                    && candidates.contains(&w.from.0)
                    && visited.insert(w.from.0)
                {
                    queue.push_back(w.from.0);
                }
            }
        }
        let has_audio = comp.iter().any(|&nid| {
            graph
                .node(nid)
                .is_some_and(|n| is_audio_modular_body(&n.body))
        });
        if has_audio {
            comps.push(comp);
        }
    }
    comps
}

/// Inspect incoming `Split` `WirePayload::Events` wires landing on `members`.
/// Returns `Some((split_id, route))` when all direct `Split` wires feeding `members`
/// come from one `Split` node with a consistent `EventRoute`.
fn find_direct_split_route(
    graph: &ProjectGraph,
    members: &BTreeSet<NodeId>,
) -> Option<(NodeId, EventRoute)> {
    let mut found: Option<(NodeId, EventRoute)> = None;
    for w in graph.wires().values() {
        if w.muted
            || !members.contains(&w.to.0)
            || !matches!(w.to.1, InPort::Events | InPort::PitchCv | InPort::TrigIn)
        {
            continue;
        }
        let Some(src) = graph.node(w.from.0) else {
            continue;
        };
        if !matches!(src.body, NodeBody::Split(_)) {
            continue;
        }
        let WirePayload::Events(route) = w.payload else {
            continue;
        };
        match found {
            None => found = Some((w.from.0, route)),
            Some((prev_sid, prev_route)) if prev_sid == w.from.0 && prev_route == route => {}
            Some(_) => return None,
        }
    }
    found
}

/// Trace upstream from `members` through `Split` and `Transform` nodes to resolve any
/// `(choke_scope_id, choke_group)` assigned by an upstream `Split` `EventRoute`.
fn find_upstream_split_choke(
    graph: &ProjectGraph,
    members: &BTreeSet<NodeId>,
) -> Option<(u64, u8)> {
    if let Some((split_id, route)) = find_direct_split_route(graph, members) {
        if let Some(cg) = route.choke_group {
            return Some((split_id.get(), cg));
        }
    }
    let mut stack: Vec<(NodeId, usize)> = Vec::new();
    let mut visited = BTreeSet::new();
    for w in graph.wires().values() {
        if w.muted
            || !members.contains(&w.to.0)
            || !matches!(w.to.1, InPort::Events | InPort::PitchCv | InPort::TrigIn)
        {
            continue;
        }
        if let WirePayload::Events(route) = w.payload {
            if let Some(cg) = route.choke_group {
                if graph
                    .node(w.from.0)
                    .is_some_and(|n| matches!(n.body, NodeBody::Split(_)))
                {
                    return Some((w.from.0.get(), cg));
                }
            }
        }
        if visited.insert(w.from.0) {
            stack.push((w.from.0, 1));
        }
    }
    while let Some((cur, depth)) = stack.pop() {
        if depth >= MAX_EVENT_DAG_DEPTH {
            continue;
        }
        let Some(node) = graph.node(cur) else {
            continue;
        };
        if !matches!(node.body, NodeBody::Transform(_) | NodeBody::Split(_)) {
            continue;
        }
        for w in graph.wires().values() {
            if w.muted
                || w.to.0 != cur
                || !matches!(w.to.1, InPort::MainIn | InPort::SideIn | InPort::Events)
            {
                continue;
            }
            if let WirePayload::Events(route) = w.payload {
                if let Some(cg) = route.choke_group {
                    if graph
                        .node(w.from.0)
                        .is_some_and(|n| matches!(n.body, NodeBody::Split(_)))
                    {
                        return Some((w.from.0.get(), cg));
                    }
                }
            }
            if visited.insert(w.from.0) {
                stack.push((w.from.0, depth + 1));
            }
        }
    }
    None
}

/// If `members` has exactly one outgoing non-muted audio wire terminating directly on a
/// non-`Return` `Bus` (no divergent studio FX inserts, return sends, or parallel taps),
/// return that destination `Bus` `NodeId`.
fn find_single_converging_bus(graph: &ProjectGraph, members: &BTreeSet<NodeId>) -> Option<NodeId> {
    let mut dst_bus: Option<NodeId> = None;
    for w in graph.wires().values() {
        if w.muted || !members.contains(&w.from.0) || members.contains(&w.to.0) {
            continue;
        }
        if w.from.1 != OutPort::Out {
            continue;
        }
        if w.to.1 == InPort::AudioIn {
            let dst = graph.node(w.to.0)?;
            match &dst.body {
                NodeBody::Bus(b) if b.role != BusRole::Return => {
                    if let Some(prev) = dst_bus {
                        if prev != w.to.0 {
                            return None;
                        }
                    } else {
                        dst_bus = Some(w.to.0);
                    }
                }
                _ => return None,
            }
        }
    }
    dst_bus
}

/// Check whether `members` has explicit cross-port `PitchCv`/`TrigIn` splitting (which
/// relies on monophonic voice retargeting across separate pitch and trigger streams).
fn has_cross_port_split(graph: &ProjectGraph, members: &BTreeSet<NodeId>) -> bool {
    let mut pitch_srcs = BTreeSet::new();
    let mut trig_srcs = BTreeSet::new();
    for w in graph.wires().values() {
        if w.muted || !members.contains(&w.to.0) || members.contains(&w.from.0) {
            continue;
        }
        match w.to.1 {
            InPort::PitchCv => {
                pitch_srcs.insert(w.from.0);
            }
            InPort::TrigIn => {
                trig_srcs.insert(w.from.0);
            }
            _ => {}
        }
    }
    !pitch_srcs.is_empty() && !trig_srcs.is_empty() && pitch_srcs != trig_srcs
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_voice_groups_and_rigs(
    graph: &ProjectGraph,
    explicit_groups: &[(GroupId, &crate::graph::Group)],
    continuous_components: &[BTreeSet<NodeId>],
    init_ctx: &ControlEvalCtx<'_>,
    next_channel_id: &mut u64,
    channels: &mut Vec<Channel>,
    flags: &mut LiveFlags,
) -> Result<(Vec<ScoreInstrument>, Vec<CompiledVoiceGroup>)> {
    let mut instruments = Vec::new();
    let mut voice_groups = Vec::new();

    for &(gid, grp) in explicit_groups {
        if instruments.len() >= MAX_INSTRUMENTS || count_audio(channels) >= MAX_AUDIO_CHANNELS {
            break;
        }
        let cid = alloc_id(next_channel_id);
        let ch = Channel::new(cid, ChannelKind::Audio, sanitize_channel_name(&grp.name));
        let inst_idx = instruments.len() as u8;
        let inst_id = GROUP_INST_ID_BIT | (gid.get() & (GROUP_INST_ID_BIT - 1));
        if let Some((inst, vg)) =
            build_group_instrument(graph, inst_idx, inst_id, cid, gid, grp, init_ctx, flags)?
        {
            channels.push(ch);
            instruments.push(inst);
            voice_groups.push(vg);
        }
    }

    // Group packable `Split`-fed voice/pad components that converge cleanly onto the same
    // downstream `Bus` without independent FX/sidechain branches or per-pad solo isolation.
    let mut pack_buckets: BTreeMap<(NodeId, NodeId), Vec<(usize, EventRoute)>> = BTreeMap::new();
    for (idx, comp) in continuous_components.iter().enumerate() {
        if comp.len() > MAX_ZONE_MEMBERS {
            continue;
        }
        if comp
            .iter()
            .any(|&nid| graph.node(nid).is_some_and(|n| n.solo))
        {
            continue;
        }
        let Some((split_id, route)) = find_direct_split_route(graph, comp) else {
            continue;
        };
        let Some(target_bus) = find_single_converging_bus(graph, comp) else {
            continue;
        };
        pack_buckets
            .entry((split_id, target_bus))
            .or_default()
            .push((idx, route));
    }

    let mut packed_indices = BTreeSet::new();
    for ((split_id, _target_bus), mut entries) in pack_buckets {
        if entries.len() < 2 {
            continue;
        }
        entries.sort_by(|(ia, ra), (ib, rb)| {
            ra.low_midi
                .cmp(&rb.low_midi)
                .then_with(|| ra.high_midi.cmp(&rb.high_midi))
                .then_with(|| ra.low_vel.total_cmp(&rb.low_vel))
                .then_with(|| ia.cmp(ib))
        });
        for &(idx, _) in &entries {
            packed_indices.insert(idx);
        }
        for (batch_idx, chunk) in entries.chunks(MAX_ZONES).enumerate() {
            if instruments.len() >= MAX_INSTRUMENTS || count_audio(channels) >= MAX_AUDIO_CHANNELS {
                break;
            }
            let base_name = graph.node(split_id).map_or_else(
                || "Split Kit".to_string(),
                |n| sanitize_channel_name(&n.name),
            );
            let name = if batch_idx == 0 {
                base_name
            } else {
                sanitize_channel_name(&format!("{base_name} {}", batch_idx + 1))
            };
            let cid = alloc_id(next_channel_id);
            let ch = Channel::new(cid, ChannelKind::Audio, name.clone());
            let inst_idx = instruments.len() as u8;
            let inst_id = PACKED_SPLIT_INST_ID_BIT
                | ((split_id.get() & 0x01FF_FFFF) << 4)
                | ((batch_idx as u64) & 0xF);
            let batch_slices: Vec<(&BTreeSet<NodeId>, EventRoute)> = chunk
                .iter()
                .map(|&(idx, route)| (&continuous_components[idx], route))
                .collect();
            if let Some((inst, vg)) = build_packed_split_instrument(
                graph,
                inst_idx,
                inst_id,
                cid,
                split_id,
                &name,
                &batch_slices,
                init_ctx,
                flags,
            )? {
                channels.push(ch);
                instruments.push(inst);
                voice_groups.push(vg);
            }
        }
    }

    for (idx, comp) in continuous_components.iter().enumerate() {
        if packed_indices.contains(&idx) {
            continue;
        }
        if instruments.len() >= MAX_INSTRUMENTS || count_audio(channels) >= MAX_AUDIO_CHANNELS {
            break;
        }
        let Some(&first_nid) = comp.first() else {
            continue;
        };
        let name = graph
            .node(first_nid)
            .map_or_else(|| "Rig".to_string(), |n| sanitize_channel_name(&n.name));
        let cid = alloc_id(next_channel_id);
        let ch = Channel::new(cid, ChannelKind::Audio, name.clone());
        let inst_idx = instruments.len() as u8;
        let inst_id = first_nid.get() & (PACKED_SPLIT_INST_ID_BIT - 1);
        let (inst, vg) = build_continuous_instrument(
            graph, inst_idx, inst_id, cid, &name, comp, init_ctx, flags,
        )?;
        channels.push(ch);
        instruments.push(inst);
        voice_groups.push(vg);
    }

    Ok((instruments, voice_groups))
}

#[allow(clippy::too_many_arguments)]
fn build_packed_split_instrument(
    graph: &ProjectGraph,
    inst_idx: u8,
    inst_id: u64,
    channel_id: u64,
    split_id: NodeId,
    name: &str,
    entries: &[(&BTreeSet<NodeId>, EventRoute)],
    init_ctx: &ControlEvalCtx<'_>,
    flags: &mut LiveFlags,
) -> Result<Option<(ScoreInstrument, CompiledVoiceGroup)>> {
    let mut zones = Vec::with_capacity(entries.len());
    let mut zone_members = Vec::with_capacity(entries.len());
    let mut node_to_module = BTreeMap::new();
    let mut wire_to_cable = BTreeMap::new();
    let mut all_muted = true;

    for (i, &(members, route)) in entries.iter().enumerate() {
        let mod_members = filter_modular_members(graph, members);
        if mod_members.is_empty() {
            continue;
        }
        if mod_members
            .iter()
            .any(|&nid| graph.node(nid).is_some_and(|n| !n.muted))
        {
            all_muted = false;
        }
        let zid = (i + 1) as u16;
        let zone_name = mod_members
            .first()
            .and_then(|&nid| graph.node(nid))
            .map_or_else(|| format!("Pad {zid}"), |n| n.name.clone());
        let root = route
            .root_override
            .or_else(|| infer_zone_root_midi(graph, &mod_members, init_ctx))
            .unwrap_or(route.low_midi)
            .min(127);
        let choke_scope_id = route.choke_group.map(|_| split_id.get());
        let z = build_rack_zone(
            graph,
            zid,
            &zone_name,
            (route.low_midi, route.high_midi, root),
            (route.low_vel, route.high_vel),
            route.choke_group,
            choke_scope_id,
            VoiceSettings::default(),
            &mod_members,
            init_ctx,
            &mut node_to_module,
            &mut wire_to_cable,
        )?;
        zones.push(z);
        zone_members.push((zid, mod_members));
    }

    if zones.is_empty() {
        return Ok(None);
    }
    if all_muted {
        let _ = flags.set_channel_muted(ChannelRef::Channel(channel_id), true);
    }

    let rack = RackPatch {
        kit_name: sanitize_channel_name(name),
        zones,
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    let mut inst = ScoreInstrument {
        id: inst_id,
        name: sanitize_channel_name(name),
        rack,
        compiled_zones: Vec::new(),
        channel: channel_id,
    };
    inst.compile_zones()?;

    Ok(Some((
        inst,
        CompiledVoiceGroup {
            inst_idx,
            inst_id,
            channel_id,
            group_id: None,
            poly_voices: None,
            is_continuous_rig: false,
            ungated_drone: false,
            zone_members,
            node_to_module,
            wire_to_cable,
        },
    )))
}

#[allow(clippy::too_many_arguments)]
fn build_group_instrument(
    graph: &ProjectGraph,
    inst_idx: u8,
    inst_id: u64,
    channel_id: u64,
    gid: GroupId,
    grp: &crate::graph::Group,
    init_ctx: &ControlEvalCtx<'_>,
    flags: &mut LiveFlags,
) -> Result<Option<(ScoreInstrument, CompiledVoiceGroup)>> {
    let mut zones = Vec::new();
    let mut zone_members = Vec::new();
    let mut node_to_module = BTreeMap::new();
    let mut wire_to_cable = BTreeMap::new();

    if grp
        .members
        .iter()
        .any(|&nid| graph.node(nid).is_some_and(|n| n.solo))
    {
        let _ = flags.set_channel_solo(ChannelRef::Channel(channel_id), true);
    }
    if !grp.members.is_empty()
        && grp
            .members
            .iter()
            .all(|&nid| graph.node(nid).is_none_or(|n| n.muted))
    {
        let _ = flags.set_channel_muted(ChannelRef::Channel(channel_id), true);
    }

    let poly_voices = match &grp.scope {
        GroupScope::Poly {
            voices,
            legato,
            glide_ms,
        } => {
            let members = filter_modular_members(graph, &grp.members);
            if members.is_empty() {
                return Ok(None);
            }
            let voice = VoiceSettings {
                voice_mode: if *voices <= 1 {
                    VoiceMode::Mono
                } else {
                    VoiceMode::Poly
                },
                legato: *legato,
                glide_ms: *glide_ms,
                ..VoiceSettings::default()
            };
            let upstream_choke = find_upstream_split_choke(graph, &members);
            let root = infer_zone_root_midi(graph, &members, init_ctx).unwrap_or(60);
            let z = build_rack_zone(
                graph,
                1,
                &grp.name,
                (0, 127, root),
                (0.0, 1.0),
                upstream_choke.map(|(_, cg)| cg),
                upstream_choke.map(|(scope, _)| scope),
                voice,
                &members,
                init_ctx,
                &mut node_to_module,
                &mut wire_to_cable,
            )?;
            zones.push(z);
            zone_members.push((1, members));
            Some(*voices)
        }
        GroupScope::Visual => return Ok(None),
    };

    let rack = RackPatch {
        kit_name: String::new(),
        zones,
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    let mut inst = ScoreInstrument {
        id: inst_id,
        name: sanitize_channel_name(&grp.name),
        rack,
        compiled_zones: Vec::new(),
        channel: channel_id,
    };
    inst.compile_zones()?;

    Ok(Some((
        inst,
        CompiledVoiceGroup {
            inst_idx,
            inst_id,
            channel_id,
            group_id: Some(gid),
            poly_voices,
            is_continuous_rig: false,
            ungated_drone: false,
            zone_members,
            node_to_module,
            wire_to_cable,
        },
    )))
}

#[allow(clippy::too_many_arguments)]
fn build_continuous_instrument(
    graph: &ProjectGraph,
    inst_idx: u8,
    inst_id: u64,
    channel_id: u64,
    name: &str,
    members: &BTreeSet<NodeId>,
    init_ctx: &ControlEvalCtx<'_>,
    flags: &mut LiveFlags,
) -> Result<(ScoreInstrument, CompiledVoiceGroup)> {
    let mut node_to_module = BTreeMap::new();
    let mut wire_to_cable = BTreeMap::new();

    if members
        .iter()
        .any(|&nid| graph.node(nid).is_some_and(|n| n.solo))
    {
        let _ = flags.set_channel_solo(ChannelRef::Channel(channel_id), true);
    }
    if members
        .iter()
        .all(|&nid| graph.node(nid).is_none_or(|n| n.muted))
    {
        let _ = flags.set_channel_muted(ChannelRef::Channel(channel_id), true);
    }

    let direct_split = find_direct_split_route(graph, members);
    let upstream_choke = find_upstream_split_choke(graph, members);
    let voice_mode = if direct_split.is_some() && !has_cross_port_split(graph, members) {
        VoiceMode::Poly
    } else {
        VoiceMode::Mono
    };
    let voice = VoiceSettings {
        voice_mode,
        legato: false,
        glide_ms: 0.0,
        ..VoiceSettings::default()
    };
    let root = direct_split
        .and_then(|(_, r)| r.root_override)
        .or_else(|| infer_zone_root_midi(graph, members, init_ctx))
        .or_else(|| direct_split.map(|(_, r)| r.low_midi))
        .unwrap_or(60)
        .min(127);
    let zone = build_rack_zone(
        graph,
        1,
        name,
        (0, 127, root),
        (0.0, 1.0),
        upstream_choke.map(|(_, cg)| cg),
        upstream_choke.map(|(scope, _)| scope),
        voice,
        members,
        init_ctx,
        &mut node_to_module,
        &mut wire_to_cable,
    )?;
    let compiled = compile_zone_graph(&zone)?;

    let has_osc = members.iter().any(|&nid| {
        graph
            .node(nid)
            .is_some_and(|n| !n.muted && matches!(n.body, NodeBody::Vco(_) | NodeBody::Noise(_)))
    });
    let has_ext_trig = graph.wires().values().any(|w| {
        !w.muted
            && members.contains(&w.to.0)
            && !members.contains(&w.from.0)
            && matches!(w.to.1, InPort::TrigIn | InPort::Events)
            && graph.node(w.from.0).is_some_and(|sn| {
                matches!(
                    sn.body,
                    NodeBody::Notes(_)
                        | NodeBody::Euclidean(_)
                        | NodeBody::Transform(_)
                        | NodeBody::Split(_)
                )
            })
    });
    let ungated_drone = has_osc && compiled.lifetime_envs.is_empty() && !has_ext_trig;

    let rack = RackPatch {
        kit_name: String::new(),
        zones: vec![zone],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    let inst = ScoreInstrument {
        id: inst_id,
        name: name.to_string(),
        rack,
        compiled_zones: vec![compiled],
        channel: channel_id,
    };

    Ok((
        inst,
        CompiledVoiceGroup {
            inst_idx,
            inst_id,
            channel_id,
            group_id: None,
            poly_voices: (voice_mode == VoiceMode::Mono).then_some(1),
            is_continuous_rig: voice_mode == VoiceMode::Mono,
            ungated_drone,
            zone_members: vec![(1, members.clone())],
            node_to_module,
            wire_to_cable,
        },
    ))
}
