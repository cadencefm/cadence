//! Audition subgraph surgery, preview synth splicing, Master routing restoration,
//! and release-tail budget estimation for [`super::audition`].

use super::audition::AUDITION_REFERENCE_MIDI;
use super::compile_rigs::{is_modular_body, partition_continuous_rigs};
use crate::graph::{
    out_port_signal, GroupScope, InPort, NodeBody, NodeId, OutPort, Project, ProjectGraph,
    SectionDelta, SectionSpec, SignalKind, WireId, WirePayload,
};
use crate::music::EndRule;
use crate::rack::{EnvModule, FilterModule, VcaModule, VcoModule, Waveform};
use anyhow::Result;
use std::collections::BTreeSet;

pub(super) fn prepare_grouped_audio_audition(
    graph: &mut ProjectGraph,
    target: NodeId,
    grp: &crate::graph::Group,
    master_id: NodeId,
) -> Result<(u8, Vec<(NodeId, InPort)>)> {
    for &nid in &grp.members {
        if let Some(n) = graph.nodes.get_mut(&nid) {
            n.muted = false;
        }
    }
    unmute_and_ensure_master_path(graph, target, master_id)?;

    let mut ref_midi = AUDITION_REFERENCE_MIDI;
    if let Some(NodeBody::Sampler(s)) = graph.node(target).map(|n| &n.body) {
        ref_midi = s.root_midi;
    }

    let targets = pick_rig_event_ports(graph, &grp.members);
    Ok((ref_midi, targets))
}

pub(super) fn prepare_stream_or_rig_audition(
    graph: &mut ProjectGraph,
    target: NodeId,
    master_id: NodeId,
) -> Result<(u8, Vec<(NodeId, InPort)>)> {
    let Some(t_body) = graph.node(target).map(|n| n.body.clone()) else {
        return Ok((AUDITION_REFERENCE_MIDI, Vec::new()));
    };

    if !is_modular_body(&t_body) {
        unmute_and_ensure_master_path(graph, target, master_id)?;
        if matches!(t_body, NodeBody::AudioIn(_)) {
            return Ok((AUDITION_REFERENCE_MIDI, Vec::new()));
        }
        let feed_target = if target == master_id {
            master_id
        } else {
            target
        };
        let preview_vco = insert_default_preview_synth(graph, feed_target)?;
        return Ok((
            AUDITION_REFERENCE_MIDI,
            vec![(preview_vco, InPort::PitchCv)],
        ));
    }

    let mod_candidates: BTreeSet<NodeId> = graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            let in_poly = n
                .group
                .and_then(|g| graph.group(g))
                .is_some_and(|grp| matches!(grp.scope, GroupScope::Poly { .. }));
            (!in_poly && is_modular_body(&n.body)).then_some(nid)
        })
        .collect();
    let comps = partition_continuous_rigs(graph, &mod_candidates);
    let comp = comps
        .into_iter()
        .find(|c| c.contains(&target))
        .unwrap_or_else(|| BTreeSet::from([target]));

    for &nid in &comp {
        if let Some(n) = graph.nodes.get_mut(&nid) {
            n.muted = false;
        }
    }

    let ref_midi = match &t_body {
        NodeBody::Sampler(s) => s.root_midi,
        _ => comp
            .iter()
            .find_map(|&nid| match graph.node(nid).map(|n| &n.body) {
                Some(NodeBody::Sampler(s)) => Some(s.root_midi),
                _ => None,
            })
            .unwrap_or(AUDITION_REFERENCE_MIDI),
    };

    let has_source = comp.iter().any(|&nid| {
        graph.node(nid).is_some_and(|n| {
            matches!(
                n.body,
                NodeBody::Vco(_)
                    | NodeBody::Sampler(_)
                    | NodeBody::Noise(_)
                    | NodeBody::Resonator(_)
            )
        })
    });

    if !has_source {
        match t_body {
            NodeBody::Env(_) => {
                let vco = graph.insert_node("Aud VCO", NodeBody::Vco(VcoModule::default()))?;
                let vca = graph.insert_node("Aud VCA", NodeBody::Vca(VcaModule::default()))?;
                graph.connect_wire(
                    (vco, OutPort::Out),
                    (vca, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                graph.connect_wire(
                    (target, OutPort::Out),
                    (vca, InPort::Cv),
                    WirePayload::signal_default(),
                )?;
                graph.connect_wire(
                    (vca, OutPort::Out),
                    (master_id, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                return Ok((
                    ref_midi,
                    vec![(vco, InPort::PitchCv), (target, InPort::TrigIn)],
                ));
            }
            NodeBody::Lfo(_) => {
                let (vco, flt) = insert_preview_synth_with_filter(graph, master_id)?;
                graph.connect_wire(
                    (target, OutPort::Out),
                    (flt, InPort::Cv),
                    WirePayload::signal_default(),
                )?;
                return Ok((ref_midi, vec![(vco, InPort::PitchCv)]));
            }
            _ => {
                unmute_and_ensure_master_path(graph, target, master_id)?;
                let preview_vco = insert_default_preview_synth(graph, target)?;
                return Ok((ref_midi, vec![(preview_vco, InPort::PitchCv)]));
            }
        }
    }

    let has_env_or_decay = comp.iter().any(|&nid| {
        graph.node(nid).is_some_and(|n| {
            matches!(
                n.body,
                NodeBody::Env(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
            )
        })
    });
    let mut active_comp = comp;
    if !has_env_or_decay {
        let sink = find_rig_audio_sink(graph, &active_comp).unwrap_or(target);
        let downstream: Vec<(WireId, NodeId, InPort, WirePayload)> = graph
            .wires()
            .iter()
            .filter_map(|(&wid, w)| {
                (!w.muted && w.from == (sink, OutPort::Out) && !active_comp.contains(&w.to.0))
                    .then_some((wid, w.to.0, w.to.1, w.payload))
            })
            .collect();
        for (wid, _, _, _) in &downstream {
            graph.disconnect_wire(*wid);
        }
        let env_id = graph.insert_node(
            "Aud Env",
            NodeBody::Env(EnvModule {
                attack_ms: 4.0,
                decay_ms: 180.0,
                sustain: 0.80,
                release_ms: 240.0,
                ..EnvModule::default()
            }),
        )?;
        let vca_id = graph.insert_node("Aud VCA", NodeBody::Vca(VcaModule::default()))?;
        graph.connect_wire(
            (sink, OutPort::Out),
            (vca_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        graph.connect_wire(
            (env_id, OutPort::Out),
            (vca_id, InPort::Cv),
            WirePayload::signal_default(),
        )?;
        if downstream.is_empty() {
            graph.connect_wire(
                (vca_id, OutPort::Out),
                (master_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
        } else {
            for (_, dst, port, payload) in downstream {
                let _ = graph.connect_wire((vca_id, OutPort::Out), (dst, port), payload);
            }
        }
        active_comp.insert(env_id);
        active_comp.insert(vca_id);
        unmute_and_ensure_master_path(graph, vca_id, master_id)?;
    } else {
        let sink = find_rig_audio_sink(graph, &active_comp).unwrap_or(target);
        unmute_and_ensure_master_path(graph, sink, master_id)?;
    }

    let targets = pick_rig_event_ports(graph, &active_comp);
    Ok((ref_midi, targets))
}

fn pick_rig_event_ports(graph: &ProjectGraph, members: &BTreeSet<NodeId>) -> Vec<(NodeId, InPort)> {
    let mut out = Vec::new();
    for &nid in members {
        let Some(node) = graph.node(nid) else {
            continue;
        };
        if matches!(
            node.body,
            NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
        ) {
            out.push((nid, InPort::PitchCv));
        }
        if matches!(
            node.body,
            NodeBody::Env(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_)
        ) {
            let has_internal_trig = graph
                .wires()
                .values()
                .any(|w| !w.muted && members.contains(&w.from.0) && w.to == (nid, InPort::TrigIn));
            if !has_internal_trig {
                out.push((nid, InPort::TrigIn));
            }
        }
    }
    out
}

fn find_rig_audio_sink(graph: &ProjectGraph, members: &BTreeSet<NodeId>) -> Option<NodeId> {
    members
        .iter()
        .copied()
        .find(|&nid| {
            graph.wires().values().any(|w| {
                !w.muted
                    && w.from == (nid, OutPort::Out)
                    && !members.contains(&w.to.0)
                    && w.to.1 == InPort::AudioIn
            })
        })
        .or_else(|| {
            members.iter().copied().rev().find(|&nid| {
                let is_audio = graph
                    .node(nid)
                    .is_some_and(|n| !matches!(n.body, NodeBody::Env(_) | NodeBody::Lfo(_)));
                let feeds_internal = graph.wires().values().any(|w| {
                    !w.muted
                        && w.from == (nid, OutPort::Out)
                        && members.contains(&w.to.0)
                        && w.to.1 == InPort::AudioIn
                });
                is_audio && !feeds_internal
            })
        })
}

pub(super) fn insert_default_preview_synth(
    graph: &mut ProjectGraph,
    audio_sink: NodeId,
) -> Result<NodeId> {
    let (vco, _flt) = insert_preview_synth_with_filter(graph, audio_sink)?;
    Ok(vco)
}

pub(super) fn insert_preview_synth_with_filter(
    graph: &mut ProjectGraph,
    audio_sink: NodeId,
) -> Result<(NodeId, NodeId)> {
    let vco = graph.insert_node(
        "Preview VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.70,
            ..VcoModule::default()
        }),
    )?;
    let flt = graph.insert_node(
        "Preview Filter",
        NodeBody::Filter(FilterModule {
            cutoff_hz: 4_200.0,
            resonance: 0.15,
            ..FilterModule::default()
        }),
    )?;
    let env = graph.insert_node(
        "Preview Env",
        NodeBody::Env(EnvModule {
            attack_ms: 4.0,
            decay_ms: 200.0,
            sustain: 0.65,
            release_ms: 220.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = graph.insert_node("Preview VCA", NodeBody::Vca(VcaModule::default()))?;
    graph.create_group(
        "Preview Synth",
        GroupScope::poly_default(),
        BTreeSet::from([vco, flt, env, vca]),
    )?;
    graph.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    graph.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    graph.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    graph.connect_wire(
        (vca, OutPort::Out),
        (audio_sink, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    Ok((vco, flt))
}

pub(super) fn install_isolated_section(
    aud: &mut Project,
    resolved: Option<&crate::graph::ResolvedSection>,
    bars: u16,
    end_rule: EndRule,
) -> Result<NodeId> {
    aud.meta.end_rule = end_rule;
    let deltas = resolved
        .map(|r| {
            r.pins
                .iter()
                .map(|(&target, &norm)| SectionDelta::Pin { target, norm })
                .chain(
                    r.mute_overrides
                        .iter()
                        .map(|(&node, &muted)| SectionDelta::MuteOverride { node, muted }),
                )
                .chain(
                    r.phase_offsets
                        .iter()
                        .map(|(&node, &steps)| SectionDelta::PhaseOffset { node, steps }),
                )
                .chain(
                    r.transposes
                        .iter()
                        .map(|(&node, &semitones)| SectionDelta::Transpose { node, semitones }),
                )
                .collect()
        })
        .unwrap_or_default();
    let sec_spec = SectionSpec {
        bars: bars.max(1),
        bpm: resolved.map(|r| r.bpm),
        time_signature: resolved.map(|r| r.time_signature),
        scale: resolved.map(|r| r.scale.clone()),
        swing: resolved.map(|r| r.swing),
        capo: resolved.map(|r| r.capo),
        is_segno: false,
        is_coda: false,
        is_fine: false,
        base_section: None,
        deltas,
    };
    let sec_id = aud
        .graph
        .insert_node("Audition Section", NodeBody::Section(sec_spec))?;
    if let Some(h_src) = resolved.and_then(|r| r.harmony_source) {
        if aud.graph.node(h_src).is_some() {
            let _ = aud.graph.connect_wire(
                (h_src, OutPort::Out),
                (sec_id, InPort::HarmonyIn),
                WirePayload::signal_default(),
            );
        }
    }
    aud.start_section = sec_id;
    Ok(sec_id)
}

pub(super) fn activate_all_control_modulators(
    graph: &mut ProjectGraph,
    sec_id: NodeId,
) -> Result<()> {
    let mod_ids: Vec<NodeId> = graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            matches!(n.body, NodeBody::Curve(_) | NodeBody::Lfo(_)).then_some(nid)
        })
        .collect();
    for nid in mod_ids {
        let already = graph
            .wires()
            .values()
            .any(|w| w.from == (sec_id, OutPort::Activate) && w.to == (nid, InPort::ScoreActivate));
        if !already {
            let _ = graph.connect_wire(
                (sec_id, OutPort::Activate),
                (nid, InPort::ScoreActivate),
                WirePayload::Activate,
            );
        }
    }
    Ok(())
}

pub(super) fn unmute_and_ensure_master_path(
    graph: &mut ProjectGraph,
    start: NodeId,
    master_id: NodeId,
) -> Result<()> {
    if start == master_id {
        if let Some(m) = graph.nodes.get_mut(&master_id) {
            m.muted = false;
        }
        return Ok(());
    }
    let mut cur = start;
    if let Some(gid) = graph.node(cur).and_then(|n| n.group) {
        if let Some(grp) = graph.group(gid).cloned() {
            for &m in &grp.members {
                if let Some(n) = graph.nodes.get_mut(&m) {
                    n.muted = false;
                }
            }
            if let Some(sink) = find_rig_audio_sink(graph, &grp.members) {
                cur = sink;
            }
        }
    }

    let mut visited = BTreeSet::new();
    while cur != master_id && visited.insert(cur) {
        if let Some(n) = graph.nodes.get_mut(&cur) {
            n.muted = false;
        }
        let next = graph
            .wires()
            .values()
            .find(|w| !w.muted && w.from == (cur, OutPort::Out) && w.to.1 == InPort::AudioIn)
            .map(|w| w.to.0);
        match next {
            Some(nh) => cur = nh,
            None => {
                if graph
                    .node(cur)
                    .and_then(|n| out_port_signal(&n.body, OutPort::Out))
                    == Some(SignalKind::Audio)
                {
                    let _ = graph.connect_wire(
                        (cur, OutPort::Out),
                        (master_id, InPort::AudioIn),
                        WirePayload::signal_default(),
                    );
                }
                break;
            }
        }
    }
    if let Some(m) = graph.nodes.get_mut(&master_id) {
        m.muted = false;
    }
    Ok(())
}

pub(super) fn clear_all_solos(graph: &mut ProjectGraph) {
    for node in graph.nodes.values_mut() {
        node.solo = false;
    }
}

pub(super) fn strip_all_event_routes(graph: &mut ProjectGraph) {
    let ev_wires: Vec<WireId> = graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| {
            let is_ev = graph
                .node(w.from.0)
                .and_then(|n| out_port_signal(&n.body, w.from.1))
                == Some(SignalKind::Events);
            is_ev.then_some(wid)
        })
        .collect();
    for wid in ev_wires {
        graph.disconnect_wire(wid);
    }
}

pub(super) fn collect_event_audition_chain(
    graph: &mut ProjectGraph,
    target: NodeId,
) -> (BTreeSet<NodeId>, BTreeSet<NodeId>, Vec<(NodeId, InPort)>) {
    let mut upstream_feeders = BTreeSet::new();
    let mut up_stack = vec![target];
    while let Some(cur) = up_stack.pop() {
        let parents: Vec<NodeId> = graph
            .wires()
            .values()
            .filter(|w| {
                !w.muted
                    && w.to.0 == cur
                    && matches!(w.to.1, InPort::MainIn | InPort::SideIn | InPort::Events)
            })
            .map(|w| w.from.0)
            .collect();
        for p in parents {
            let is_ev = graph.node(p).is_some_and(|n| {
                matches!(
                    n.body,
                    NodeBody::Notes(_)
                        | NodeBody::Euclidean(_)
                        | NodeBody::Transform(_)
                        | NodeBody::Split(_)
                )
            });
            if is_ev && upstream_feeders.insert(p) {
                if let Some(n) = graph.nodes.get_mut(&p) {
                    n.muted = false;
                }
                up_stack.push(p);
            }
        }
    }

    let mut downstream_emitters = BTreeSet::from([target]);
    let mut downstream_sinks = Vec::new();
    let mut down_stack = vec![target];
    while let Some(cur) = down_stack.pop() {
        let edges: Vec<(NodeId, InPort)> = graph
            .wires()
            .values()
            .filter(|w| !w.muted && w.from == (cur, OutPort::Out))
            .map(|w| w.to)
            .collect();
        for (dst, port) in edges {
            if matches!(port, InPort::MainIn | InPort::SideIn | InPort::Events)
                && graph
                    .node(dst)
                    .is_some_and(|n| matches!(n.body, NodeBody::Transform(_) | NodeBody::Split(_)))
                && downstream_emitters.insert(dst)
            {
                if let Some(n) = graph.nodes.get_mut(&dst) {
                    n.muted = false;
                }
                down_stack.push(dst);
            } else if matches!(
                port,
                InPort::Events | InPort::PitchCv | InPort::TrigIn | InPort::Choke
            ) && !downstream_sinks.contains(&(dst, port))
            {
                downstream_sinks.push((dst, port));
            }
        }
    }

    (upstream_feeders, downstream_emitters, downstream_sinks)
}

pub(super) fn prune_non_audition_event_sinks(
    graph: &mut ProjectGraph,
    kept_emitters: &BTreeSet<NodeId>,
) {
    let to_drop: Vec<WireId> = graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| {
            let is_ev_sink = matches!(
                w.to.1,
                InPort::Events
                    | InPort::PitchCv
                    | InPort::TrigIn
                    | InPort::Choke
                    | InPort::SidechainTrig
            ) && graph
                .node(w.from.0)
                .and_then(|n| out_port_signal(&n.body, w.from.1))
                == Some(SignalKind::Events)
                && !graph
                    .node(w.to.0)
                    .is_some_and(|n| matches!(n.body, NodeBody::Split(_)));
            (is_ev_sink && !kept_emitters.contains(&w.from.0)).then_some(wid)
        })
        .collect();
    for wid in to_drop {
        graph.disconnect_wire(wid);
    }
}

pub(super) fn mute_unrelated_sources(
    graph: &mut ProjectGraph,
    target: NodeId,
    trig_targets: &[(NodeId, InPort)],
) {
    let mut keep = BTreeSet::from([target]);
    for &(nid, _) in trig_targets {
        keep.insert(nid);
        if let Some(gid) = graph.node(nid).and_then(|n| n.group) {
            if let Some(grp) = graph.group(gid) {
                keep.extend(grp.members.iter().copied());
            }
        }
    }
    let ungrouped_mod: BTreeSet<NodeId> = graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            let in_poly = n
                .group
                .and_then(|g| graph.group(g))
                .is_some_and(|grp| matches!(grp.scope, GroupScope::Poly { .. }));
            (!in_poly && is_modular_body(&n.body)).then_some(nid)
        })
        .collect();
    for comp in partition_continuous_rigs(graph, &ungrouped_mod) {
        if comp.iter().any(|nid| keep.contains(nid)) {
            for &nid in &comp {
                if let Some(n) = graph.nodes.get_mut(&nid) {
                    n.muted = false;
                }
            }
            keep.extend(comp);
        }
    }
    for (&nid, node) in &mut graph.nodes {
        if !keep.contains(&nid)
            && matches!(
                node.body,
                NodeBody::Vco(_) | NodeBody::Noise(_) | NodeBody::AudioIn(_)
            )
        {
            let feeds_kept = graph
                .wires
                .values()
                .any(|w| !w.muted && w.from.0 == nid && keep.contains(&w.to.0));
            if !feeds_kept {
                node.muted = true;
            }
        }
    }
}

pub(super) fn estimate_release_tail_ms(graph: &ProjectGraph, bpm: f64) -> f64 {
    let step_ms = crate::dsp::step_seconds_at_bpm(bpm) * 1_000.0;
    let mut max_ms = 500.0_f64;
    for node in graph.nodes().values() {
        if node.muted {
            continue;
        }
        let ms = match &node.body {
            NodeBody::Env(e) => f64::from(e.release_ms) + 80.0,
            NodeBody::Resonator(r) => f64::from(r.decay_ms) + 80.0,
            NodeBody::Reverb(r) => f64::from(r.decay_seconds) * 1_000.0,
            NodeBody::Delay(d) => {
                f64::from(d.steps) * step_ms * (1.0 + f64::from(d.feedback) * 4.0)
            }
            _ => 0.0,
        };
        max_ms = max_ms.max(ms);
    }
    max_ms.min(8_000.0)
}
