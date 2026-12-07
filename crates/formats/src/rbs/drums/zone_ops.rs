//! Drum kit zone inspection, on-demand `Filter`/`Env` splicing on sampled pads,
//! static knob calibration, and per-zone automation target resolution.

use super::super::calibration::{
    rbs_presence_cutoff_hz, rbs_sample_decay_ms, rbs_zone_vca_gain, write_node_native,
    RBS_SAMPLE_DECAY_SUSTAIN_THRESHOLD,
};
use super::super::controls::{
    DrumSdPairSpec, DrumZoneControlSpec, DrumZoneParamKind, ENV_PARAM_DECAY, FILTER_PARAM_CUTOFF,
    NOISE_PARAM_LEVEL, SAMPLER_PARAM_COARSE, VCA_PARAM_GAIN, VCO_PARAM_TUNE,
};
use super::synth_pads::oneshot_env;
use super::KitSubgraphRig;
use anyhow::Result;
use cadence_core::graph::{
    GroupId, InPort, NodeBody, NodeId, OutPort, ParamId, ProjectGraph, WireId, WirePayload,
};
use cadence_core::rack::{drum_midi, FilterMode, FilterModule, TriggerMode, VcaModule};
use std::collections::{BTreeSet, VecDeque};

/// True when `body` belongs to a per-pad modular voice chain inside a `Split` kit.
pub(super) fn is_modular_pad_body(body: &NodeBody) -> bool {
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

/// Collect the connected modular DSP component reachable from `start` without crossing `Split`/`Bus`.
pub(super) fn collect_pad_component(graph: &ProjectGraph, start: NodeId) -> BTreeSet<NodeId> {
    let mut comp = BTreeSet::new();
    if !graph
        .node(start)
        .is_some_and(|n| is_modular_pad_body(&n.body))
    {
        return comp;
    }
    let mut queue = VecDeque::from([start]);
    comp.insert(start);
    while let Some(cur) = queue.pop_front() {
        for w in graph.wires().values() {
            if w.muted
                || !matches!(
                    w.to.1,
                    InPort::AudioIn
                        | InPort::PitchCv
                        | InPort::TrigIn
                        | InPort::FmIn
                        | InPort::PwCv
                        | InPort::Cv
                )
            {
                continue;
            }
            if w.from.0 == cur
                && graph
                    .node(w.to.0)
                    .is_some_and(|n| is_modular_pad_body(&n.body))
                && comp.insert(w.to.0)
            {
                queue.push_back(w.to.0);
            } else if w.to.0 == cur
                && graph
                    .node(w.from.0)
                    .is_some_and(|n| is_modular_pad_body(&n.body))
                && comp.insert(w.from.0)
            {
                queue.push_back(w.from.0);
            }
        }
    }
    comp
}

/// Resolved module handles inside one pad of a `Split` + `GroupKind::Kit` drum machine.
#[derive(Clone, Debug)]
pub(in crate::rbs) struct DrumZoneHandles {
    pub midi: u8,
    pub is_sample: bool,
    pub nodes: BTreeSet<NodeId>,
    pub split_wires: Vec<WireId>,
    pub sampler_id: Option<NodeId>,
    pub vco_ids: Vec<NodeId>,
    pub base_vco_tunes: Vec<f32>,
    pub noise_id: Option<NodeId>,
    pub filter_id: Option<NodeId>,
    pub primary_env_id: Option<NodeId>,
    pub noise_env_id: Option<NodeId>,
    pub out_vca_id: NodeId,
}

pub(super) fn register_zone_member(graph: &mut ProjectGraph, group_id: GroupId, new_node: NodeId) {
    if let Some(n) = graph.node_mut(new_node) {
        n.group = Some(group_id);
    }
    if let Some(g) = graph.group_mut(group_id) {
        g.members.insert(new_node);
    }
}

pub(super) fn inspect_zone_nodes(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    bus_id: NodeId,
    midi: u8,
    label: &str,
    mut zone_nodes: BTreeSet<NodeId>,
    split_wires: Vec<WireId>,
) -> Result<DrumZoneHandles> {
    let mut sampler_id = None;
    let mut vco_ids = Vec::new();
    let mut base_vco_tunes = Vec::new();
    let mut noise_id = None;
    let mut filter_id = None;
    let mut vca_candidates = Vec::new();
    let mut env_candidates = Vec::new();

    for &nid in &zone_nodes {
        match graph.node(nid).map(|n| &n.body) {
            Some(NodeBody::Sampler(_)) if sampler_id.is_none() => sampler_id = Some(nid),
            Some(NodeBody::Vco(v)) => {
                vco_ids.push(nid);
                base_vco_tunes.push(v.tune_semitones);
            }
            Some(NodeBody::Noise(_)) if noise_id.is_none() => noise_id = Some(nid),
            Some(NodeBody::Filter(_)) if filter_id.is_none() => filter_id = Some(nid),
            Some(NodeBody::Vca(_)) => vca_candidates.push(nid),
            Some(NodeBody::Env(_)) => env_candidates.push(nid),
            _ => {}
        }
    }

    let terminal_vca = vca_candidates.iter().copied().find(|&vid| {
        !graph
            .wires()
            .values()
            .any(|w| w.from == (vid, OutPort::Out) && zone_nodes.contains(&w.to.0))
    });
    let out_vca_id = if let Some(vid) = terminal_vca {
        vid
    } else {
        let audio_leaf = zone_nodes.iter().copied().find(|&nid| {
            let is_audio = matches!(
                graph.node(nid).map(|n| &n.body),
                Some(
                    NodeBody::Sampler(_)
                        | NodeBody::Vco(_)
                        | NodeBody::Noise(_)
                        | NodeBody::Filter(_)
                        | NodeBody::Drive(_)
                        | NodeBody::Vca(_)
                )
            );
            is_audio
                && !graph
                    .wires()
                    .values()
                    .any(|w| w.from == (nid, OutPort::Out) && zone_nodes.contains(&w.to.0))
        });
        let vid = graph.insert_node(
            format!("{label} VCA"),
            NodeBody::Vca(VcaModule {
                gain: 0.65,
                bias: 0.0,
            }),
        )?;
        zone_nodes.insert(vid);
        register_zone_member(graph, group_id, vid);
        if let Some(src) = audio_leaf {
            let direct_bus_wire = graph.wires().iter().find_map(|(&wid, w)| {
                (w.from == (src, OutPort::Out) && w.to == (bus_id, InPort::AudioIn)).then_some(wid)
            });
            if let Some(wid) = direct_bus_wire {
                let _ = graph.disconnect_wire(wid);
            }
            graph.connect_wire(
                (src, OutPort::Out),
                (vid, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
        }
        vid
    };

    let connected_to_bus = graph
        .wires()
        .values()
        .any(|w| w.from == (out_vca_id, OutPort::Out) && w.to == (bus_id, InPort::AudioIn));
    if !connected_to_bus {
        graph.connect_wire(
            (out_vca_id, OutPort::Out),
            (bus_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }

    let primary_env_id = graph
        .wires()
        .values()
        .find_map(|w| {
            (w.to == (out_vca_id, InPort::Cv) && env_candidates.contains(&w.from.0))
                .then_some(w.from.0)
        })
        .or_else(|| env_candidates.first().copied());

    let noise_env_id = noise_id.and_then(|ns| {
        let ns_vca = graph.wires().values().find_map(|w| {
            (w.from == (ns, OutPort::Out)
                && w.to.1 == InPort::AudioIn
                && vca_candidates.contains(&w.to.0))
            .then_some(w.to.0)
        })?;
        graph.wires().values().find_map(|w| {
            (w.to == (ns_vca, InPort::Cv) && env_candidates.contains(&w.from.0)).then_some(w.from.0)
        })
    });

    Ok(DrumZoneHandles {
        midi,
        is_sample: sampler_id.is_some(),
        nodes: zone_nodes,
        split_wires,
        sampler_id,
        vco_ids,
        base_vco_tunes,
        noise_id,
        filter_id,
        primary_env_id,
        noise_env_id,
        out_vca_id,
    })
}

pub(in crate::rbs) fn ensure_zone_filter_node(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    zone: &mut DrumZoneHandles,
    label: &str,
) -> Option<NodeId> {
    if let Some(fid) = zone.filter_id {
        return Some(fid);
    }
    let incoming_wire = graph
        .wires()
        .iter()
        .find_map(|(&wid, w)| (w.to == (zone.out_vca_id, InPort::AudioIn)).then_some(wid))?;
    let (fid, _, _) = graph
        .splice_node(
            incoming_wire,
            format!("{label} Tone"),
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 20_000.0,
                resonance: 0.0,
                drive: 0.0,
                key_tracking: 0.0,
                vel_amount: 0.0,
                mix: 1.0,
                ..FilterModule::default()
            }),
        )
        .ok()?;
    zone.nodes.insert(fid);
    zone.filter_id = Some(fid);
    register_zone_member(graph, group_id, fid);
    Some(fid)
}

pub(in crate::rbs) fn ensure_zone_decay_env_node(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    zone: &mut DrumZoneHandles,
    label: &str,
) -> Option<NodeId> {
    if let Some(eid) = zone.primary_env_id {
        return Some(eid);
    }
    let eid = graph
        .insert_node(format!("{label} Decay Env"), oneshot_env(1000.0, 1))
        .ok()?;
    if graph
        .connect_wire(
            (eid, OutPort::Out),
            (zone.out_vca_id, InPort::Cv),
            WirePayload::signal_default(),
        )
        .is_err()
    {
        let _ = graph.remove_node(eid);
        return None;
    }
    zone.nodes.insert(eid);
    zone.primary_env_id = Some(eid);
    register_zone_member(graph, group_id, eid);
    Some(eid)
}

pub(super) fn apply_zone_tune_static(
    graph: &mut ProjectGraph,
    zone: &DrumZoneHandles,
    semitones: f32,
) {
    let st = if semitones.is_finite() {
        semitones.clamp(-24.0, 24.0)
    } else {
        0.0
    };
    if zone.is_sample {
        if let Some(smp_id) = zone.sampler_id {
            if let Some(NodeBody::Sampler(smp)) = graph.node_mut(smp_id).map(|n| &mut n.body) {
                let coarse = st.round();
                let fine = ((st - coarse) * 100.0).clamp(-100.0, 100.0);
                smp.coarse_semitones = (coarse as i16).clamp(-48, 48);
                smp.fine_cents = fine;
            }
        }
    } else {
        for (&vid, &base) in zone.vco_ids.iter().zip(&zone.base_vco_tunes) {
            if let Some(NodeBody::Vco(vco)) = graph.node_mut(vid).map(|n| &mut n.body) {
                vco.tune_semitones = (base + st).clamp(-48.0, 48.0);
            }
        }
    }
}

fn apply_zone_cutoff_static(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    zone: &mut DrumZoneHandles,
    label: &str,
    cutoff_hz: f32,
) {
    let hz = if cutoff_hz.is_finite() {
        cutoff_hz.clamp(30.0, 20_000.0)
    } else {
        20_000.0
    };
    let fid = if zone.is_sample {
        if hz >= 19_999.0 && zone.filter_id.is_none() {
            return;
        }
        ensure_zone_filter_node(graph, group_id, zone, label)
    } else {
        zone.filter_id
    };
    if let Some(id) = fid {
        if let Some(n) = graph.node_mut(id) {
            write_node_native(&mut n.body, FILTER_PARAM_CUTOFF, hz);
        }
    }
}

fn apply_zone_decay_static(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    zone: &mut DrumZoneHandles,
    label: &str,
    decay_ms: f32,
    decay_norm: f32,
    synth_scale: Option<f32>,
) {
    let ms = if decay_ms.is_finite() {
        decay_ms.clamp(15.0, 10_000.0)
    } else {
        250.0
    };
    if zone.is_sample {
        if decay_norm < RBS_SAMPLE_DECAY_SUSTAIN_THRESHOLD {
            if let Some(eid) = ensure_zone_decay_env_node(graph, group_id, zone, label) {
                if let Some(NodeBody::Env(env)) = graph.node_mut(eid).map(|n| &mut n.body) {
                    env.decay_ms = rbs_sample_decay_ms(ms);
                    env.sustain = 0.0;
                    env.trigger_mode = TriggerMode::OneShot;
                }
            }
        }
    } else {
        if let Some(ns_eid) = synth_scale.and(zone.noise_env_id) {
            if Some(ns_eid) != zone.primary_env_id {
                if let Some(n) = graph.node_mut(ns_eid) {
                    write_node_native(&mut n.body, ENV_PARAM_DECAY, ms);
                }
            }
        }
        if let Some(eid) = zone.primary_env_id {
            let scaled = match synth_scale {
                Some(sc) => (ms * sc).clamp(10.0, 10_000.0),
                None => ms,
            };
            if let Some(n) = graph.node_mut(eid) {
                write_node_native(&mut n.body, ENV_PARAM_DECAY, scaled);
            }
        }
    }
}

fn apply_zone_noise_or_presence_static(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    zone: &mut DrumZoneHandles,
    label: &str,
    synth_noise_lvl: f32,
    raw_ctrl: u8,
) {
    if zone.is_sample {
        let cap_hz = rbs_presence_cutoff_hz(raw_ctrl);
        if cap_hz >= 19_999.0 && zone.filter_id.is_none() {
            return;
        }
        if let Some(fid) = ensure_zone_filter_node(graph, group_id, zone, label) {
            if let Some(NodeBody::Filter(flt)) = graph.node_mut(fid).map(|n| &mut n.body) {
                flt.cutoff_hz = flt.cutoff_hz.min(cap_hz);
            }
        }
    } else if let Some(nid) = zone.noise_id {
        if let Some(n) = graph.node_mut(nid) {
            write_node_native(
                &mut n.body,
                NOISE_PARAM_LEVEL,
                synth_noise_lvl.clamp(0.0, 1.0),
            );
        }
    }
}

pub(super) fn apply_drum_controls_static(
    graph: &mut ProjectGraph,
    rig: &mut KitSubgraphRig,
    params: &[u8],
    controls: &[DrumZoneControlSpec],
    sd_pair: DrumSdPairSpec,
) {
    let gid = rig.group_id;
    for &spec in controls {
        let Some(zone) = rig.zones_by_midi.get_mut(&spec.midi) else {
            continue;
        };
        let raw = params.get(usize::from(spec.ctrl)).copied().unwrap_or(64);
        let is_sample = zone.is_sample;
        match spec.kind {
            DrumZoneParamKind::Gain { trim_db } => {
                let g = rbs_zone_vca_gain(raw, trim_db);
                if let Some(n) = graph.node_mut(zone.out_vca_id) {
                    write_node_native(&mut n.body, VCA_PARAM_GAIN, g);
                }
            }
            DrumZoneParamKind::Cutoff { curve } => {
                apply_zone_cutoff_static(graph, gid, zone, spec.label, curve(raw, is_sample));
            }
            DrumZoneParamKind::Decay { curve, synth_scale } => {
                let norm = f32::from(raw.min(127)) / 127.0;
                apply_zone_decay_static(
                    graph,
                    gid,
                    zone,
                    spec.label,
                    curve(raw),
                    norm,
                    synth_scale,
                );
            }
            DrumZoneParamKind::Tune { curve } => {
                apply_zone_tune_static(graph, zone, curve(raw));
            }
            DrumZoneParamKind::NoiseOrPresence { synth_noise } => {
                apply_zone_noise_or_presence_static(
                    graph,
                    gid,
                    zone,
                    spec.label,
                    synth_noise(raw),
                    raw,
                );
            }
        }
    }

    if let Some(sd) = rig.zones_by_midi.get_mut(&drum_midi::SD) {
        let tone_raw = params
            .get(usize::from(sd_pair.tone_ctrl))
            .copied()
            .unwrap_or(64);
        let snap_raw = params
            .get(usize::from(sd_pair.snappy_ctrl))
            .copied()
            .unwrap_or(64);
        let tone_t = f32::from(tone_raw.min(127)) / 127.0;
        let is_sample = sd.is_sample;
        if let Some(range) = sd_pair.static_tone_tune_range {
            apply_zone_tune_static(graph, sd, (tone_t - 0.5) * range);
        }
        apply_zone_cutoff_static(
            graph,
            gid,
            sd,
            "SD",
            (sd_pair.cutoff_fn)(tone_raw, is_sample),
        );
        if !is_sample {
            if let Some((base_ms, span_ms)) = sd_pair.static_synth_tone_decay {
                apply_zone_decay_static(
                    graph,
                    gid,
                    sd,
                    "SD",
                    base_ms + tone_t * span_ms,
                    tone_t,
                    None,
                );
            }
        }
        apply_zone_noise_or_presence_static(
            graph,
            gid,
            sd,
            "SD",
            (sd_pair.snappy_noise_fn)(snap_raw),
            snap_raw,
        );
    }
}

/// Resolve concrete automation target(s) on `zone` for a `DrumZoneControlSpec`.
pub(in crate::rbs) fn resolve_drum_zone_targets(
    graph: &mut ProjectGraph,
    group_id: GroupId,
    zone: &mut DrumZoneHandles,
    spec: DrumZoneControlSpec,
) -> Vec<(NodeId, ParamId)> {
    match spec.kind {
        DrumZoneParamKind::Gain { .. } => vec![(zone.out_vca_id, VCA_PARAM_GAIN)],
        DrumZoneParamKind::Cutoff { .. } => {
            let fid = if zone.is_sample {
                ensure_zone_filter_node(graph, group_id, zone, spec.label)
            } else {
                zone.filter_id
            };
            fid.into_iter()
                .map(|id| (id, FILTER_PARAM_CUTOFF))
                .collect()
        }
        DrumZoneParamKind::Decay { .. } => {
            let eid = if zone.is_sample {
                ensure_zone_decay_env_node(graph, group_id, zone, spec.label)
            } else {
                zone.primary_env_id
            };
            eid.into_iter().map(|id| (id, ENV_PARAM_DECAY)).collect()
        }
        DrumZoneParamKind::Tune { .. } => {
            if zone.is_sample {
                zone.sampler_id
                    .into_iter()
                    .map(|id| (id, SAMPLER_PARAM_COARSE))
                    .collect()
            } else {
                zone.vco_ids
                    .iter()
                    .map(|&id| (id, VCO_PARAM_TUNE))
                    .collect()
            }
        }
        DrumZoneParamKind::NoiseOrPresence { .. } => {
            if zone.is_sample {
                ensure_zone_filter_node(graph, group_id, zone, spec.label)
                    .into_iter()
                    .map(|id| (id, FILTER_PARAM_CUTOFF))
                    .collect()
            } else {
                zone.noise_id
                    .into_iter()
                    .map(|id| (id, NOISE_PARAM_LEVEL))
                    .collect()
            }
        }
    }
}
