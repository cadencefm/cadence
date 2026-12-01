//! `RackZone` module, cable, and exciter-adapter lowering for [`super::compile_rigs`].

use super::compile_rigs::is_modular_body;
use super::control::{resolve_signal_wire_payload, resolve_target_norm, ControlEvalCtx};
use crate::graph::{
    InPort, KitZoneSpec, Node, NodeBody, NodeId, OutPort, ParamTarget, ProjectGraph, WireId,
};
use crate::mixer::{Channel, ChannelKind};
use crate::rack::{
    cable_amount_range, cable_default_amount, InPort as RackInPort, ModuleKind, ModuleKindTag,
    NoiseModule, OutModule, PatchCable, RackModule, RackZone, VcaModule, VoiceSettings,
};
use anyhow::{ensure, Result};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn build_kit_zone(
    graph: &ProjectGraph,
    zone_id: u16,
    kz: &KitZoneSpec,
    members: &BTreeSet<NodeId>,
    init_ctx: &ControlEvalCtx<'_>,
    node_to_module: &mut BTreeMap<NodeId, (u16, u16)>,
    wire_to_cable: &mut BTreeMap<WireId, (u16, u16, ModuleKindTag, RackInPort)>,
) -> Result<RackZone> {
    build_rack_zone(
        graph,
        zone_id,
        &kz.name,
        (kz.low_midi, kz.high_midi, kz.root_midi),
        (kz.low_vel, kz.high_vel),
        kz.choke_group,
        VoiceSettings::default(),
        members,
        init_ctx,
        node_to_module,
        wire_to_cable,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_rack_zone(
    graph: &ProjectGraph,
    zone_id: u16,
    raw_name: &str,
    midi_bounds: (u8, u8, u8),
    vel_bounds: (f32, f32),
    choke_group: Option<u8>,
    voice: VoiceSettings,
    members: &BTreeSet<NodeId>,
    init_ctx: &ControlEvalCtx<'_>,
    node_to_module: &mut BTreeMap<NodeId, (u16, u16)>,
    wire_to_cable: &mut BTreeMap<WireId, (u16, u16, ModuleKindTag, RackInPort)>,
) -> Result<RackZone> {
    let mut modules: Vec<RackModule> = Vec::new();
    let mut local_map: BTreeMap<NodeId, (u16, ModuleKindTag)> = BTreeMap::new();

    for (idx, &nid) in members.iter().enumerate() {
        let Some(node) = graph.node(nid) else {
            continue;
        };
        let resolved = resolve_cloned_body(graph, node, init_ctx);
        let Some(mut kind) = body_to_module_kind(&resolved) else {
            continue;
        };
        if node.muted {
            mute_module_kind(&mut kind);
        }
        let mid = (idx + 1) as u16;
        let tag = kind.tag();
        modules.push(RackModule::new(
            mid,
            sanitize_module_name(&node.name, mid),
            kind,
        ));
        local_map.insert(nid, (mid, tag));
        node_to_module.insert(nid, (zone_id, mid));
    }

    let mut next_mid = (modules.len() + 1) as u16;
    let out_id = next_mid;
    next_mid += 1;

    let mut cables: Vec<PatchCable> = Vec::new();
    let mut next_cid = 1_u16;
    let mut has_internal_audio_out = BTreeSet::new();

    for (&wid, wire) in graph.wires() {
        if wire.muted || !members.contains(&wire.from.0) || !members.contains(&wire.to.0) {
            continue;
        }
        let (Some(&(from_mid, _)), Some(&(to_mid, to_tag))) =
            (local_map.get(&wire.from.0), local_map.get(&wire.to.0))
        else {
            continue;
        };
        let Some((_, wire_amt, _, _)) = resolve_signal_wire_payload(graph, wire, init_ctx) else {
            continue;
        };

        if to_tag == ModuleKindTag::Resonator
            && wire.to.1 == InPort::TrigIn
            && next_mid.saturating_add(1) as usize <= crate::rack::MAX_MODULES_PER_ZONE
        {
            let (noise_id, vca_id) = (next_mid, next_mid + 1);
            next_mid += 2;
            modules.push(RackModule::new(
                noise_id,
                format!("ExcN{noise_id}"),
                ModuleKind::Noise(NoiseModule::default()),
            ));
            modules.push(RackModule::new(
                vca_id,
                format!("ExcV{vca_id}"),
                ModuleKind::Vca(VcaModule::default()),
            ));
            cables.push(PatchCable::new(
                next_cid,
                noise_id,
                vca_id,
                RackInPort::In,
                1.0,
            ));
            cables.push(PatchCable::new(
                next_cid + 1,
                from_mid,
                vca_id,
                RackInPort::Cv,
                scale_wire_to_cable_amount(ModuleKindTag::Vca, RackInPort::Cv, wire_amt),
            ));
            cables.push(PatchCable::new(
                next_cid + 2,
                vca_id,
                to_mid,
                RackInPort::In,
                1.0,
            ));
            next_cid += 3;
            continue;
        }

        let Some(rack_port) = map_rack_in_port(wire.to.1) else {
            continue;
        };
        if !to_tag.accepts_in_port(rack_port)
            || cables.iter().any(|c| {
                c.from_module == from_mid && c.to_module == to_mid && c.to_port == rack_port
            })
        {
            continue;
        }
        if rack_port == RackInPort::In {
            has_internal_audio_out.insert(wire.from.0);
        }
        let amount = scale_wire_to_cable_amount(to_tag, rack_port, wire_amt);
        let cid = next_cid;
        next_cid += 1;
        cables.push(PatchCable::new(cid, from_mid, to_mid, rack_port, amount));
        wire_to_cable.insert(wid, (zone_id, cid, to_tag, rack_port));
    }

    let boundary_emitters = collect_boundary_emitters(
        graph,
        members,
        &local_map,
        &has_internal_audio_out,
        init_ctx,
    );
    modules.push(RackModule::new(
        out_id,
        "Out",
        ModuleKind::Out(OutModule::default()),
    ));
    for (mid, amt) in boundary_emitters {
        if cables.len() < crate::rack::MAX_CABLES_PER_ZONE {
            cables.push(PatchCable::new(next_cid, mid, out_id, RackInPort::In, amt));
            next_cid += 1;
        }
    }

    let zone = RackZone {
        id: zone_id,
        name: sanitize_short_name(raw_name, 32, "Zone"),
        low_midi: midi_bounds.0,
        high_midi: midi_bounds.1,
        root_midi: midi_bounds.2,
        low_vel: vel_bounds.0,
        high_vel: vel_bounds.1,
        gain_db: 0.0,
        pan: 0.0,
        choke_group,
        voice,
        modules,
        cables,
    };
    ensure!(
        zone.validate().is_ok(),
        "Lowered zone '{}' failed validation",
        zone.name
    );
    Ok(zone)
}

fn collect_boundary_emitters(
    graph: &ProjectGraph,
    members: &BTreeSet<NodeId>,
    local_map: &BTreeMap<NodeId, (u16, ModuleKindTag)>,
    has_internal_audio_out: &BTreeSet<NodeId>,
    init_ctx: &ControlEvalCtx<'_>,
) -> Vec<(u16, f32)> {
    let mut out = Vec::new();
    for &nid in members {
        let Some(&(mid, tag)) = local_map.get(&nid) else {
            continue;
        };
        if matches!(
            tag,
            ModuleKindTag::Env | ModuleKindTag::Lfo | ModuleKindTag::Out
        ) {
            continue;
        }
        let ext_wires: Vec<_> = graph
            .wires()
            .values()
            .filter(|w| {
                !w.muted
                    && w.from == (nid, OutPort::Out)
                    && !members.contains(&w.to.0)
                    && w.to.1 == InPort::AudioIn
            })
            .collect();
        if !ext_wires.is_empty() {
            let amt = if ext_wires.len() == 1 {
                resolve_signal_wire_payload(graph, ext_wires[0], init_ctx).map_or(
                    1.0,
                    |(_, a, _, _)| {
                        scale_wire_to_cable_amount(ModuleKindTag::Out, RackInPort::In, a)
                    },
                )
            } else {
                1.0
            };
            out.push((mid, amt));
        }
    }
    if out.is_empty() {
        for &nid in members {
            let Some(&(mid, tag)) = local_map.get(&nid) else {
                continue;
            };
            if !matches!(
                tag,
                ModuleKindTag::Env | ModuleKindTag::Lfo | ModuleKindTag::Out
            ) && !has_internal_audio_out.contains(&nid)
            {
                out.push((mid, 1.0));
            }
        }
    }
    out
}

pub(crate) fn scale_wire_to_cable_amount(
    target_kind: ModuleKindTag,
    to_port: RackInPort,
    wire_amount: f32,
) -> f32 {
    let (lo, hi) = cable_amount_range(target_kind, to_port);
    (wire_amount * cable_default_amount(target_kind, to_port)).clamp(lo, hi)
}

pub(super) fn filter_modular_members(
    graph: &ProjectGraph,
    src: &BTreeSet<NodeId>,
) -> BTreeSet<NodeId> {
    src.iter()
        .copied()
        .filter(|&nid| graph.node(nid).is_some_and(|n| is_modular_body(&n.body)))
        .collect()
}

fn map_rack_in_port(port: InPort) -> Option<RackInPort> {
    match port {
        InPort::AudioIn => Some(RackInPort::In),
        InPort::Cv => Some(RackInPort::Cv),
        InPort::PitchCv => Some(RackInPort::PitchCv),
        InPort::FmIn => Some(RackInPort::FmIn),
        InPort::PwCv => Some(RackInPort::PwCv),
        InPort::TrigIn => Some(RackInPort::TrigIn),
        _ => None,
    }
}

pub(super) fn infer_zone_root_midi(
    graph: &ProjectGraph,
    members: &BTreeSet<NodeId>,
    ctx: &ControlEvalCtx<'_>,
) -> Option<u8> {
    for &nid in members {
        if let Some(node) = graph.node(nid) {
            if matches!(node.body, NodeBody::Sampler(_)) {
                if let NodeBody::Sampler(smp) = resolve_cloned_body(graph, node, ctx) {
                    return Some(smp.root_midi.min(127));
                }
            }
        }
    }
    None
}

pub(crate) fn resolve_cloned_body(
    graph: &ProjectGraph,
    node: &Node,
    ctx: &ControlEvalCtx<'_>,
) -> NodeBody {
    let mut body = node.body.clone();
    for spec in node.body.param_specs() {
        if let Some(norm) = resolve_target_norm(graph, ParamTarget::node(node.id, spec.id), ctx) {
            body.write_param_norm(spec.id, norm);
        }
    }
    body
}

fn body_to_module_kind(body: &NodeBody) -> Option<ModuleKind> {
    match body {
        NodeBody::Vco(m) => Some(ModuleKind::Vco(*m)),
        NodeBody::Sampler(m) => Some(ModuleKind::Sampler(m.clone())),
        NodeBody::Noise(m) => Some(ModuleKind::Noise(*m)),
        NodeBody::Env(m) => Some(ModuleKind::Env(*m)),
        NodeBody::Lfo(m) => Some(ModuleKind::Lfo(*m)),
        NodeBody::Filter(m) => Some(ModuleKind::Filter(*m)),
        NodeBody::Drive(m) => Some(ModuleKind::Drive(*m)),
        NodeBody::LoFi(m) => Some(ModuleKind::LoFi(*m)),
        NodeBody::Resonator(m) => Some(ModuleKind::Resonator(*m)),
        NodeBody::Vca(m) => Some(ModuleKind::Vca(*m)),
        _ => None,
    }
}

fn mute_module_kind(kind: &mut ModuleKind) {
    match kind {
        ModuleKind::Vco(m) => m.level = 0.0,
        ModuleKind::Sampler(m) => m.level = 0.0,
        ModuleKind::Noise(m) => m.level = 0.0,
        ModuleKind::Filter(m) => m.mix = 0.0,
        ModuleKind::Drive(m) => m.mix = 0.0,
        ModuleKind::LoFi(m) => m.mix = 0.0,
        ModuleKind::Resonator(m) => m.mix = 0.0,
        ModuleKind::Vca(_) | ModuleKind::Env(_) | ModuleKind::Lfo(_) | ModuleKind::Out(_) => {}
    }
}

pub(crate) fn count_audio(channels: &[Channel]) -> usize {
    channels
        .iter()
        .filter(|c| c.kind == ChannelKind::Audio)
        .count()
}

pub(crate) fn alloc_id(counter: &mut u64) -> u64 {
    let id = *counter;
    *counter += 1;
    id
}

pub(crate) fn sanitize_channel_name(raw: &str) -> String {
    sanitize_short_name(raw, 64, "Channel")
}

fn sanitize_short_name(raw: &str, cap: usize, fallback: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(cap)
        .collect();
    if clean.is_empty() {
        fallback.into()
    } else {
        clean
    }
}

fn sanitize_module_name(raw: &str, id: u16) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(26)
        .collect();
    if clean.is_empty() {
        format!("Mod{id}")
    } else {
        format!("{clean}_{id}")
    }
}
