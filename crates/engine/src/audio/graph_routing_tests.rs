//! Rendered audio verification for pure `Events -> Bus.SidechainTrig` ducking
//! (`SIDECHAIN_ONLY_INST`), `GroupScope::Kit` choke groups, and parallel `Limiter` PDC.

use super::*;
use cadence_core::graph::{
    BusSpec, CombineMode, EuclidSpec, GroupScope, InPort, KitZoneSpec, NodeBody, NoteSpan,
    NotesSpec, OutPort, PitchSpec, Project, WireCurve, WirePayload,
};
use cadence_core::mixer::LimiterPatch;
use cadence_core::music::EndRule;
use cadence_core::rack::{EnvModule, NoiseModule, VcaModule, VcoModule, Waveform};
use std::collections::BTreeSet;

fn rms_slice(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|&[l, r]| {
            let m = 0.5 * (f64::from(l) + f64::from(r));
            m * m
        })
        .sum();
    (energy / (slice.len() as f64)).sqrt()
}

#[test]
fn pure_sidechain_trig_ducks_continuous_drone_and_parallel_limiter_pdc_renders_cleanly() {
    let sr = 48_000_u32;
    let mut project = Project::new("Sidechain & Parallel PDC");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1; // 16 steps (6_000 frames/step)
    }

    // Continuous ungated drone VCO routed to `Pad Bus`, with parallel dry + `Limiter` branches -> `Master`.
    let drone = project
        .graph
        .insert_node(
            "Drone VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                level: 0.45,
                ..VcoModule::default()
            }),
        )
        .expect("drone");
    let pad_bus = project
        .graph
        .insert_node(
            "Pad Bus",
            NodeBody::Bus(BusSpec {
                duck_release_ms: 140.0,
                ..BusSpec::group()
            }),
        )
        .expect("pad bus");
    let lim = project
        .graph
        .insert_node("Par Limiter", NodeBody::Limiter(LimiterPatch::default()))
        .expect("limiter");

    project
        .graph
        .connect_wire(
            (drone, OutPort::Out),
            (pad_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("drone->bus");
    project
        .graph
        .connect_wire(
            (pad_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("bus->master");
    project
        .graph
        .connect_wire(
            (pad_bus, OutPort::Out),
            (lim, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("bus->lim");
    project
        .graph
        .connect_wire(
            (lim, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("lim->master");

    // Baseline render BEFORE sidechain ducking is wired: steady drone RMS across steps 0..8.
    let (_, dry_frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render dry");
    let spf = 6_000_usize;
    let dry_hit_rms = rms_slice(&dry_frames, 128, spf / 2);
    assert!(
        dry_hit_rms > 0.15,
        "expected steady drone output, got {dry_hit_rms}"
    );

    // Wire an instrument-less Euclidean trigger stream (`SIDECHAIN_ONLY_INST`) ONLY to `Pad Bus.SidechainTrig`!
    let ghost_kick = project
        .graph
        .insert_node(
            "Ghost Sidechain",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 2, // fires at step 0 and step 8
                steps: 16,
                pitch: PitchSpec::Trigger,
                velocity: 1.0,
                gate: 1.0,
                ..EuclidSpec::default()
            }),
        )
        .expect("ghost kick");
    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (ghost_kick, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act");
    project
        .graph
        .connect_wire(
            (ghost_kick, OutPort::Out),
            (pad_bus, InPort::SidechainTrig),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.90,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .expect("sc wire");

    let measure_rep = render_graph_project_measure(&project, Vec::new(), sr).expect("measure");
    assert_eq!(measure_rep.frames, 16 * (spf as u64));

    let (_, ducked_frames) =
        render_graph_project_f32(&project, Vec::new(), sr).expect("render ducked");
    let ducked_step8_dip = rms_slice(&ducked_frames, 8 * spf + 256, 8 * spf + 2_000);
    let recovered_step15 = rms_slice(&ducked_frames, 15 * spf, 16 * spf - 512);
    assert!(
        ducked_step8_dip < dry_hit_rms * 0.45 && recovered_step15 > ducked_step8_dip * 1.8,
        "SIDECHAIN_ONLY_INST trigger must dip Pad Bus at step 8 and recover by step 15 (dry={dry_hit_rms:.4}, dip={ducked_step8_dip:.4}, rec={recovered_step15:.4})"
    );
}

#[test]
fn kit_group_choke_silences_open_hat_when_closed_hat_fires() {
    let sr = 48_000_u32;
    let mut project = Project::new("Kit Choke Audio");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    // Open Hat (MIDI 46): long 1.2s noise decay; Closed Hat (MIDI 42): short 25ms tick in choke_group 1.
    let oh_n = project
        .graph
        .insert_node("OH Noise", NodeBody::Noise(NoiseModule::default()))
        .expect("oh n");
    let oh_e = project
        .graph
        .insert_node(
            "OH Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 1_200.0,
                sustain: 0.0,
                release_ms: 1_200.0,
                ..EnvModule::default()
            }),
        )
        .expect("oh e");
    let oh_v = project
        .graph
        .insert_node("OH VCA", NodeBody::Vca(VcaModule::default()))
        .expect("oh v");

    let ch_n = project
        .graph
        .insert_node("CH Noise", NodeBody::Noise(NoiseModule::default()))
        .expect("ch n");
    let ch_e = project
        .graph
        .insert_node(
            "CH Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 20.0,
                sustain: 0.0,
                release_ms: 20.0,
                ..EnvModule::default()
            }),
        )
        .expect("ch e");
    let ch_v = project
        .graph
        .insert_node("CH VCA", NodeBody::Vca(VcaModule::default()))
        .expect("ch v");

    project
        .graph
        .create_group(
            "Hats",
            GroupScope::Kit {
                zones: vec![
                    KitZoneSpec {
                        choke_group: Some(1),
                        ..KitZoneSpec::single_pad("OH", 46, BTreeSet::from([oh_n, oh_e, oh_v]))
                    },
                    KitZoneSpec {
                        choke_group: Some(1),
                        ..KitZoneSpec::single_pad("CH", 42, BTreeSet::from([ch_n, ch_e, ch_v]))
                    },
                ],
            },
            BTreeSet::from([oh_n, oh_e, oh_v, ch_n, ch_e, ch_v]),
        )
        .expect("kit");

    for (n, e, v) in [(oh_n, oh_e, oh_v), (ch_n, ch_e, ch_v)] {
        project
            .graph
            .connect_wire(
                (n, OutPort::Out),
                (v, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("n->v");
        project
            .graph
            .connect_wire(
                (e, OutPort::Out),
                (v, InPort::Cv),
                WirePayload::signal_default(),
            )
            .expect("e->v");
        project
            .graph
            .connect_wire(
                (v, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("v->m");
    }

    // OH hits at step 0; CH hits at step 4 (choking OH!). By step 6..8, both must have decayed to silence.
    let pat = project
        .graph
        .insert_node(
            "Hat Pat",
            NodeBody::Notes(NotesSpec {
                length_steps: 16,
                step_div: 4,
                events: vec![
                    NoteSpan {
                        gate: 1.0,
                        velocity: 0.9,
                        ..NoteSpan::new(0, PitchSpec::Midi(46))
                    },
                    NoteSpan {
                        gate: 1.0,
                        velocity: 0.9,
                        ..NoteSpan::new(4, PitchSpec::Midi(42))
                    },
                ],
            }),
        )
        .expect("pat");
    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (pat, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act");
    project
        .graph
        .connect_wire(
            (pat, OutPort::Out),
            (oh_e, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .expect("p->oh");
    project
        .graph
        .connect_wire(
            (pat, OutPort::Out),
            (ch_e, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .expect("p->ch");

    let (_, frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render kit");
    let spf = 6_000_usize;
    let rms_oh_ring = rms_slice(&frames, spf, 3 * spf);
    let rms_after_choke = rms_slice(&frames, 6 * spf, 8 * spf);
    assert!(
        rms_oh_ring > 0.03 && rms_after_choke < 1e-4,
        "CH in choke_group 1 at step 4 must choke OH tail by step 6 (oh_ring={rms_oh_ring:.5}, after_choke={rms_after_choke:.6})"
    );
}
