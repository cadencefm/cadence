//! TR-808 & TR-909 `NodeBody::Split` + `GroupKind::Kit` sub-graph orchestration and
//! `SubgraphPresetCatalog` loading.

mod synth_pads;
mod zone_ops;

pub(super) use zone_ops::{ensure_zone_filter_node, resolve_drum_zone_targets, DrumZoneHandles};

use super::calibration::{push_notice_once, rbs_808_tom_tune, write_node_native};
use super::controls::{
    Tr808SelectorSpec, TR808_SD_PAIR, TR808_SELECTOR_SPECS, TR808_ZONE_CONTROLS, TR909_SD_PAIR,
    TR909_ZONE_CONTROLS, VCA_PARAM_GAIN,
};
use crate::presets::SubgraphPresetCatalog;
use anyhow::Result;
use cadence_core::graph::{
    accepts_in_port, BusSpec, EventRoute, GroupId, GroupKind, GroupScope, InPort, NodeBody, NodeId,
    OutPort, ParamId, ProjectGraph, SafeTag, SplitSpec, SubgraphPreset, WireId, WirePayload,
};
use cadence_core::rack::drum_midi;
use std::collections::{BTreeMap, BTreeSet};
use synth_pads::build_synth_drum_pad;
use zone_ops::{
    apply_drum_controls_static, apply_zone_tune_static, collect_pad_component, inspect_zone_nodes,
    register_zone_member,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tr808SelectorMode {
    PrimaryOnly,
    AltOnly,
    Dynamic,
}

/// Instantiated TR-808 or TR-909 `NodeBody::Split` + `GroupKind::Kit` sub-graph.
#[derive(Clone, Debug)]
pub(super) struct KitSubgraphRig {
    pub group_id: GroupId,
    pub split_id: NodeId,
    pub bus_id: NodeId,
    pub zones_by_midi: BTreeMap<u8, DrumZoneHandles>,
}

impl KitSubgraphRig {
    pub(super) fn connect_audio_to(
        &self,
        graph: &mut ProjectGraph,
        dst: (NodeId, InPort),
    ) -> Result<()> {
        graph.connect_wire(
            (self.bus_id, OutPort::Out),
            dst,
            WirePayload::signal_default(),
        )?;
        Ok(())
    }
}

/// Connect `(events_src, OutPort::Out)` into the kit's [`NodeBody::Split`] `InPort::Events` port.
pub(super) fn wire_events_to_kit(
    graph: &mut ProjectGraph,
    events_src: NodeId,
    kit: &KitSubgraphRig,
) -> Result<()> {
    graph.connect_wire(
        (events_src, OutPort::Out),
        (kit.split_id, InPort::Events),
        WirePayload::events_default(),
    )?;
    Ok(())
}

fn try_insert_kit_preset(
    graph: &mut ProjectGraph,
    name: &str,
    preset: &SubgraphPreset,
) -> Option<KitSubgraphRig> {
    let has_split = preset
        .graph
        .nodes()
        .values()
        .any(|n| matches!(n.body, NodeBody::Split(_)));
    if !has_split {
        return None;
    }

    let ins = graph.insert_preset(preset).ok()?;
    let split_id = ins
        .node_map
        .values()
        .copied()
        .find(|&nid| matches!(graph.node(nid).map(|n| &n.body), Some(NodeBody::Split(_))))?;

    let bus_id = ins
        .exit_port
        .map(|(nid, _)| nid)
        .filter(|&nid| matches!(graph.node(nid).map(|n| &n.body), Some(NodeBody::Bus(_))))
        .or_else(|| {
            ins.node_map
                .values()
                .copied()
                .find(|&nid| matches!(graph.node(nid).map(|n| &n.body), Some(NodeBody::Bus(_))))
        })
        .or_else(|| {
            graph
                .insert_node(format!("{name} Bus"), NodeBody::Bus(BusSpec::group()))
                .ok()
        })?;

    let mut all_members: BTreeSet<NodeId> = ins.node_map.values().copied().collect();
    all_members.insert(bus_id);

    let group_id = ins
        .group_map
        .values()
        .copied()
        .find(|&gid| {
            graph
                .group(gid)
                .is_some_and(|g| g.members.contains(&split_id))
        })
        .or_else(|| ins.group_map.values().copied().next());

    let group_id = if let Some(gid) = group_id {
        if let Some(g) = graph.group_mut(gid) {
            g.name = name.into();
            g.scope = GroupScope::Visual;
            g.kind = GroupKind::Kit;
            g.folded = true;
            g.members.extend(all_members.iter().copied());
        }
        for &nid in &all_members {
            if let Some(n) = graph.node_mut(nid) {
                n.group = Some(gid);
            }
        }
        gid
    } else {
        let gid = graph
            .create_group(name, GroupScope::Visual, all_members)
            .ok()?;
        if let Some(g) = graph.group_mut(gid) {
            g.kind = GroupKind::Kit;
            g.folded = true;
        }
        gid
    };

    let mut out_wires: Vec<(WireId, NodeId, EventRoute)> = graph
        .wires()
        .values()
        .filter_map(|w| match w.payload {
            WirePayload::Events(route) if !w.muted && w.from == (split_id, OutPort::Out) => {
                Some((w.id, w.to.0, route))
            }
            _ => None,
        })
        .collect();
    out_wires.sort_by_key(|&(wid, _, route)| (route.low_midi, route.high_midi, wid.get()));

    // Group outgoing Split wires by connected pad component so multi-wire pads stay unified.
    struct PadSeed {
        midi: u8,
        label: String,
        comp: BTreeSet<NodeId>,
        split_wires: Vec<WireId>,
    }
    let mut seeds: Vec<PadSeed> = Vec::new();
    for (wid, target_nid, route) in out_wires {
        let comp = collect_pad_component(graph, target_nid);
        if comp.is_empty() {
            continue;
        }
        if let Some(existing) = seeds.iter_mut().find(|s| s.comp == comp) {
            existing.split_wires.push(wid);
            continue;
        }
        let midi = route.root_override.unwrap_or(route.low_midi).min(127);
        let label = graph
            .node(target_nid)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| format!("Pad {midi}"));
        seeds.push(PadSeed {
            midi,
            label,
            comp,
            split_wires: vec![wid],
        });
    }

    let mut zones_by_midi = BTreeMap::new();
    for seed in seeds {
        if matches!(seed.midi, drum_midi::CH | drum_midi::OH) {
            for &wid in &seed.split_wires {
                if let Some(w) = graph.wire_mut(wid) {
                    if let WirePayload::Events(route) = &mut w.payload {
                        if route.choke_group.is_none() {
                            route.choke_group = Some(1);
                        }
                    }
                }
            }
        }
        if let Ok(handles) = inspect_zone_nodes(
            graph,
            group_id,
            bus_id,
            seed.midi,
            &seed.label,
            seed.comp,
            seed.split_wires,
        ) {
            for &nid in &handles.nodes {
                register_zone_member(graph, group_id, nid);
            }
            zones_by_midi.insert(seed.midi, handles);
        }
    }

    Some(KitSubgraphRig {
        group_id,
        split_id,
        bus_id,
        zones_by_midi,
    })
}

fn build_synth_kit_subgraph(
    graph: &mut ProjectGraph,
    kit_name: &str,
    prefix: &str,
    pads: &[(u8, &str)],
    is_909: bool,
) -> Result<KitSubgraphRig> {
    let split_id = graph.insert_node(
        format!("{kit_name} Split"),
        NodeBody::Split(SplitSpec::default()),
    )?;
    let bus_id = graph.insert_node(format!("{kit_name} Bus"), NodeBody::Bus(BusSpec::group()))?;
    let mut members = BTreeSet::from([split_id, bus_id]);
    let mut zones_by_midi = BTreeMap::new();

    for &(midi, lbl) in pads {
        let h = build_synth_drum_pad(graph, prefix, lbl, midi, is_909, split_id, bus_id)?;
        members.extend(h.nodes.iter().copied());
        zones_by_midi.insert(midi, h);
    }

    let group_id = graph.create_group(kit_name, GroupScope::Visual, members)?;
    if let Some(g) = graph.group_mut(group_id) {
        g.kind = GroupKind::Kit;
        g.folded = true;
    }

    Ok(KitSubgraphRig {
        group_id,
        split_id,
        bus_id,
        zones_by_midi,
    })
}

fn pick_pad_entry_port(
    graph: &ProjectGraph,
    pad_nodes: &BTreeSet<NodeId>,
    hint: Option<(NodeId, InPort)>,
) -> Option<(NodeId, InPort)> {
    if let Some((nid, port)) = hint {
        if let Some(node) = graph.node(nid) {
            if accepts_in_port(&node.body, InPort::Events) {
                return Some((nid, InPort::Events));
            }
            return Some((nid, port));
        }
    }
    let priority = |body: &NodeBody| match body {
        NodeBody::Sampler(_) => Some(0u8),
        NodeBody::Env(_) => Some(1),
        NodeBody::Vco(_) => Some(2),
        NodeBody::Noise(_) => Some(3),
        NodeBody::Resonator(_) => Some(4),
        _ => None,
    };
    pad_nodes
        .iter()
        .filter_map(|&nid| {
            let p = priority(&graph.node(nid)?.body)?;
            Some((p, nid))
        })
        .min()
        .map(|(_, nid)| (nid, InPort::Events))
}

#[allow(clippy::too_many_arguments)]
fn insert_or_synth_808_alt_pad(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    split_id: NodeId,
    bus_id: NodeId,
    sel: Tr808SelectorSpec,
    target_midi: u8,
    catalog: &SubgraphPresetCatalog,
    notices: &mut Vec<String>,
) -> Result<DrumZoneHandles> {
    if let Some(entry) = catalog.find(sel.alt_preset_id) {
        if let Ok(ins) = graph.insert_preset(&entry.preset) {
            for &inner_gid in ins.group_map.values() {
                let _ = graph.unwrap_group(inner_gid);
            }
            let pad_nodes: BTreeSet<NodeId> = ins.node_map.values().copied().collect();
            for &nid in &pad_nodes {
                register_zone_member(graph, group_id, nid);
                if let Some(NodeBody::Sampler(smp)) = graph.node_mut(nid).map(|n| &mut n.body) {
                    smp.root_midi = target_midi;
                }
            }
            let mut split_wires = Vec::new();
            if let Some(dst) = pick_pad_entry_port(graph, &pad_nodes, ins.entry_port) {
                let wid = graph.connect_wire(
                    (split_id, OutPort::Out),
                    dst,
                    WirePayload::Events(EventRoute::single_pad(target_midi)),
                )?;
                split_wires.push(wid);
            }
            return inspect_zone_nodes(
                graph,
                group_id,
                bus_id,
                target_midi,
                sel.alt_label,
                pad_nodes,
                split_wires,
            );
        }
    }

    push_notice_once(
        notices,
        format!(
            "Preset '{}' missing; using synthesized {} pad",
            sel.alt_preset_id, sel.alt_label
        ),
    );
    let handles = build_synth_drum_pad(
        graph,
        "808",
        sel.alt_label,
        target_midi,
        false,
        split_id,
        bus_id,
    )?;
    for &nid in &handles.nodes {
        register_zone_member(graph, group_id, nid);
    }
    Ok(handles)
}

fn remove_kit_zone(graph: &mut ProjectGraph, rig: &mut KitSubgraphRig, midi: u8) -> Option<f32> {
    let removed = rig.zones_by_midi.remove(&midi)?;
    let prev_gain = graph.node(removed.out_vca_id).and_then(|n| match &n.body {
        NodeBody::Vca(v) => Some(v.gain),
        _ => None,
    });
    for nid in removed.nodes {
        let _ = graph.remove_node(nid);
    }
    prev_gain
}

fn pin_default_kit_macros(graph: &mut ProjectGraph, rig: &KitSubgraphRig) {
    if graph
        .group(rig.group_id)
        .is_some_and(|g| !g.macro_pins.is_empty())
    {
        return;
    }
    let candidates: [(SafeTag, &str, u8, ParamId); 4] = [
        (SafeTag::B, "BD Level", drum_midi::BD, VCA_PARAM_GAIN),
        (SafeTag::S, "SD Level", drum_midi::SD, VCA_PARAM_GAIN),
        (SafeTag::C, "CH Level", drum_midi::CH, VCA_PARAM_GAIN),
        (SafeTag::O, "OH Level", drum_midi::OH, VCA_PARAM_GAIN),
    ];
    for (tag, label, midi, pid) in candidates {
        if let Some(zone) = rig.zones_by_midi.get(&midi) {
            let _ = graph.pin_group_macro(rig.group_id, Some(tag), label, zone.out_vca_id, pid);
        }
    }
}

pub(super) fn build_tr808_subgraph(
    graph: &mut ProjectGraph,
    params: &[u8; 29],
    selector_modes: [Tr808SelectorMode; 5],
    catalog: &SubgraphPresetCatalog,
    notices: &mut Vec<String>,
) -> Result<KitSubgraphRig> {
    let preset_opt = catalog
        .find_by_category("Kit", "tr-808")
        .or_else(|| catalog.find("tr-808").filter(|e| e.is_kit()));

    let mut rig = if let Some(rig) =
        preset_opt.and_then(|e| try_insert_kit_preset(graph, "TR-808", &e.preset))
    {
        rig
    } else {
        push_notice_once(
            notices,
            "Preset 'tr-808' missing; using synthesized TR-808 Kit sub-graph".into(),
        );
        const PADS_808: [(u8, &str); 11] = [
            (drum_midi::BD, "BD"),
            (drum_midi::SD, "SD"),
            (drum_midi::LT, "LT"),
            (drum_midi::MT, "MT"),
            (drum_midi::HT, "HT"),
            (drum_midi::RS, "RS"),
            (drum_midi::CP, "CP"),
            (drum_midi::CB_OR_CR, "CB"),
            (drum_midi::CY_OR_RD, "CY"),
            (drum_midi::OH, "OH"),
            (drum_midi::CH, "CH"),
        ];
        build_synth_kit_subgraph(graph, "TR-808", "808", &PADS_808, false)?
    };

    for (sel_idx, sel) in TR808_SELECTOR_SPECS.into_iter().enumerate() {
        if selector_modes[sel_idx] == Tr808SelectorMode::PrimaryOnly
            && rig.zones_by_midi.contains_key(&sel.alt_midi)
        {
            let _ = remove_kit_zone(graph, &mut rig, sel.alt_midi);
        }
    }

    apply_drum_controls_static(graph, &mut rig, params, TR808_ZONE_CONTROLS, TR808_SD_PAIR);

    for (sel_idx, sel) in TR808_SELECTOR_SPECS.into_iter().enumerate() {
        let maybe_tune = sel
            .tune_ctrl
            .map(|c| rbs_808_tom_tune(params[usize::from(c)]));
        match selector_modes[sel_idx] {
            Tr808SelectorMode::PrimaryOnly => {}
            Tr808SelectorMode::AltOnly => {
                let prev_gain = remove_kit_zone(graph, &mut rig, sel.primary_midi).unwrap_or(0.60);
                let handles = if let Some(mut bundled) = rig.zones_by_midi.remove(&sel.alt_midi) {
                    bundled.midi = sel.primary_midi;
                    for &nid in &bundled.nodes {
                        if let Some(NodeBody::Sampler(s)) = graph.node_mut(nid).map(|n| &mut n.body)
                        {
                            s.root_midi = sel.primary_midi;
                        }
                    }
                    for &wid in &bundled.split_wires {
                        if let Some(w) = graph.wire_mut(wid) {
                            if let WirePayload::Events(route) = &mut w.payload {
                                route.low_midi = sel.primary_midi;
                                route.high_midi = sel.primary_midi;
                                if route.root_override.is_some() {
                                    route.root_override = Some(sel.primary_midi);
                                }
                            }
                        }
                    }
                    bundled
                } else {
                    insert_or_synth_808_alt_pad(
                        graph,
                        rig.group_id,
                        rig.split_id,
                        rig.bus_id,
                        sel,
                        sel.primary_midi,
                        catalog,
                        notices,
                    )?
                };
                if let Some(n) = graph.node_mut(handles.out_vca_id) {
                    write_node_native(&mut n.body, VCA_PARAM_GAIN, prev_gain);
                }
                if let Some(tune) = maybe_tune {
                    apply_zone_tune_static(graph, &handles, tune);
                }
                rig.zones_by_midi.insert(sel.primary_midi, handles);
            }
            Tr808SelectorMode::Dynamic => {
                let primary_gain = rig
                    .zones_by_midi
                    .get(&sel.primary_midi)
                    .and_then(|z| match &graph.node(z.out_vca_id)?.body {
                        NodeBody::Vca(v) => Some(v.gain),
                        _ => None,
                    })
                    .unwrap_or(0.60);
                if !rig.zones_by_midi.contains_key(&sel.alt_midi) {
                    let handles = insert_or_synth_808_alt_pad(
                        graph,
                        rig.group_id,
                        rig.split_id,
                        rig.bus_id,
                        sel,
                        sel.alt_midi,
                        catalog,
                        notices,
                    )?;
                    rig.zones_by_midi.insert(sel.alt_midi, handles);
                }
                if let Some(alt_h) = rig.zones_by_midi.get(&sel.alt_midi).cloned() {
                    if let Some(n) = graph.node_mut(alt_h.out_vca_id) {
                        write_node_native(&mut n.body, VCA_PARAM_GAIN, primary_gain);
                    }
                    if let Some(tune) = maybe_tune {
                        apply_zone_tune_static(graph, &alt_h, tune);
                    }
                }
            }
        }
    }

    pin_default_kit_macros(graph, &rig);
    Ok(rig)
}

pub(super) fn build_tr909_subgraph(
    graph: &mut ProjectGraph,
    params: &[u8; 30],
    catalog: &SubgraphPresetCatalog,
    notices: &mut Vec<String>,
) -> Result<KitSubgraphRig> {
    let preset_opt = catalog
        .find_by_category("Kit", "tr-909")
        .or_else(|| catalog.find("tr-909").filter(|e| e.is_kit()));

    let mut rig = if let Some(rig) =
        preset_opt.and_then(|e| try_insert_kit_preset(graph, "TR-909", &e.preset))
    {
        rig
    } else {
        push_notice_once(
            notices,
            "Preset 'tr-909' missing; using synthesized TR-909 Kit sub-graph".into(),
        );
        const PADS_909: [(u8, &str); 11] = [
            (drum_midi::BD, "BD"),
            (drum_midi::SD, "SD"),
            (drum_midi::LT, "LT"),
            (drum_midi::MT, "MT"),
            (drum_midi::HT, "HT"),
            (drum_midi::RS, "RS"),
            (drum_midi::CP, "CP"),
            (drum_midi::CB_OR_CR, "CR"),
            (drum_midi::CY_OR_RD, "RD"),
            (drum_midi::OH, "OH"),
            (drum_midi::CH, "CH"),
        ];
        build_synth_kit_subgraph(graph, "TR-909", "909", &PADS_909, true)?
    };

    apply_drum_controls_static(graph, &mut rig, params, TR909_ZONE_CONTROLS, TR909_SD_PAIR);
    pin_default_kit_macros(graph, &rig);
    Ok(rig)
}
