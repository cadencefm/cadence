//! Rendered audio verification for pure `Events -> Bus.SidechainTrig` ducking
//! (`SIDECHAIN_ONLY_INST`), `Split` choke groups, and parallel `Limiter` PDC.

use super::*;
use cadence_core::graph::{
    BusSpec, CombineMode, EuclidSpec, EventRoute, GroupScope, InPort, NodeBody, NoteSpan,
    NotesSpec, OutPort, PitchSpec, Project, SplitSpec, WireCurve, WirePayload,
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
fn split_choke_silences_open_hat_when_closed_hat_fires() {
    let sr = 48_000_u32;
    let mut project = Project::new("Split Choke Audio");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    // Open Hat (MIDI 46): long 1.2s noise decay; Closed Hat (MIDI 42): short 20ms tick in choke_group 1.
    let split = project
        .graph
        .insert_node("Hat Split", NodeBody::Split(SplitSpec::default()))
        .expect("split");
    let kit_bus = project
        .graph
        .insert_node("Hat Bus", NodeBody::Bus(BusSpec::group()))
        .expect("hat bus");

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
            GroupScope::Visual,
            BTreeSet::from([split, kit_bus, oh_n, oh_e, oh_v, ch_n, ch_e, ch_v]),
        )
        .expect("hats visual group");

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
                (kit_bus, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("v->bus");
    }
    project
        .graph
        .connect_wire(
            (kit_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("bus->m");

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
            (split, InPort::Events),
            WirePayload::events_default(),
        )
        .expect("p->split");
    project
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (oh_e, InPort::Events),
            WirePayload::Events(EventRoute {
                choke_group: Some(1),
                ..EventRoute::single_pad(46)
            }),
        )
        .expect("split->oh");
    project
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (ch_e, InPort::Events),
            WirePayload::Events(EventRoute {
                choke_group: Some(1),
                ..EventRoute::single_pad(42)
            }),
        )
        .expect("split->ch");

    let plan = cadence_core::eval::compile_execution_plan(&project, sr).expect("compile kit");
    assert_eq!(
        plan.score.step_events(0).len(),
        1,
        "multi-zone Split kit pattern must emit exactly 1 ScoreEvent at step 0"
    );
    assert_eq!(
        plan.score.step_events(4).len(),
        1,
        "multi-zone Split kit pattern must emit exactly 1 ScoreEvent at step 4"
    );

    let (_, frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render kit");
    let spf = 6_000_usize;
    let rms_oh_ring = rms_slice(&frames, spf, 3 * spf);
    let rms_after_choke = rms_slice(&frames, 6 * spf, 8 * spf);
    assert!(
        rms_oh_ring > 0.03 && rms_after_choke < 1e-4,
        "CH in choke_group 1 at step 4 must choke OH tail by step 6 (oh_ring={rms_oh_ring:.5}, after_choke={rms_after_choke:.6})"
    );
}

#[test]
fn trig_only_per_hit_param_lock_resets_on_next_unlocked_strike_and_unblocks_modulation() {
    let sr = 48_000_u32;
    let mut project = Project::new("TrigOnly Non-Sticky Locks");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1; // 16 steps
    }

    let vco = project
        .graph
        .insert_node(
            "Mono VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.85,
                ..VcoModule::default()
            }),
        )
        .expect("vco");
    let env = project
        .graph
        .insert_node(
            "Mono Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 90.0,
                sustain: 0.85,
                release_ms: 40.0,
                ..EnvModule::default()
            }),
        )
        .expect("env");
    let vca = project
        .graph
        .insert_node("Mono VCA", NodeBody::Vca(VcaModule::default()))
        .expect("vca");

    project
        .graph
        .connect_wire(
            (vco, OutPort::Out),
            (vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("vco->vca");
    project
        .graph
        .connect_wire(
            (env, OutPort::Out),
            (vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .expect("env->vca");
    project
        .graph
        .connect_wire(
            (vca, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("vca->master");

    // `Prog` holds pitch `C3 = 48` on `Vco.PitchCv` across the whole bar (`PortMask::PitchOnly`).
    let prog = project
        .graph
        .insert_node(
            "Pitch Hold",
            NodeBody::Notes(NotesSpec {
                length_steps: 16,
                step_div: 4,
                events: vec![NoteSpan {
                    gate: 16.0,
                    velocity: 0.9,
                    ..NoteSpan::new(0, PitchSpec::Midi(48))
                }],
            }),
        )
        .expect("prog");

    // `Trig` fires `PortMask::TrigOnly` hits on `Env.TrigIn` at step 0 (unlocked warmup),
    // step 4 (locked to near-zero VCO level `norm = 0.02`), and step 8 (unlocked — must restore
    // and accept continuous Curve ModLane modulation!).
    let mut locked_hit = NoteSpan {
        gate: 2.0,
        velocity: 0.95,
        ..NoteSpan::new(4, PitchSpec::Trigger)
    };
    locked_hit.locks.push((
        cadence_core::graph::ParamTarget::node(vco, cadence_core::graph::ParamId(5)), // VCO Level
        0.02,
    ));
    let lfo = project
        .graph
        .insert_node(
            "Level Mod",
            NodeBody::Lfo(cadence_core::rack::LfoModule {
                sync: true,
                division_steps: 16.0,
                bipolar: false,
                ..cadence_core::rack::LfoModule::default()
            }),
        )
        .expect("lfo");
    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (lfo, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act lfo");
    project
        .graph
        .connect_wire(
            (lfo, OutPort::Out),
            (vco, InPort::Param(cadence_core::graph::ParamId(5))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.10,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .expect("lfo->vco level");
    let trig = project
        .graph
        .insert_node(
            "Trig Stream",
            NodeBody::Notes(NotesSpec {
                length_steps: 16,
                step_div: 4,
                events: vec![
                    NoteSpan {
                        gate: 2.0,
                        velocity: 0.95,
                        ..NoteSpan::new(0, PitchSpec::Trigger)
                    },
                    locked_hit,
                    NoteSpan {
                        gate: 2.0,
                        velocity: 0.95,
                        ..NoteSpan::new(8, PitchSpec::Trigger)
                    },
                ],
            }),
        )
        .expect("trig");

    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (prog, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act prog");
    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (trig, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act trig");
    project
        .graph
        .connect_wire(
            (prog, OutPort::Out),
            (vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .expect("prog->vco");
    project
        .graph
        .connect_wire(
            (trig, OutPort::Out),
            (env, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .expect("trig->env");

    let (_, frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render");
    let spf = 6_000_usize;
    let rms_step0 = rms_slice(&frames, 256, spf);
    let rms_step4_locked = rms_slice(&frames, 4 * spf + 256, 5 * spf);
    let rms_step8_unlocked = rms_slice(&frames, 8 * spf + 256, 9 * spf);

    assert!(
        rms_step0 > 0.15,
        "step 0 strike must be loud, got {rms_step0}"
    );
    assert!(
        rms_step4_locked < rms_step0 * 0.15,
        "step 4 TrigOnly ParamLock must attenuate VCO level (step0={rms_step0:.4}, step4={rms_step4_locked:.4})"
    );
    assert!(
        rms_step8_unlocked > rms_step0 * 0.80 && rms_step8_unlocked > rms_step4_locked * 6.0,
        "step 8 unlocked TrigOnly strike must clear prior ParamLock and restore full level (step4={rms_step4_locked:.4}, step8={rms_step8_unlocked:.4})"
    );
}
