//! TR-808 & TR-909 `GroupScope::Kit` sub-graph orchestration and `SubgraphPresetCatalog` loading.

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
    GroupId, GroupScope, InPort, KitZoneSpec, NodeBody, NodeId, OutPort, ParamId, ProjectGraph,
    SafeTag, SubgraphPreset, WirePayload,
};
use cadence_core::rack::drum_midi;
use std::collections::{BTreeMap, BTreeSet};
use synth_pads::build_synth_drum_pad;
use zone_ops::{apply_drum_controls_static, apply_zone_tune_static, inspect_zone_nodes};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tr808SelectorMode {
    PrimaryOnly,
    AltOnly,
    Dynamic,
}

/// Instantiated TR-808 or TR-909 `GroupScope::Kit` sub-graph.
#[derive(Clone, Debug)]
pub(super) struct KitSubgraphRig {
    pub group_id: GroupId,
    pub zones_by_midi: BTreeMap<u8, DrumZoneHandles>,
}

impl KitSubgraphRig {
    pub(super) fn entry_ports(&self) -> Vec<(NodeId, InPort)> {
        let mut ports = BTreeSet::new();
        for zone in self.zones_by_midi.values() {
            if let Some(smp) = zone.sampler_id {
                ports.insert((smp, InPort::PitchCv));
                ports.insert((smp, InPort::TrigIn));
            }
            for &nid in &zone.nodes {
                if Some(nid) != zone.sampler_id {
                    ports.insert((nid, InPort::TrigIn));
                }
            }
        }
        ports.into_iter().collect()
    }

    pub(super) fn connect_audio_to(
        &self,
        graph: &mut ProjectGraph,
        dst: (NodeId, InPort),
    ) -> Result<()> {
        for zone in self.zones_by_midi.values() {
            graph.connect_wire(
                (zone.out_vca_id, OutPort::Out),
                dst,
                WirePayload::signal_default(),
            )?;
        }
        Ok(())
    }
}

/// Connect `(events_src, OutPort::Out)` to all valid `PitchCv`/`TrigIn` ports of `kit`.
pub(super) fn wire_events_to_kit(
    graph: &mut ProjectGraph,
    events_src: NodeId,
    kit: &KitSubgraphRig,
) -> Result<()> {
    for (nid, port) in kit.entry_ports() {
        let accept = match graph.node(nid).map(|n| &n.body) {
            Some(NodeBody::Sampler(_)) => matches!(port, InPort::PitchCv | InPort::TrigIn),
            Some(NodeBody::Env(_)) => port == InPort::TrigIn,
            _ => false,
        };
        if accept {
            graph.connect_wire(
                (events_src, OutPort::Out),
                (nid, port),
                WirePayload::signal_default(),
            )?;
        }
    }
    Ok(())
}

fn try_insert_kit_preset(
    graph: &mut ProjectGraph,
    name: &str,
    preset: &SubgraphPreset,
) -> Option<(GroupId, BTreeMap<u8, DrumZoneHandles>)> {
    let has_kit = preset
        .graph
        .groups()
        .values()
        .any(|g| matches!(g.scope, GroupScope::Kit { .. }));
    if !has_kit {
        return None;
    }
    let ins = graph.insert_preset(preset).ok()?;
    let kit_gid = ins.group_map.values().copied().find(|&gid| {
        matches!(
            graph.group(gid).map(|g| &g.scope),
            Some(GroupScope::Kit { .. })
        )
    })?;

    let zone_snapshots: Vec<(u8, String, BTreeSet<NodeId>)> = match &graph.group(kit_gid)?.scope {
        GroupScope::Kit { zones } => zones
            .iter()
            .map(|z| (z.low_midi, z.name.clone(), z.nodes.clone()))
            .collect(),
        _ => return None,
    };

    if let Some(g) = graph.group_mut(kit_gid) {
        g.name = name.into();
        g.folded = true;
        if let GroupScope::Kit { zones } = &mut g.scope {
            for z in zones {
                if matches!(z.low_midi, drum_midi::CH | drum_midi::OH) && z.choke_group.is_none() {
                    z.choke_group = Some(1);
                }
            }
        }
    }

    let mut map = BTreeMap::new();
    for (midi, label, z_nodes) in zone_snapshots {
        if let Ok(handles) = inspect_zone_nodes(graph, kit_gid, midi, &label, z_nodes) {
            map.insert(midi, handles);
        }
    }
    Some((kit_gid, map))
}

fn insert_or_synth_808_alt_pad(
    graph: &mut ProjectGraph,
    group_id: GroupId,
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
                if let Some(n) = graph.node_mut(nid) {
                    n.group = Some(group_id);
                    if let NodeBody::Sampler(smp) = &mut n.body {
                        smp.root_midi = target_midi;
                    }
                }
            }
            let zone_spec = KitZoneSpec::single_pad(sel.alt_label, target_midi, pad_nodes.clone());
            if let Some(g) = graph.group_mut(group_id) {
                g.members.extend(pad_nodes.iter().copied());
                if let GroupScope::Kit { zones } = &mut g.scope {
                    zones.push(zone_spec);
                }
            }
            return inspect_zone_nodes(graph, group_id, target_midi, sel.alt_label, pad_nodes);
        }
    }

    push_notice_once(
        notices,
        format!(
            "Preset '{}' missing; using synthesized {} pad",
            sel.alt_preset_id, sel.alt_label
        ),
    );
    let (zone_spec, handles) =
        build_synth_drum_pad(graph, "808", sel.alt_label, target_midi, false)?;
    for &nid in &handles.nodes {
        if let Some(n) = graph.node_mut(nid) {
            n.group = Some(group_id);
        }
    }
    if let Some(g) = graph.group_mut(group_id) {
        g.members.extend(handles.nodes.iter().copied());
        if let GroupScope::Kit { zones } = &mut g.scope {
            zones.push(zone_spec);
        }
    }
    Ok(handles)
}

fn remove_kit_zone(graph: &mut ProjectGraph, rig: &mut KitSubgraphRig, midi: u8) -> Option<f32> {
    let removed = rig.zones_by_midi.remove(&midi)?;
    let prev_gain = graph.node(removed.out_vca_id).and_then(|n| match &n.body {
        NodeBody::Vca(v) => Some(v.gain),
        _ => None,
    });
    if let Some(g) = graph.group_mut(rig.group_id) {
        if let GroupScope::Kit { zones } = &mut g.scope {
            zones.retain(|z| !(z.low_midi == midi && z.high_midi == midi));
        }
    }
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

    let mut rig = if let Some((group_id, zones_by_midi)) =
        preset_opt.and_then(|e| try_insert_kit_preset(graph, "TR-808", &e.preset))
    {
        KitSubgraphRig {
            group_id,
            zones_by_midi,
        }
    } else {
        push_notice_once(
            notices,
            "Preset 'tr-808' missing; using synthesized TR-808 Kit sub-graph".into(),
        );
        let pads: [(u8, &str); 11] = [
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
        let mut zones = Vec::with_capacity(11);
        let mut members = BTreeSet::new();
        let mut zones_by_midi = BTreeMap::new();
        for (midi, lbl) in pads {
            let (z, h) = build_synth_drum_pad(graph, "808", lbl, midi, false)?;
            members.extend(h.nodes.iter().copied());
            zones.push(z);
            zones_by_midi.insert(midi, h);
        }
        let group_id = graph.create_group("TR-808", GroupScope::Kit { zones }, members)?;
        if let Some(g) = graph.group_mut(group_id) {
            g.folded = true;
        }
        KitSubgraphRig {
            group_id,
            zones_by_midi,
        }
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
                    if let Some(g) = graph.group_mut(rig.group_id) {
                        if let GroupScope::Kit { zones } = &mut g.scope {
                            if let Some(z) = zones.iter_mut().find(|z| z.low_midi == sel.alt_midi) {
                                z.name = sel.alt_label.into();
                                z.low_midi = sel.primary_midi;
                                z.high_midi = sel.primary_midi;
                                z.root_midi = sel.primary_midi;
                            }
                        }
                    }
                    bundled
                } else {
                    insert_or_synth_808_alt_pad(
                        graph,
                        rig.group_id,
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

    let mut rig = if let Some((group_id, zones_by_midi)) =
        preset_opt.and_then(|e| try_insert_kit_preset(graph, "TR-909", &e.preset))
    {
        KitSubgraphRig {
            group_id,
            zones_by_midi,
        }
    } else {
        push_notice_once(
            notices,
            "Preset 'tr-909' missing; using synthesized TR-909 Kit sub-graph".into(),
        );
        let pads: [(u8, &str); 11] = [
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
        let mut zones = Vec::with_capacity(11);
        let mut members = BTreeSet::new();
        let mut zones_by_midi = BTreeMap::new();
        for (midi, lbl) in pads {
            let (z, h) = build_synth_drum_pad(graph, "909", lbl, midi, true)?;
            members.extend(h.nodes.iter().copied());
            zones.push(z);
            zones_by_midi.insert(midi, h);
        }
        let group_id = graph.create_group("TR-909", GroupScope::Kit { zones }, members)?;
        if let Some(g) = graph.group_mut(group_id) {
            g.folded = true;
        }
        KitSubgraphRig {
            group_id,
            zones_by_midi,
        }
    };

    apply_drum_controls_static(graph, &mut rig, params, TR909_ZONE_CONTROLS, TR909_SD_PAIR);
    pin_default_kit_macros(graph, &rig);
    Ok(rig)
}
