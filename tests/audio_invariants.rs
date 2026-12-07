//! Release audio signal hygiene, sample determinism, offline/live ring parity,
//! mixed-meter & sub-step timing, master/limiter headroom, equal-power pan law,
//! `Split` 1:1 lowering/velocity/gain/choke, 1-wire `Events` & cross-port
//! `PitchCv`/`TrigIn`/`Choke` override, audition release tail, and portable
//! relative sample path invariants (`AGENTS.md` §4 Gate 6).

mod common;

use cadence::host::render_take_measure;
use cadence_app::{App, CoreHostIo};
use cadence_core::{
    assets::load_graph_samples,
    config::UserConfig,
    dsp::{db_to_lin, lin_to_db_f64},
    eval::{
        compile_audition_plan, compile_audition_score, compile_execution_plan,
        evaluate_events_window_with_provenance, resolve_kit_pad_labels, walk_score, EvalPitch,
        AUDITION_GATE_STEPS,
    },
    filter_patterns::FilterGrooveCatalog,
    graph::{
        load_project, save_project, ActivationSpec, BusRole, BusSpec, CombineMode, CurveClock,
        CurveDomain, CurvePoint, CurveSpec, EuclidSpec, EventRoute, GroupKind, GroupOutputStage,
        GroupScope, InPort, NodeBody, NoteSpan, NotesSpec, OutPort, ParamId, ParamKey, ParamTarget,
        PitchSpec, Project, ScoreEdge, ScoreTransition, SectionSpec, SegmentShape, SplitSpec,
        TransformOp, TransposeMode, VariationOverride, VariationSpec, WireCurve, WirePayload,
    },
    mixer::{
        ChannelKind, ChorusPatch, CompressorPatch, DelayMode, DelayPatch, EffectKind, LimiterPatch,
        ReverbPatch,
    },
    music::{EndRule, TimeSignature, TICKS_PER_STEP},
    rack::{
        drum_midi, EnvModule, FilterModule, PitchTracking, ResonatorModule, SamplerModule,
        TriggerMode, VcaModule, VcoModule, Waveform,
    },
    runtime::TransportIntent,
    sampler::SampleLibrary,
    take::{Take, TakeChange, TakeEvent, TakeHeader},
};
use cadence_engine::audio::{
    render_graph_project_f32, render_graph_project_measure, render_schedule_f32, AudioRuntime,
    RenderReport,
};
use common::{
    add_node, channel_rms, stereo_rms, wire_activate, wire_signal, write_decay_wav, write_sine_wav,
    zero_crossing_rate,
};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum TailExpectation {
    /// Seamless looping showcase whose final beat plays at full energy into bar 1.
    Looping,
    /// Song ends with an outro fade/ring that drops at least 6 dB below main peak.
    Decays,
}

struct HygieneExpectation {
    name: &'static str,
    tail: TailExpectation,
}

fn build_synthetic_showcase(sample_dir: &Path, end_rule: EndRule) -> (Project, SampleLibrary) {
    let kick_wav = sample_dir.join("synth-kick.wav");
    write_decay_wav(&kick_wav, 2, 24_000, 3_600, 72.0, 0.72);

    let mut project = Project::new("Synthetic Showcase");
    project.meta.bpm = 128.0;
    project.meta.end_rule = end_rule;
    let sec_a = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec_a).map(|n| &mut n.body) {
        s.bars = 2;
    }

    let sec_b = add_node(
        &mut project,
        "Outro",
        NodeBody::Section(SectionSpec {
            bars: 2,
            ..SectionSpec::default()
        }),
    );
    project
        .graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 0,
            }),
        )
        .unwrap();

    let vco = add_node(
        &mut project,
        "Lead VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.42,
            ..VcoModule::default()
        }),
    );
    let flt = add_node(
        &mut project,
        "Lead Filter",
        NodeBody::Filter(FilterModule {
            cutoff_hz: 1_900.0,
            resonance: 0.2,
            ..FilterModule::default()
        }),
    );
    let env = add_node(
        &mut project,
        "Lead Env",
        NodeBody::Env(EnvModule {
            attack_ms: 4.0,
            decay_ms: 160.0,
            sustain: 0.45,
            release_ms: 90.0,
            ..EnvModule::default()
        }),
    );
    let vca = add_node(
        &mut project,
        "Lead VCA",
        NodeBody::Vca(VcaModule::default()),
    );
    project
        .graph
        .create_group(
            "Lead Poly",
            GroupScope::poly_default(),
            BTreeSet::from([vco, flt, env, vca]),
        )
        .unwrap();

    let smp = add_node(
        &mut project,
        "Kick Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some("synth-kick.wav".into()),
            root_midi: drum_midi::BD,
            one_shot: true,
            level: 0.65,
            ..SamplerModule::default()
        }),
    );
    let reverb = add_node(
        &mut project,
        "Hall Reverb",
        NodeBody::Reverb(ReverbPatch {
            decay_seconds: 0.45,
            damping_hz: 5_500.0,
            ..ReverbPatch::default()
        }),
    );
    let lim = add_node(
        &mut project,
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            ..LimiterPatch::default()
        }),
    );

    let mk_note = |step: u16, gate: f32, midi: u8, velocity: f32| {
        NoteSpan::at_step(step, PitchSpec::Midi(midi))
            .with_gate_steps(gate)
            .with_velocity(velocity)
    };
    let notes = add_node(
        &mut project,
        "Lead Notes",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                mk_note(0, 3.0, 53, 0.85),
                mk_note(4, 3.0, 60, 0.80),
                mk_note(8, 3.0, 65, 0.85),
                mk_note(12, 2.0, 63, 0.78),
            ],
            ..NotesSpec::default()
        }),
    );
    let kicks = add_node(
        &mut project,
        "Four Kick",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: [0_u16, 4, 8, 12]
                .into_iter()
                .map(|s| mk_note(s, 1.0, drum_midi::BD, 0.88))
                .collect(),
            ..NotesSpec::default()
        }),
    );

    let outro_kick = add_node(
        &mut project,
        "Outro Kick",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![mk_note(0, 1.0, drum_midi::BD, 0.72)],
            ..NotesSpec::default()
        }),
    );

    wire_activate(&mut project, sec_a, notes);
    wire_activate(&mut project, sec_a, kicks);
    if end_rule == EndRule::Loop {
        wire_activate(&mut project, sec_b, kicks);
    } else {
        wire_activate(&mut project, sec_b, outro_kick);
    }

    wire_signal(&mut project, (vco, OutPort::Out), (flt, InPort::AudioIn));
    wire_signal(&mut project, (flt, OutPort::Out), (vca, InPort::AudioIn));
    wire_signal(&mut project, (env, OutPort::Out), (vca, InPort::Cv));
    wire_signal(&mut project, (vca, OutPort::Out), (reverb, InPort::AudioIn));
    wire_signal(&mut project, (reverb, OutPort::Out), (lim, InPort::AudioIn));
    wire_signal(&mut project, (smp, OutPort::Out), (lim, InPort::AudioIn));
    wire_signal(&mut project, (lim, OutPort::Out), (master, InPort::AudioIn));

    wire_signal(&mut project, (notes, OutPort::Out), (vco, InPort::PitchCv));
    wire_signal(&mut project, (notes, OutPort::Out), (env, InPort::TrigIn));
    wire_signal(&mut project, (kicks, OutPort::Out), (smp, InPort::PitchCv));
    wire_signal(&mut project, (kicks, OutPort::Out), (smp, InPort::TrigIn));
    wire_signal(
        &mut project,
        (outro_kick, OutPort::Out),
        (smp, InPort::PitchCv),
    );
    wire_signal(
        &mut project,
        (outro_kick, OutPort::Out),
        (smp, InPort::TrigIn),
    );

    let lib = SampleLibrary::from_roots(&[sample_dir.to_path_buf()], None);
    (project, lib)
}

fn measure_synthetic_take_window(sample_dir: &Path, sample_rate: u32) -> RenderReport {
    let (project, _) = build_synthetic_showcase(sample_dir, EndRule::Stop);
    let take = Take {
        header: TakeHeader::new(&project, 0),
        events: vec![TakeEvent {
            at: 16,
            label: "vamp off".into(),
            change: TakeChange::SetVamp { vamp: false },
        }],
        end_step: 48,
    };
    let cfg = UserConfig {
        sample_dirs: vec![sample_dir.to_string_lossy().into_owned()],
        ..UserConfig::default()
    };
    let app = App::from_project_with_config(project, cfg, Arc::new(CoreHostIo));
    render_take_measure(&take, 2, &app, sample_rate).expect("render synthetic take")
}

fn assert_signal_hygiene(expect: &HygieneExpectation, rep: &RenderReport) {
    let name = expect.name;
    assert!(rep.frames > 0, "{name}: rendered zero frames");

    for ch in 0..2 {
        assert!(
            rep.output.peak[ch].is_finite()
                && rep.output.rms[ch].is_finite()
                && rep.output.dc[ch].is_finite()
                && rep.tail.peak[ch].is_finite()
                && rep.tail.rms[ch].is_finite(),
            "{name}: non-finite signal statistics on ch {ch}: output={:?} tail={:?}",
            rep.output,
            rep.tail
        );
        assert!(
            rep.output.dc[ch].abs() < 0.005,
            "{name}: ch {ch} DC offset {:.6} exceeds 0.005",
            rep.output.dc[ch]
        );
        let rms_db = lin_to_db_f64(rep.output.rms[ch]);
        let peak_db = lin_to_db_f64(rep.output.peak[ch]);
        assert!(
            (-32.0..=-4.0).contains(&rms_db),
            "{name}: ch {ch} RMS {rms_db:.2} dBFS outside [-32.0, -4.0] dBFS"
        );
        assert!(
            (-18.0..=-0.05).contains(&peak_db),
            "{name}: ch {ch} peak {peak_db:.2} dBFS outside [-18.0, -0.05] dBFS"
        );
        assert!(
            rep.output.peak[ch] < 1.0,
            "{name}: ch {ch} peak {:.6} must remain strictly below 1.0",
            rep.output.peak[ch]
        );
    }

    assert_eq!(
        rep.output.full_scale_samples, 0,
        "{name}: full-scale clipping detected ({} samples)",
        rep.output.full_scale_samples
    );
    for ch in &rep.channels {
        assert!(
            !ch.clipped,
            "{name}: channel {:?} clipped or emitted non-finite samples (hot={}, in={:?}, out={:?})",
            ch.name,
            ch.hot,
            ch.input_peak_hold,
            ch.output_peak_hold
        );
    }

    let main_peak_db = lin_to_db_f64(rep.output.peak[0].max(rep.output.peak[1]));
    let tail_peak_db = lin_to_db_f64(rep.tail.peak[0].max(rep.tail.peak[1]));
    match expect.tail {
        TailExpectation::Looping => {}
        TailExpectation::Decays => {
            assert!(
                tail_peak_db <= main_peak_db - 4.0,
                "{name}: tail peak {tail_peak_db:.2} dBFS did not decay below main peak {main_peak_db:.2} dBFS"
            );
        }
    }
}

#[test]
fn synthetic_multi_section_graph_and_take_pass_signal_hygiene() {
    let dir = tempfile::tempdir().unwrap();
    let sr = if cfg!(debug_assertions) {
        24_000
    } else {
        48_000
    };

    let (loop_proj, mut loop_lib) = build_synthetic_showcase(dir.path(), EndRule::Loop);
    let loop_samples = load_graph_samples(&loop_proj, &mut loop_lib);
    loop_samples.ensure_ready().unwrap();
    let loop_rep = render_graph_project_measure(&loop_proj, loop_samples.bank, sr).unwrap();
    assert_signal_hygiene(
        &HygieneExpectation {
            name: "synthetic_loop_showcase",
            tail: TailExpectation::Looping,
        },
        &loop_rep,
    );

    let (stop_proj, mut stop_lib) = build_synthetic_showcase(dir.path(), EndRule::Stop);
    let stop_samples = load_graph_samples(&stop_proj, &mut stop_lib);
    stop_samples.ensure_ready().unwrap();
    let stop_rep = render_graph_project_measure(&stop_proj, stop_samples.bank, sr).unwrap();
    assert_signal_hygiene(
        &HygieneExpectation {
            name: "synthetic_decay_showcase",
            tail: TailExpectation::Decays,
        },
        &stop_rep,
    );

    let take_rep = measure_synthetic_take_window(dir.path(), sr);
    assert_signal_hygiene(
        &HygieneExpectation {
            name: "synthetic_take",
            tail: TailExpectation::Decays,
        },
        &take_rep,
    );
}

#[test]
fn same_host_render_is_sample_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let (project, mut lib) = build_synthetic_showcase(dir.path(), EndRule::Stop);
    let samples = load_graph_samples(&project, &mut lib);
    samples.ensure_ready().expect("synthetic samples ready");

    let sr = if cfg!(debug_assertions) {
        24_000
    } else {
        48_000
    };
    let (rep1, frames1) = render_graph_project_f32(&project, samples.bank.clone(), sr).unwrap();
    let (rep2, frames2) = render_graph_project_f32(&project, samples.bank.clone(), sr).unwrap();

    assert_eq!(frames1, frames2, "repeated renders must be bit-identical");
    assert_eq!(rep1, rep2, "repeated render reports must match identically");
    assert!(rep1.output.peak[0] > 0.05 && rep1.output.peak[1] > 0.05);

    // Sensitivity check: mutating an active note velocity produces distinct audio frames.
    let mut mutated = project.clone();
    let mut changed = false;
    for nid in mutated.graph.nodes().keys().copied().collect::<Vec<_>>() {
        if let Some(NodeBody::Notes(ns)) = mutated.graph.node_mut(nid).map(|n| &mut n.body) {
            if let Some(ev) = ns.events.first_mut() {
                ev.velocity = (ev.velocity * 0.5).max(0.05);
                changed = true;
                break;
            }
        }
    }
    assert!(
        changed,
        "synthetic showcase must contain at least one Notes event"
    );
    let (_, frames_mut) = render_graph_project_f32(&mutated, samples.bank, sr).unwrap();
    assert_ne!(
        frames1, frames_mut,
        "mutating an active note velocity must change rendered audio frames"
    );
}

#[test]
fn offline_compile_and_live_ring_window_have_exact_parity() {
    let dir = tempfile::tempdir().unwrap();
    let kick_wav = dir.path().join("parity-kick.wav");
    write_decay_wav(&kick_wav, 2, 48_000, 4_800, 70.0, 0.8);

    let mut project = Project::new("Offline Live Parity");
    project.meta.bpm = 128.0;
    project.meta.end_rule = EndRule::Loop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 2;
    }

    // Immediate non-zero phase on step 0 so exact frame-0 onset aligns cleanly with live tap ring.
    let vco = project
        .graph
        .insert_node(
            "Lead VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                phase_deg: 90.0,
                level: 0.75,
                ..VcoModule::default()
            }),
        )
        .unwrap();
    let flt = project
        .graph
        .insert_node(
            "Lead Filter",
            NodeBody::Filter(FilterModule {
                cutoff_hz: 2_800.0,
                resonance: 0.25,
                ..FilterModule::default()
            }),
        )
        .unwrap();
    let env = project
        .graph
        .insert_node(
            "Lead Env",
            NodeBody::Env(EnvModule {
                attack_ms: 0.1,
                decay_ms: 140.0,
                sustain: 0.65,
                release_ms: 80.0,
                ..EnvModule::default()
            }),
        )
        .unwrap();
    let vca = project
        .graph
        .insert_node("Lead VCA", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    project
        .graph
        .create_group(
            "Lead Poly",
            GroupScope::poly_default(),
            BTreeSet::from([vco, flt, env, vca]),
        )
        .unwrap();

    let smp = project
        .graph
        .insert_node(
            "Kick Sampler",
            NodeBody::Sampler(SamplerModule {
                path: Some("parity-kick.wav".into()),
                root_midi: drum_midi::BD,
                one_shot: true,
                level: 0.85,
                ..SamplerModule::default()
            }),
        )
        .unwrap();

    let chorus = project
        .graph
        .insert_node(
            "Stereo Chorus",
            NodeBody::Chorus(ChorusPatch {
                rate_hz: 1.1,
                depth: 0.45,
                width: 0.85,
                mix: 0.4,
            }),
        )
        .unwrap();
    let ret_bus = project
        .graph
        .insert_node(
            "Space Return",
            NodeBody::Bus(BusSpec {
                gain: 0.45,
                ..BusSpec::aux_return()
            }),
        )
        .unwrap();
    let delay = project
        .graph
        .insert_node(
            "Echo",
            NodeBody::Delay(DelayPatch {
                mode: DelayMode::PingPong,
                steps: 1.5,
                feedback: 0.35,
                mix: 0.5,
            }),
        )
        .unwrap();
    let reverb = project
        .graph
        .insert_node(
            "Room",
            NodeBody::Reverb(ReverbPatch {
                size: 0.45,
                decay_seconds: 0.8,
                mix: 0.5,
                ..ReverbPatch::default()
            }),
        )
        .unwrap();
    let limiter = project
        .graph
        .insert_node(
            "Master Limiter",
            NodeBody::Limiter(LimiterPatch {
                ceiling_db: -0.8,
                input_drive_db: 1.5,
                release_ms: 60.0,
                mix: 1.0,
            }),
        )
        .unwrap();

    for (from, to) in [
        ((vco, OutPort::Out), (flt, InPort::AudioIn)),
        ((flt, OutPort::Out), (vca, InPort::AudioIn)),
        ((env, OutPort::Out), (vca, InPort::Cv)),
        ((vca, OutPort::Out), (chorus, InPort::AudioIn)),
        ((chorus, OutPort::Out), (limiter, InPort::AudioIn)),
        ((smp, OutPort::Out), (limiter, InPort::AudioIn)),
        ((ret_bus, OutPort::Out), (delay, InPort::AudioIn)),
        ((delay, OutPort::Out), (reverb, InPort::AudioIn)),
        ((reverb, OutPort::Out), (limiter, InPort::AudioIn)),
        ((limiter, OutPort::Out), (master, InPort::AudioIn)),
    ] {
        project
            .graph
            .connect_wire(from, to, WirePayload::signal_default())
            .unwrap();
    }
    project
        .graph
        .connect_wire(
            (chorus, OutPort::Out),
            (ret_bus, InPort::AudioIn),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.3,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let notes = project
        .graph
        .insert_node(
            "Lead Notes",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(60))
                        .with_gate_steps(2.0)
                        .with_velocity(0.9),
                    NoteSpan::at_step(4, PitchSpec::Midi(64))
                        .with_gate_steps(2.0)
                        .with_velocity(0.82),
                    NoteSpan::at_step(8, PitchSpec::Midi(67))
                        .with_gate_steps(2.0)
                        .with_velocity(0.88),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let kicks = project
        .graph
        .insert_node(
            "Kicks",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 4,
                steps: 16,
                rotate: 0,
                pitch: PitchSpec::Midi(drum_midi::BD),
                velocity: 0.9,
                accent: 0.0,
                gate: 1.0,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    let curve = project
        .graph
        .insert_node(
            "Filter Sweep",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.2,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 16.0,
                        value: 0.85,
                        shape: SegmentShape::Linear,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();

    for ev in [notes, kicks, curve] {
        project
            .graph
            .connect_wire(
                (sec, OutPort::Activate),
                (ev, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
    }
    project
        .graph
        .connect_wire(
            (notes, OutPort::Out),
            (vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (notes, OutPort::Out),
            (env, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (kicks, OutPort::Out),
            (smp, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (curve, OutPort::Out),
            (flt, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.4,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let mut offline_lib = SampleLibrary::from_roots(&[dir.path().to_path_buf()], None);
    let offline_samples = load_graph_samples(&project, &mut offline_lib);
    offline_samples.ensure_ready().unwrap();

    let live_plan = compile_execution_plan(&project, 48_000).expect("compile live parity plan");
    let mut runtime =
        AudioRuntime::start_with_samples(live_plan.score, offline_samples.bank.clone(), true)
            .expect("start silent AudioRuntime");
    let sr = runtime.sample_rate();
    let tap = runtime.tap_handle();
    tap.start();
    assert!(runtime.transport(TransportIntent::Play { playing: true }));

    let target_active_frames = 12_000_usize;
    let mut captured: Vec<[f32; 2]> = Vec::new();
    let mut total_dropped = 0_u64;
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut onset_live = None;

    while Instant::now() < deadline {
        total_dropped += tap.drain(&mut captured);
        if onset_live.is_none() {
            onset_live = captured.iter().position(|f| f[0] != 0.0 || f[1] != 0.0);
        }
        if let Some(idx) = onset_live {
            if captured.len().saturating_sub(idx) >= target_active_frames {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    tap.stop();
    runtime.shutdown();

    assert_eq!(total_dropped, 0, "live tap ring must drop zero frames");
    let live_start = onset_live.expect("live runtime must emit non-zero audio after Play");
    assert!(
        captured.len() >= live_start + target_active_frames,
        "captured {} active frames, expected >= {target_active_frames}",
        captured.len().saturating_sub(live_start)
    );

    let (_, offline_frames) =
        render_graph_project_f32(&project, offline_samples.bank, sr).expect("offline render");
    let offline_start = offline_frames
        .iter()
        .position(|f| f[0] != 0.0 || f[1] != 0.0)
        .expect("offline render must emit non-zero audio");

    assert_eq!(
        &captured[live_start..live_start + target_active_frames],
        &offline_frames[offline_start..offline_start + target_active_frames],
        "offline render_graph_project_f32 and live AudioRuntime::start_graph tap window must match bit-for-bit"
    );
}

#[test]
fn mixed_meter_sections_and_sub_step_offsets_render_with_exact_timing() {
    let sr = 48_000_u32;
    let meter_4_4 = TimeSignature::new(4, 4).unwrap();
    let meter_5_4 = TimeSignature::new(5, 4).unwrap();
    let meter_7_8 = TimeSignature::new(7, 8).unwrap();

    let mut project = Project::new("Mixed Meter Timing");
    project.meta.bpm = 120.0; // 1 sixteenth step = 0.125 s = 6_000 frames at 48 kHz
    project.meta.time_signature = meter_4_4;
    project.meta.end_rule = EndRule::Stop;
    let sec_a = project.start_section;
    let master = project.graph.master_bus_id().expect("master");

    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec_a).map(|n| &mut n.body) {
        s.bars = 2; // 32 steps
    }
    let sec_b = project
        .graph
        .insert_node(
            "FiveFour",
            NodeBody::Section(SectionSpec {
                bars: 2, // 40 steps
                time_signature: Some(meter_5_4),
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let sec_c = project
        .graph
        .insert_node(
            "SevenEight",
            NodeBody::Section(SectionSpec {
                bars: 2, // 28 steps
                time_signature: Some(meter_7_8),
                ..SectionSpec::default()
            }),
        )
        .unwrap();

    // Connect A -> B with a 4-step anacrusis (`pickup_steps: 4`), and B -> C directly.
    project
        .graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 4,
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (sec_b, OutPort::Out),
            (sec_c, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 0,
            }),
        )
        .unwrap();

    // Crisp percussive synth click so transient frame positions can be measured to exact samples.
    let make_click_voice = |p: &mut Project, name: &str, freq_hz: f32| {
        let vco = p
            .graph
            .insert_node(
                format!("{name} VCO"),
                NodeBody::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    phase_deg: 90.0,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: freq_hz,
                    level: 0.9,
                    ..VcoModule::default()
                }),
            )
            .unwrap();
        let env = p
            .graph
            .insert_node(
                format!("{name} Env"),
                NodeBody::Env(EnvModule {
                    attack_ms: 0.1,
                    decay_ms: 18.0,
                    sustain: 0.0,
                    release_ms: 10.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            )
            .unwrap();
        let vca = p
            .graph
            .insert_node(format!("{name} VCA"), NodeBody::Vca(VcaModule::default()))
            .unwrap();
        p.graph
            .create_group(
                name,
                GroupScope::Poly {
                    voices: 2,
                    legato: false,
                    glide_ms: 0.0,
                },
                BTreeSet::from([vco, env, vca]),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (vco, OutPort::Out),
                (vca, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (env, OutPort::Out),
                (vca, InPort::Cv),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (vca, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        env
    };

    let env_a = make_click_voice(&mut project, "Meter4", 660.0);
    let env_b = make_click_voice(&mut project, "Pickup5", 880.0);
    let env_c = make_click_voice(&mut project, "Meter7", 1_320.0);

    // Section A (4/4):
    // - step 0 (`0` ticks): downbeat click
    // - step 4 + 60 ticks (`+0.25` step at 960 PPQ -> frame 4.25 * 6_000 = 25_500)
    // - step 8 (`ratchet = 3`, `dur_tick = 240` -> 3 sub-strikes at 8.0, 8.333, 8.667 steps)
    let notes_a = project
        .graph
        .insert_node(
            "Pat4",
            NodeBody::Notes(NotesSpec {
                length_bars: 2,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Trigger)
                        .with_gate_steps(0.5)
                        .with_velocity(0.9),
                    NoteSpan::new(
                        4 * TICKS_PER_STEP + (TICKS_PER_STEP / 4),
                        TICKS_PER_STEP / 2,
                        PitchSpec::Trigger,
                    )
                    .with_velocity(0.9),
                    NoteSpan {
                        ratchet: 3,
                        ..NoteSpan::at_step(8, PitchSpec::Trigger)
                            .with_gate_steps(1.0)
                            .with_velocity(0.9)
                    },
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    // Section B (5/4, 20 steps/bar, `pickup_steps = 4`): active from step 28 (`32 - 4`)!
    let notes_b = project
        .graph
        .insert_node(
            "Pat5",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Trigger)
                        .with_gate_steps(0.5)
                        .with_velocity(0.9),
                    NoteSpan::at_step(16, PitchSpec::Trigger)
                        .with_gate_steps(0.5)
                        .with_velocity(0.9),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    // Section C (7/8, 14 steps/bar): starts at step 72 (`32 + 40`), second bar at step 86!
    let notes_c = project
        .graph
        .insert_node(
            "Pat7",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Trigger)
                    .with_gate_steps(0.5)
                    .with_velocity(0.9)],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    for (sec, pat, env) in [
        (sec_a, notes_a, env_a),
        (sec_b, notes_b, env_b),
        (sec_c, notes_c, env_c),
    ] {
        project
            .graph
            .connect_wire(
                (sec, OutPort::Activate),
                (pat, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
        project
            .graph
            .connect_wire(
                (pat, OutPort::Out),
                (env, InPort::TrigIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    project.validate().expect("mixed-meter graph valid");
    let tl = walk_score(&project).expect("walk mixed-meter score");
    assert_eq!(tl.total_steps, 100, "32 (4/4) + 40 (5/4) + 28 (7/8) = 100");
    assert_eq!(tl.bar_map.total_bars(), 6);
    assert_eq!(tl.bar_map.bar_span(0).start_step, 0);
    assert_eq!(tl.bar_map.bar_span(2).start_step, 32);
    assert_eq!(tl.bar_map.bar_span(2).meter, meter_5_4);
    assert_eq!(tl.bar_map.bar_span(4).start_step, 72);
    assert_eq!(tl.bar_map.bar_span(4).meter, meter_7_8);
    assert_eq!(tl.spans[1].start_step, 32);
    assert_eq!(
        tl.spans[1].active_start_step, 28,
        "pickup_steps=4 must activate Section B 4 steps before bar 3"
    );

    let spf = 6_000_usize;
    assert_eq!(tl.bar_map.step_to_frame(4.25, sr), 25_500);
    assert_eq!(tl.bar_map.step_to_frame(28.0, sr), 28 * spf as u64);
    assert_eq!(tl.bar_map.step_to_frame(72.0, sr), 72 * spf as u64);
    assert_eq!(tl.bar_map.step_to_frame(86.0, sr), 86 * spf as u64);
    assert_eq!(tl.bar_map.total_frames(sr), 100 * spf as u64);

    let (rep, frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render");
    assert_eq!(rep.frames, 100 * spf as u64);
    assert_eq!(frames.len(), 100 * spf);

    // 1. Sub-step `micro = 25` (+0.25 step -> +1_500 frames): step 4.0..4.23 is silent while 4.25..4.35 spikes!
    assert!(
        stereo_rms(&frames, 4 * spf, 4 * spf + 1_450) < 1e-4,
        "before micro=+0.25 step offset must remain silent"
    );
    assert!(
        stereo_rms(&frames, 4 * spf + 1_500, 4 * spf + 2_100) > 0.1,
        "exact micro=+0.25 step frame (25_500) must fire transient"
    );

    // 2. Ratchet `count = 3` on step 8 (`6_000` frames -> sub-onsets at +0, +2_000, +4_000 frames):
    for sub in [0_usize, 2_000, 4_000] {
        let onset = 8 * spf + sub;
        assert!(
            stereo_rms(&frames, onset, onset + 400) > 0.1,
            "ratchet sub-hit at +{sub} frames must fire crisp impulse"
        );
    }

    // 3. Pickup anacrusis (`step 28` = `32 - 4`) AND 5/4 downbeat (`step 32`) AND 7/8 bars (`steps 72 & 86`):
    // In Section B (20-step pattern anchored at bar start 32), pickup window [28..32) plays pattern steps 16..20 -> hit on step 16 lands at step 28!
    assert!(
        stereo_rms(&frames, 28 * spf, 28 * spf + 500) > 0.1,
        "pickup_steps=4 anacrusis hit must land at exact song step 28"
    );
    assert!(
        stereo_rms(&frames, 32 * spf, 32 * spf + 500) > 0.1,
        "5/4 section bar 1 downbeat must land at exact song step 32"
    );
    assert!(
        stereo_rms(&frames, 72 * spf, 72 * spf + 500) > 0.1,
        "7/8 section bar 1 downbeat must land at exact song step 72"
    );
    assert!(
        stereo_rms(&frames, 86 * spf, 86 * spf + 500) > 0.1,
        "7/8 section bar 2 downbeat (72 + 14) must land at exact song step 86"
    );
}

#[test]
fn unity_master_and_limiter_ceiling_enforce_exact_dbfs_bounds() {
    let sr = 24_000_u32;
    let build_wall = |vco_level: f32, master_gain: f32, limiter: Option<LimiterPatch>| {
        let mut p = Project::new("Headroom Bounds");
        p.meta.bpm = 120.0;
        p.meta.end_rule = EndRule::Stop;
        let sec = p.start_section;
        let master = p.graph.master_bus_id().expect("master");
        if let Some(NodeBody::Section(s)) = p.graph.node_mut(sec).map(|n| &mut n.body) {
            s.bars = 1;
        }
        if let Some(NodeBody::Bus(b)) = p.graph.node_mut(master).map(|n| &mut n.body) {
            b.gain = master_gain;
        }

        let vco = p
            .graph
            .insert_node(
                "Sine",
                NodeBody::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: vco_level,
                    ..VcoModule::default()
                }),
            )
            .unwrap();
        let env = p
            .graph
            .insert_node(
                "Hold Env",
                NodeBody::Env(EnvModule {
                    attack_ms: 0.5,
                    decay_ms: 1.0,
                    sustain: 1.0,
                    release_ms: 10.0,
                    ..EnvModule::default()
                }),
            )
            .unwrap();
        let vca = p
            .graph
            .insert_node("VCA", NodeBody::Vca(VcaModule::default()))
            .unwrap();
        p.graph
            .create_group(
                "Wall",
                GroupScope::Poly {
                    voices: 1,
                    legato: true,
                    glide_ms: 0.0,
                },
                BTreeSet::from([vco, env, vca]),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (vco, OutPort::Out),
                (vca, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (env, OutPort::Out),
                (vca, InPort::Cv),
                WirePayload::signal_default(),
            )
            .unwrap();

        let sink = if let Some(lim) = limiter {
            let lid = p
                .graph
                .insert_node("Master Limiter", NodeBody::Limiter(lim))
                .unwrap();
            p.graph
                .connect_wire(
                    (lid, OutPort::Out),
                    (master, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            lid
        } else {
            master
        };
        p.graph
            .connect_wire(
                (vca, OutPort::Out),
                (sink, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();

        let notes = p
            .graph
            .insert_node(
                "Hold",
                NodeBody::Notes(NotesSpec {
                    length_bars: 1,
                    events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))
                        .with_gate_steps(16.0)
                        .with_velocity(1.0)],
                    ..NotesSpec::default()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (sec, OutPort::Activate),
                (notes, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (notes, OutPort::Out),
                (vco, InPort::PitchCv),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (notes, OutPort::Out),
                (env, InPort::TrigIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        p
    };

    // 1. Unity Master without Limiter: unclipped 32-bit float chain preserves exact -3 dB center pan * 0.5 level
    // and reports `!clipped`; boosting Master above full scale triggers `clipped == true` on Master.
    let unity_proj = build_wall(0.5, 1.0, None);
    let (rep_unity, _) = render_graph_project_f32(&unity_proj, Vec::new(), sr).unwrap();
    assert_eq!(rep_unity.output.full_scale_samples, 0);
    assert!(rep_unity.channels.iter().all(|c| !c.clipped));
    let expected_center_peak = 0.5 * std::f64::consts::FRAC_1_SQRT_2;
    assert!(
        (rep_unity.output.peak[0] - expected_center_peak).abs() < 0.015,
        "unity Master peak {:.4} must match equal-power center amplitude {:.4} without hidden saturation",
        rep_unity.output.peak[0],
        expected_center_peak
    );

    let hot_proj = build_wall(1.0, 2.0, None);
    let (rep_hot, _) = render_graph_project_f32(&hot_proj, Vec::new(), sr).unwrap();
    assert!(
        rep_hot.channels.iter().any(|c| c.clipped),
        "exceeding 0 dBFS post-Master (1.0 * 0.7071 * 2.0 = 1.414) without a Limiter must latch clipped=true"
    );

    // 2. Master Limiter at -3.0 dBFS with +15 dB drive lands tightly on ceiling with zero clips.
    let ceiling_db = -3.0_f32;
    let ceiling_lin = f64::from(db_to_lin(ceiling_db));
    let lim_proj = build_wall(
        1.0,
        1.0,
        Some(LimiterPatch {
            ceiling_db,
            input_drive_db: 15.0,
            release_ms: 50.0,
            mix: 1.0,
        }),
    );
    let (rep_lim, _) = render_graph_project_f32(&lim_proj, Vec::new(), sr).unwrap();
    assert_eq!(rep_lim.output.full_scale_samples, 0);
    assert!(rep_lim.channels.iter().all(|c| !c.clipped));
    let peak = rep_lim.output.peak[0].max(rep_lim.output.peak[1]);
    assert!(
        peak <= ceiling_lin + 0.002 && peak >= ceiling_lin - 0.02,
        "Master Limiter at -3 dBFS must land tightly on ceiling without hidden tanh loss: peak={peak:.4}, ceiling={ceiling_lin:.4}"
    );
}

#[test]
fn equal_power_pan_law_preserves_stereo_power_across_synth_and_sampler() {
    let sr = 24_000_u32;
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("pan_ref.wav");
    write_sine_wav(&wav_path, 1, sr, sr as usize, 220.0, 0.6);
    let proj_path = dir.path().join("project.json");

    let measure_pan = |use_sampler: bool, pan: f32| -> (f64, f64, f64) {
        let mut p = Project::new("Equal Power Pan");
        p.meta.bpm = 120.0;
        p.meta.end_rule = EndRule::Stop;
        let sec = p.start_section;
        let master = p.graph.master_bus_id().expect("master");
        if let Some(NodeBody::Section(s)) = p.graph.node_mut(sec).map(|n| &mut n.body) {
            s.bars = 1;
        }

        let bus = p
            .graph
            .insert_node(
                "Pan Bus",
                NodeBody::Bus(BusSpec {
                    gain: 1.0,
                    pan,
                    ..BusSpec::group()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (bus, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();

        let notes = p
            .graph
            .insert_node(
                "Hold",
                NodeBody::Notes(NotesSpec {
                    length_bars: 1,
                    events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))
                        .with_gate_steps(8.0)
                        .with_velocity(0.9)],
                    ..NotesSpec::default()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (sec, OutPort::Activate),
                (notes, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();

        if use_sampler {
            let smp = p
                .graph
                .insert_node(
                    "Sampler",
                    NodeBody::Sampler(SamplerModule {
                        path: Some("./pan_ref.wav".into()),
                        root_midi: 60,
                        one_shot: false,
                        level: 0.8,
                        ..SamplerModule::default()
                    }),
                )
                .unwrap();
            let env = p
                .graph
                .insert_node(
                    "Env",
                    NodeBody::Env(EnvModule {
                        attack_ms: 1.0,
                        decay_ms: 1.0,
                        sustain: 1.0,
                        ..EnvModule::default()
                    }),
                )
                .unwrap();
            let vca = p
                .graph
                .insert_node("VCA", NodeBody::Vca(VcaModule::default()))
                .unwrap();
            p.graph
                .create_group(
                    "Sampler Poly",
                    GroupScope::poly_default(),
                    BTreeSet::from([smp, env, vca]),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (smp, OutPort::Out),
                    (vca, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (env, OutPort::Out),
                    (vca, InPort::Cv),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (vca, OutPort::Out),
                    (bus, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (notes, OutPort::Out),
                    (smp, InPort::PitchCv),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (notes, OutPort::Out),
                    (env, InPort::TrigIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
        } else {
            let vco = p
                .graph
                .insert_node(
                    "VCO",
                    NodeBody::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        level: 0.7,
                        ..VcoModule::default()
                    }),
                )
                .unwrap();
            let env = p
                .graph
                .insert_node(
                    "Env",
                    NodeBody::Env(EnvModule {
                        attack_ms: 1.0,
                        decay_ms: 1.0,
                        sustain: 1.0,
                        ..EnvModule::default()
                    }),
                )
                .unwrap();
            let vca = p
                .graph
                .insert_node("VCA", NodeBody::Vca(VcaModule::default()))
                .unwrap();
            p.graph
                .create_group(
                    "Synth Poly",
                    GroupScope::poly_default(),
                    BTreeSet::from([vco, env, vca]),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (vco, OutPort::Out),
                    (vca, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (env, OutPort::Out),
                    (vca, InPort::Cv),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (vca, OutPort::Out),
                    (bus, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (notes, OutPort::Out),
                    (vco, InPort::PitchCv),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (notes, OutPort::Out),
                    (env, InPort::TrigIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
        }

        let mut lib = SampleLibrary::from_roots(&[], Some(&proj_path));
        let samples = load_graph_samples(&p, &mut lib);
        samples.ensure_ready().unwrap();
        let mut plan = compile_execution_plan(&p, sr).unwrap();
        // Voice `OutModule.pan` uses -3.01 dB constant-power `pan_mono_equal_power` (`L^2 + R^2 == 1.0`),
        // while `BusSpec.pan` uses unity-centered stereo balance (`[1.0, 1.0]` at center so nested buses
        // never double-attenuate by another -3 dB). Test constant-power voice pan across [-1, 1] with
        // centered unity Bus!
        for ch in &mut plan.score.mixer.channels {
            ch.strip.pan = 0.0;
        }
        for mod_slot in &mut plan.score.instruments[0].rack.zones[0].modules {
            if let cadence_core::rack::ModuleKind::Out(out_mod) = &mut mod_slot.kind {
                out_mod.pan = pan;
            }
        }
        let steps = plan.timeline.total_steps;
        let (_, frames) =
            render_schedule_f32(&[(0, &plan.score)], 0, steps, samples.bank, sr).unwrap();
        let l_rms = channel_rms(&frames, 0, 1_500, 18_000);
        let r_rms = channel_rms(&frames, 1, 1_500, 18_000);
        (l_rms * l_rms + r_rms * r_rms, l_rms, r_rms)
    };

    for (label, use_sampler) in [("Poly Synth", false), ("Sampler", true)] {
        let (center_power, center_l, center_r) = measure_pan(use_sampler, 0.0);
        let (left_power, hard_left_l, hard_left_r) = measure_pan(use_sampler, -1.0);
        assert!(
            hard_left_r < 1e-6,
            "{label}: hard-left pan must silence right channel (got {hard_left_r})"
        );
        let center_atten_db = lin_to_db_f64(center_l / hard_left_l);
        assert!(
            (center_atten_db - (-3.0103)).abs() < 0.15
                && (center_l - center_r).abs() < 1e-5,
            "{label}: center pan must attenuate L/R by -3.01 dB equally (got {center_atten_db:+.3} dB)"
        );
        let left_diff_db = lin_to_db_f64((left_power / center_power).sqrt());
        assert!(
            left_diff_db.abs() < 0.15,
            "{label}: pan=-1.0 power drifted {left_diff_db:+.3} dB from center"
        );
        for pan in [-0.5_f32, 0.5, 1.0] {
            let (pw, _, _) = measure_pan(use_sampler, pan);
            let diff_db = lin_to_db_f64((pw / center_power).sqrt());
            assert!(
                diff_db.abs() < 0.15,
                "{label}: pan={pan} stereo power drifted {diff_db:+.3} dB from center"
            );
        }
    }
}

#[test]
fn split_velocity_gain_and_choke_invariants() {
    let sr = 24_000_u32;
    let mut project = Project::new("Split Velocity & Choke");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    let split = project
        .graph
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kit_bus = project
        .graph
        .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    project
        .graph
        .connect_wire(
            (kit_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let make_zone_nodes =
        |p: &mut Project, name: &str, freq_hz: f32, vca_gain: f32, decay_ms: f32, sustain: f32| {
            let vco = p
                .graph
                .insert_node(
                    format!("{name} VCO"),
                    NodeBody::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: freq_hz,
                        level: 0.5,
                        ..VcoModule::default()
                    }),
                )
                .unwrap();
            let env = p
                .graph
                .insert_node(
                    format!("{name} Env"),
                    NodeBody::Env(EnvModule {
                        attack_ms: 0.5,
                        decay_ms,
                        sustain,
                        release_ms: 8.0,
                        ..EnvModule::default()
                    }),
                )
                .unwrap();
            let vca = p
                .graph
                .insert_node(
                    format!("{name} VCA"),
                    NodeBody::Vca(VcaModule {
                        gain: vca_gain,
                        bias: 0.0,
                    }),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (vco, OutPort::Out),
                    (vca, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (env, OutPort::Out),
                    (vca, InPort::Cv),
                    WirePayload::signal_default(),
                )
                .unwrap();
            p.graph
                .connect_wire(
                    (vca, OutPort::Out),
                    (kit_bus, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            (vco, env, vca)
        };

    // Velocity split on MIDI 36:
    // - Soft [0.0, 0.5): 220 Hz, VCA gain 0.4
    // - Hard [0.5, 1.0]: 880 Hz, VCA gain 0.8 (+6.02 dB), choke_group = Some(1)
    // Choker on MIDI 42: 1760 Hz, 4 ms decay, sustain = 0.0, choke_group = Some(1)
    let (s_vco, s_env, s_vca) = make_zone_nodes(&mut project, "Soft", 220.0, 0.4, 20.0, 0.9);
    let (h_vco, h_env, h_vca) = make_zone_nodes(&mut project, "Hard", 880.0, 0.8, 20.0, 0.9);
    let (c_vco, c_env, c_vca) = make_zone_nodes(&mut project, "Choke", 1_760.0, 0.4, 4.0, 0.0);

    project
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (s_env, InPort::Events),
            WirePayload::Events(EventRoute {
                low_vel: 0.0,
                high_vel: 0.5,
                ..EventRoute::single_pad(36)
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (h_env, InPort::Events),
            WirePayload::Events(EventRoute {
                low_vel: 0.5,
                high_vel: 1.0,
                choke_group: Some(1),
                ..EventRoute::single_pad(36)
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (c_env, InPort::Events),
            WirePayload::Events(EventRoute {
                choke_group: Some(1),
                ..EventRoute::single_pad(42)
            }),
        )
        .unwrap();

    let all_members = BTreeSet::from([
        split, kit_bus, s_vco, s_env, s_vca, h_vco, h_env, h_vca, c_vco, c_env, c_vca,
    ]);
    project
        .graph
        .create_group("Split Kit", GroupScope::Visual, all_members)
        .unwrap();

    // 1. Velocity split boundary & +6 dB zone gain:
    // Step 0 hits MIDI 36 at vel=0.5 (boundary -> strictly Hard 880 Hz);
    // Step 4 hits MIDI 36 at vel=0.49 (just below boundary -> strictly Soft 220 Hz).
    // (Equal velocity ~0.5 vs 0.49 isolates the 2x (+6.02 dB) zone VCA gain difference.)
    let pat = project
        .graph
        .insert_node(
            "Split Hits",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(36))
                        .with_gate_steps(3.0)
                        .with_velocity(0.5),
                    NoteSpan::at_step(4, PitchSpec::Midi(36))
                        .with_gate_steps(3.0)
                        .with_velocity(0.49),
                    // Step 8 triggers sustaining Hard (gate 7 steps), choked at step 9 by MIDI 42!
                    NoteSpan::at_step(8, PitchSpec::Midi(36))
                        .with_gate_steps(7.0)
                        .with_velocity(0.85),
                    NoteSpan::at_step(9, PitchSpec::Midi(42))
                        .with_gate_steps(0.25)
                        .with_velocity(0.85),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (pat, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (pat, OutPort::Out),
            (split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();

    let (_, frames) = render_graph_project_f32(&project, Vec::new(), sr).unwrap();
    let spf = 3_000_usize; // 24 kHz at 120 BPM = 3_000 frames/step

    let zcr_hard = zero_crossing_rate(&frames, 500, 2 * spf);
    let zcr_soft = zero_crossing_rate(&frames, 4 * spf + 500, 6 * spf);
    assert!(
        zcr_hard > zcr_soft * 3.5,
        "velocity==0.5 must trigger strictly 880 Hz Hard zone without 220 Hz Soft bleed (zcr_hard={zcr_hard:.4}, zcr_soft={zcr_soft:.4})"
    );

    let rms_hard = stereo_rms(&frames, 500, 2 * spf);
    let rms_soft = stereo_rms(&frames, 4 * spf + 500, 6 * spf);
    let gain_diff_db = lin_to_db_f64(rms_hard / rms_soft);
    assert!(
        (gain_diff_db - 6.02).abs() < 0.45,
        "2x zone VCA gain must produce ~+6.02 dB difference (got {gain_diff_db:+.2} dB)"
    );

    // 2. Choke group silencing: sustaining Hard triggered at step 8 is choked at step 9; by step 11 it must be silent.
    let pre_choke_rms = stereo_rms(&frames, 8 * spf + 400, 9 * spf - 100);
    let post_choke_rms = stereo_rms(&frames, 11 * spf, 14 * spf);
    assert!(pre_choke_rms > 0.08, "Hard zone must sound during step 8");
    assert!(
        post_choke_rms < 1e-3,
        "choke_group=1 hit at step 9 must silence sustaining Hard zone by step 11 (got {post_choke_rms:.6})"
    );
}

#[test]
fn cross_port_pitch_and_trig_and_audition_release_tail_invariants() {
    let sr = 48_000_u32;

    // Part 1: Cross-port `PitchCv` x `TrigIn` modal `Resonator` independence.
    let mut modal = Project::new("Cross-Port Modal");
    modal.meta.bpm = 120.0;
    modal.meta.end_rule = EndRule::Stop;
    let sec = modal.start_section;
    let master = modal.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = modal.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 2;
    }

    let prog = modal
        .graph
        .insert_node(
            "Prog",
            NodeBody::Notes(NotesSpec {
                length_bars: 2,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(48))
                        .with_gate_steps(5.0)
                        .with_velocity(0.9),
                    NoteSpan::at_step(5, PitchSpec::Midi(55))
                        .with_gate_steps(11.0)
                        .with_velocity(0.9),
                    NoteSpan::at_step(16, PitchSpec::Midi(72))
                        .with_gate_steps(16.0)
                        .with_velocity(0.9),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let euclid = modal
        .graph
        .insert_node(
            "Euclid",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 2,
                steps: 16,
                rotate: 0,
                pitch: PitchSpec::Trigger,
                velocity: 0.95,
                gate: 2.0,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    let res = modal
        .graph
        .insert_node(
            "Bell",
            NodeBody::Resonator(ResonatorModule {
                decay_ms: 650.0,
                brightness: 0.72,
                structure: 0.20,
                position: 0.35,
                mix: 1.0,
                ..ResonatorModule::default()
            }),
        )
        .unwrap();

    for ev in [prog, euclid] {
        modal
            .graph
            .connect_wire(
                (sec, OutPort::Activate),
                (ev, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
    }
    modal
        .graph
        .connect_wire(
            (prog, OutPort::Out),
            (res, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .unwrap();
    modal
        .graph
        .connect_wire(
            (euclid, OutPort::Out),
            (res, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    modal
        .graph
        .connect_wire(
            (res, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let (_, modal_frames) = render_graph_project_f32(&modal, Vec::new(), sr).unwrap();
    let spf = 6_000_usize;
    let rms_step4 = stereo_rms(&modal_frames, 4 * spf, 5 * spf);
    let rms_step5_pitch_only = stereo_rms(&modal_frames, 5 * spf, 6 * spf);
    let rms_step7 = stereo_rms(&modal_frames, 7 * spf, 8 * spf);
    let rms_step8_trig_only = stereo_rms(&modal_frames, 8 * spf, 9 * spf);
    assert!(
        rms_step5_pitch_only <= rms_step4 * 1.15,
        "PitchOnly step 5 must not fire a new strike burst (step4={rms_step4}, step5={rms_step5_pitch_only})"
    );
    assert!(
        rms_step8_trig_only > rms_step7 * 2.0 && rms_step8_trig_only > 0.005,
        "TrigOnly step 8 must re-excite modal resonator (step7={rms_step7}, step8={rms_step8_trig_only})"
    );
    let zcr_c3 = zero_crossing_rate(&modal_frames, spf / 2, 3 * spf);
    let zcr_c5 = zero_crossing_rate(&modal_frames, 16 * spf + spf / 2, 19 * spf);
    assert!(
        zcr_c5 > zcr_c3 * 2.5,
        "C5 modal strike at step 16 must oscillate faster than C3 at step 0"
    );

    // Part 2: `compile_audition_plan` / `compile_audition_score` synth & sampler waveform + post-gate release tail.
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("pad.wav");
    write_sine_wav(&wav_path, 1, 24_000, 48_000, 330.0, 0.7);
    let proj_path = dir.path().join("project.json");

    let mut aud_proj = Project::new("Audition Release Tail");
    aud_proj.meta.bpm = 120.0;
    let aud_master = aud_proj.graph.master_bus_id().expect("master");

    // Unconnected Poly synth with 550 ms release tail.
    let s_vco = add_node(
        &mut aud_proj,
        "Pad VCO",
        NodeBody::Vco(VcoModule::default()),
    );
    let s_env = add_node(
        &mut aud_proj,
        "Pad Env",
        NodeBody::Env(EnvModule {
            attack_ms: 5.0,
            decay_ms: 80.0,
            sustain: 0.85,
            release_ms: 550.0,
            ..EnvModule::default()
        }),
    );
    let s_vca = add_node(
        &mut aud_proj,
        "Pad VCA",
        NodeBody::Vca(VcaModule::default()),
    );
    aud_proj
        .graph
        .create_group(
            "Pad Synth",
            GroupScope::poly_default(),
            BTreeSet::from([s_vco, s_env, s_vca]),
        )
        .unwrap();
    wire_signal(
        &mut aud_proj,
        (s_vco, OutPort::Out),
        (s_vca, InPort::AudioIn),
    );
    wire_signal(&mut aud_proj, (s_env, OutPort::Out), (s_vca, InPort::Cv));
    wire_signal(
        &mut aud_proj,
        (s_vca, OutPort::Out),
        (aud_master, InPort::AudioIn),
    );

    // Unconnected Sampler rig with 500 ms release tail.
    let smp_node = add_node(
        &mut aud_proj,
        "Tone Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some("./pad.wav".into()),
            root_midi: 60,
            one_shot: false,
            level: 0.85,
            ..SamplerModule::default()
        }),
    );
    let smp_env = add_node(
        &mut aud_proj,
        "Sampler Env",
        NodeBody::Env(EnvModule {
            attack_ms: 4.0,
            decay_ms: 60.0,
            sustain: 0.85,
            release_ms: 500.0,
            ..EnvModule::default()
        }),
    );
    let smp_vca = add_node(
        &mut aud_proj,
        "Sampler VCA",
        NodeBody::Vca(VcaModule::default()),
    );
    aud_proj
        .graph
        .create_group(
            "Sampler Voice",
            GroupScope::poly_default(),
            BTreeSet::from([smp_node, smp_env, smp_vca]),
        )
        .unwrap();
    wire_signal(
        &mut aud_proj,
        (smp_node, OutPort::Out),
        (smp_vca, InPort::AudioIn),
    );
    wire_signal(
        &mut aud_proj,
        (smp_env, OutPort::Out),
        (smp_vca, InPort::Cv),
    );
    wire_signal(
        &mut aud_proj,
        (smp_vca, OutPort::Out),
        (aud_master, InPort::AudioIn),
    );

    let mut lib = SampleLibrary::from_roots(&[], Some(&proj_path));
    let samples = load_graph_samples(&aud_proj, &mut lib);
    samples.ensure_ready().unwrap();

    let aud_sr = 24_000_u32;
    let aud_spf = 3_000_usize;
    for (label, target) in [("Poly Synth", s_vco), ("Sampler", smp_node)] {
        let plan = compile_audition_plan(&aud_proj, target).expect("compile audition plan");
        let score = compile_audition_score(&aud_proj, target).expect("compile audition score");
        assert_eq!(plan.score, score);
        assert!(plan.gate_steps >= AUDITION_GATE_STEPS);
        assert!(
            plan.release_tail_steps >= 4,
            "{label}: expected >= 4 release tail steps for 500ms+ Env release, got {}",
            plan.release_tail_steps
        );
        let total_steps = plan.score.arrangement_steps() as u64;
        let (_, frames) = render_schedule_f32(
            &[(0, &plan.score)],
            0,
            total_steps,
            samples.bank.clone(),
            aud_sr,
        )
        .unwrap();

        let gate_end = (plan.gate_steps as usize) * aud_spf;
        let gate_rms = stereo_rms(&frames, aud_spf, gate_end - aud_spf / 2);
        let early_tail_rms = stereo_rms(&frames, gate_end + 100, gate_end + aud_spf);
        let late_tail_rms = stereo_rms(&frames, frames.len() - aud_spf, frames.len() - 300);
        assert!(
            gate_rms > 0.05,
            "{label}: audition gate window must render audible waveform (rms={gate_rms:.4})"
        );
        assert!(
            early_tail_rms > 0.005 && early_tail_rms < gate_rms,
            "{label}: post-gate release tail must ring out audibly (early_tail={early_tail_rms:.4}, gate={gate_rms:.4})"
        );
        assert!(
            late_tail_rms < early_tail_rms * 0.5,
            "{label}: release tail must decay smoothly toward silence (early={early_tail_rms:.4}, late={late_tail_rms:.4})"
        );
    }
}

#[test]
fn absolute_sample_paths_are_rejected_and_save_stays_portable() {
    let dir = tempfile::tempdir().unwrap();
    let sample_dir = dir.path().join("kit");
    let proj_dir = dir.path().join("song");
    std::fs::create_dir_all(&sample_dir).unwrap();
    std::fs::create_dir_all(&proj_dir).unwrap();
    let abs_wav = sample_dir.join("hit.wav");
    write_sine_wav(&abs_wav, 1, 24_000, 1_024, 440.0, 0.5);
    let proj_path = proj_dir.join("project.json");

    // 1. Absolute sample paths are rejected by `SampleLibrary` and `load_graph_samples`,
    // and inverted region bounds are rejected by `insert_node` / `Project::validate`.
    let mut bad_bounds = Project::new("Invalid Region");
    assert!(
        bad_bounds
            .graph
            .insert_node(
                "Bad Region",
                NodeBody::Sampler(SamplerModule {
                    path: Some("../kit/hit.wav".into()),
                    sample_start: 512,
                    sample_end: 256,
                    ..SamplerModule::default()
                }),
            )
            .is_err(),
        "inverted sample_start >= sample_end must fail Sampler validation"
    );

    let abs_str = abs_wav.to_string_lossy().into_owned();
    assert!(Path::new(&abs_str).is_absolute());
    let mut non_portable = Project::new("Non-Portable");
    let np_sec = non_portable.start_section;
    let master = non_portable.graph.master_bus_id().unwrap();
    let bad_smp = add_node(
        &mut non_portable,
        "Abs Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some(abs_str.clone()),
            ..SamplerModule::default()
        }),
    );
    let trig = add_node(
        &mut non_portable,
        "Trig",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))],
            ..NotesSpec::default()
        }),
    );
    wire_activate(&mut non_portable, np_sec, trig);
    wire_signal(
        &mut non_portable,
        (trig, OutPort::Out),
        (bad_smp, InPort::TrigIn),
    );
    wire_signal(
        &mut non_portable,
        (bad_smp, OutPort::Out),
        (master, InPort::AudioIn),
    );

    let mut lib = SampleLibrary::from_roots(&[], Some(&proj_path));
    assert!(
        lib.resolve_path(&abs_str).is_none(),
        "SampleLibrary must refuse to resolve absolute filesystem paths"
    );
    let bad_report = load_graph_samples(&non_portable, &mut lib);
    assert!(
        bad_report.ensure_ready().is_err(),
        "load_graph_samples must reject absolute sample paths even when the file exists on disk"
    );
    assert!(
        render_graph_project_measure(&non_portable, bad_report.bank, 24_000).is_err(),
        "render_graph_project_measure must reject unready sample bank from absolute sample path"
    );

    // 2. Relative sibling path (`../kit/hit.wav`) saves, reloads, and prepares samples portably.
    let mut portable = Project::new("Portable Song");
    let p_master = portable.graph.master_bus_id().unwrap();
    let smp = add_node(
        &mut portable,
        "Hit",
        NodeBody::Sampler(SamplerModule {
            path: Some("../kit/hit.wav".into()),
            ..SamplerModule::default()
        }),
    );
    wire_signal(
        &mut portable,
        (smp, OutPort::Out),
        (p_master, InPort::AudioIn),
    );
    portable
        .validate()
        .expect("relative sibling sample path is valid");

    save_project(&proj_path, &portable).expect("save portable project");
    let saved = std::fs::read_to_string(&proj_path).unwrap();
    assert!(saved.contains("../kit/hit.wav"), "saved JSON: {saved}");

    let reloaded = load_project(&proj_path).expect("reload portable project");
    assert_eq!(reloaded, portable);

    let mut ok_lib = SampleLibrary::from_roots(&[], Some(&proj_path));
    let report = load_graph_samples(&reloaded, &mut ok_lib);
    report
        .ensure_ready()
        .expect("relative sibling sample resolves cleanly on reload");
}

#[test]
fn split_kit_one_to_one_lowering_cross_instrument_choke_and_explicit_choke_invariants() {
    let sr = 24_000_u32;
    let spf = 3_000_usize; // 24 kHz at 120 BPM = 3_000 frames/step

    // 1. 9-pad `Split` kit converging onto `Kit Bus` -> lowers 1:1 into 9 native Audio channels.
    let mut project = Project::new("9-Pad Split Kit");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1; // 16 steps
    }

    let split = add_node(
        &mut project,
        "Kit Split",
        NodeBody::Split(SplitSpec::default()),
    );
    let kit_bus = add_node(&mut project, "Kit Bus", NodeBody::Bus(BusSpec::group()));
    wire_signal(
        &mut project,
        (kit_bus, OutPort::Out),
        (master, InPort::AudioIn),
    );

    let pad_specs: [(&str, u8, f32, f32, Option<u8>); 9] = [
        ("BD", drum_midi::BD, 65.0, 40.0, None),
        ("SD", drum_midi::SD, 180.0, 40.0, None),
        ("CP", drum_midi::CP, 320.0, 40.0, None),
        ("CH", drum_midi::CH, 950.0, 20.0, Some(1)),
        ("OH", drum_midi::OH, 640.0, 1_200.0, Some(1)),
        ("LT", drum_midi::LT, 110.0, 40.0, None),
        ("MT", drum_midi::MT, 150.0, 40.0, None),
        ("HT", drum_midi::HT, 210.0, 40.0, None),
        ("RS", drum_midi::RS, 480.0, 35.0, None),
    ];

    let mut members = BTreeSet::from([split, kit_bus]);
    let mut oh_vca_id = None;
    let mut oh_bus_wire = None;
    for (name, midi, freq_hz, decay_ms, choke_group) in pad_specs {
        let vco = add_node(
            &mut project,
            format!("{name} VCO"),
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz: freq_hz,
                level: 0.45,
                ..VcoModule::default()
            }),
        );
        let env = add_node(
            &mut project,
            format!("{name} Env"),
            NodeBody::Env(EnvModule {
                attack_ms: 0.5,
                decay_ms,
                sustain: 0.0,
                release_ms: decay_ms,
                trigger_mode: TriggerMode::OneShot,
                ..EnvModule::default()
            }),
        );
        let vca = add_node(
            &mut project,
            format!("{name} VCA"),
            NodeBody::Vca(VcaModule::default()),
        );
        project
            .graph
            .connect_wire(
                (split, OutPort::Out),
                (vco, InPort::Events),
                WirePayload::Events(EventRoute {
                    choke_group,
                    ..EventRoute::single_pad(midi)
                }),
            )
            .unwrap();
        wire_signal(&mut project, (vco, OutPort::Out), (vca, InPort::AudioIn));
        wire_signal(&mut project, (env, OutPort::Out), (vca, InPort::Cv));
        let w_bus = project
            .graph
            .connect_wire(
                (vca, OutPort::Out),
                (kit_bus, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        if name == "OH" {
            oh_vca_id = Some(vca);
            oh_bus_wire = Some(w_bus);
        }
        members.extend([vco, env, vca]);
    }
    project
        .graph
        .create_group("909 Kit", GroupScope::Visual, members)
        .unwrap();

    // Hit all 9 pads sequentially on steps 0..9.
    let all_pads_pat = add_node(
        &mut project,
        "All 9 Pads",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: pad_specs
                .iter()
                .enumerate()
                .map(|(i, &(_, midi, _, _, _))| {
                    NoteSpan::at_step(i as u16, PitchSpec::Midi(midi))
                        .with_gate_steps(0.5)
                        .with_velocity(0.9)
                })
                .collect(),
            ..NotesSpec::default()
        }),
    );
    wire_activate(&mut project, sec, all_pads_pat);
    project
        .graph
        .connect_wire(
            (all_pads_pat, OutPort::Out),
            (split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();

    let kit_plan = compile_execution_plan(&project, sr).expect("compile 9-pad kit");
    assert_eq!(
        kit_plan.score.instruments.len(),
        9,
        "9 Split pads converging on Kit Bus must lower 1:1 into 9 native ScoreInstruments"
    );
    assert!(
        kit_plan
            .score
            .instruments
            .iter()
            .all(|inst| inst.rack.zones.len() == 1),
        "each 1:1 lowered pad instrument must carry strictly 1 zone"
    );
    let audio_ch_count = kit_plan
        .score
        .mixer
        .channels
        .iter()
        .filter(|ch| ch.kind == ChannelKind::Audio)
        .count();
    assert_eq!(
        audio_ch_count, 9,
        "9 Split pads must occupy 9 native Audio channels converging onto Kit Bus"
    );

    let (_, kit_frames) = render_graph_project_f32(&project, Vec::new(), sr).unwrap();
    for (step, &(name, _, _, _, _)) in pad_specs.iter().enumerate() {
        let rms = stereo_rms(&kit_frames, step * spf + 20, step * spf + 240);
        assert!(
            rms > 0.03,
            "9-pad Split kit step {step} ({name}) must sound cleanly (rms={rms:.5})"
        );
    }

    // 2. Branch `OH -> Delay -> Kit Bus`: attaches Delay directly onto OH's native Audio channel
    //    AND `CH` STILL chokes `OH` cleanly across separate channels via `(choke_scope_id, choke_group)`!
    let oh_vca = oh_vca_id.expect("oh vca");
    project
        .graph
        .disconnect_wire(oh_bus_wire.expect("oh bus wire"));
    let oh_delay = add_node(
        &mut project,
        "OH Delay",
        NodeBody::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            mix: 0.0, // Keep wet mix at 0 so post-choke silence measures dry OH cut unambiguously
            feedback: 0.0,
            ..DelayPatch::default()
        }),
    );
    wire_signal(
        &mut project,
        (oh_vca, OutPort::Out),
        (oh_delay, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (oh_delay, OutPort::Out),
        (kit_bus, InPort::AudioIn),
    );

    // Replace pattern with OH at step 0 (1.2s tail) and CH at step 4 (choke_group 1).
    if let Some(NodeBody::Notes(n)) = project.graph.node_mut(all_pads_pat).map(|n| &mut n.body) {
        n.events = vec![
            NoteSpan::at_step(0, PitchSpec::Midi(drum_midi::OH))
                .with_gate_steps(1.0)
                .with_velocity(0.9),
            NoteSpan::at_step(4, PitchSpec::Midi(drum_midi::CH))
                .with_gate_steps(0.5)
                .with_velocity(0.9),
        ];
    }

    let branched_plan = compile_execution_plan(&project, sr).expect("compile branched kit");
    assert_eq!(
        branched_plan.score.instruments.len(),
        9,
        "branching OH into OH Delay keeps clean 1:1 lowering across all 9 native pad instruments"
    );
    assert!(
        branched_plan.score.mixer.channels.iter().any(|ch| {
            ch.kind == ChannelKind::Audio
                && ch
                    .inserts
                    .iter()
                    .any(|fx| matches!(fx.kind, EffectKind::Delay(_)))
        }),
        "branched OH channel must carry its Delay insert"
    );

    let (_, branched_frames) = render_graph_project_f32(&project, Vec::new(), sr).unwrap();
    let oh_ring = stereo_rms(&branched_frames, spf, 3 * spf);
    let oh_after_choke = stereo_rms(&branched_frames, 6 * spf, 9 * spf);
    assert!(
        oh_ring > 0.03 && oh_after_choke < 1e-4,
        "CH on its native channel must choke OH on its branched Delay channel (ring={oh_ring:.5}, after={oh_after_choke:.6})"
    );

    // 3. Explicit `InPort::Choke` wire chokes a sustaining voice directly in an open modular graph.
    let mut choke_proj = Project::new("Explicit Choke Port");
    choke_proj.meta.bpm = 120.0;
    choke_proj.meta.end_rule = EndRule::Stop;
    let c_sec = choke_proj.start_section;
    let c_master = choke_proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = choke_proj.graph.node_mut(c_sec).map(|n| &mut n.body) {
        s.bars = 1;
    }
    let pad_vco = add_node(
        &mut choke_proj,
        "Drone",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 330.0,
            level: 0.5,
            ..VcoModule::default()
        }),
    );
    let pad_env = add_node(
        &mut choke_proj,
        "Pad Env",
        NodeBody::Env(EnvModule {
            attack_ms: 1.0,
            decay_ms: 10.0,
            sustain: 1.0,
            release_ms: 10.0,
            ..EnvModule::default()
        }),
    );
    let pad_vca = add_node(
        &mut choke_proj,
        "Pad VCA",
        NodeBody::Vca(VcaModule::default()),
    );
    wire_signal(
        &mut choke_proj,
        (pad_vco, OutPort::Out),
        (pad_vca, InPort::AudioIn),
    );
    wire_signal(
        &mut choke_proj,
        (pad_env, OutPort::Out),
        (pad_vca, InPort::Cv),
    );
    wire_signal(
        &mut choke_proj,
        (pad_vca, OutPort::Out),
        (c_master, InPort::AudioIn),
    );

    let trig_pat = add_node(
        &mut choke_proj,
        "Hold Pat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))
                .with_gate_steps(12.0)
                .with_velocity(0.9)],
            ..NotesSpec::default()
        }),
    );
    let choke_pat = add_node(
        &mut choke_proj,
        "Choke Pat",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![NoteSpan::at_step(4, PitchSpec::Trigger)
                .with_gate_steps(0.25)
                .with_velocity(1.0)],
            ..NotesSpec::default()
        }),
    );
    wire_activate(&mut choke_proj, c_sec, trig_pat);
    wire_activate(&mut choke_proj, c_sec, choke_pat);
    choke_proj
        .graph
        .connect_wire(
            (trig_pat, OutPort::Out),
            (pad_vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    choke_proj
        .graph
        .connect_wire(
            (choke_pat, OutPort::Out),
            (pad_env, InPort::Choke),
            WirePayload::events_default(),
        )
        .unwrap();

    let (_, choke_frames) = render_graph_project_f32(&choke_proj, Vec::new(), sr).unwrap();
    let before_choke = stereo_rms(&choke_frames, spf, 3 * spf);
    let after_choke = stereo_rms(&choke_frames, 5 * spf, 9 * spf);
    assert!(
        before_choke > 0.15 && after_choke < 1e-4,
        "explicit InPort::Choke wire at step 4 must silence sustaining voice (before={before_choke:.4}, after={after_choke:.6})"
    );
}

#[test]
fn events_one_wire_default_and_independent_pitch_trig_override_invariants() {
    let sr = 24_000_u32;
    let spf = 3_000_usize; // 24 kHz at 120 BPM = 3_000 frames/step

    let make_voice_project = || {
        let mut p = Project::new("One-Wire Events");
        p.meta.bpm = 120.0;
        p.meta.end_rule = EndRule::Stop;
        let sec = p.start_section;
        let master = p.graph.master_bus_id().unwrap();
        if let Some(NodeBody::Section(s)) = p.graph.node_mut(sec).map(|n| &mut n.body) {
            s.bars = 1;
        }
        let vco = add_node(
            &mut p,
            "VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                level: 0.5,
                ..VcoModule::default()
            }),
        );
        let env = add_node(
            &mut p,
            "Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 10.0,
                sustain: 1.0,
                release_ms: 6.0,
                ..EnvModule::default()
            }),
        );
        let vca = add_node(&mut p, "VCA", NodeBody::Vca(VcaModule::default()));
        wire_signal(&mut p, (vco, OutPort::Out), (vca, InPort::AudioIn));
        wire_signal(&mut p, (env, OutPort::Out), (vca, InPort::Cv));
        wire_signal(&mut p, (vca, OutPort::Out), (master, InPort::AudioIn));
        (p, sec, vco, env)
    };

    // Case A: Single `Events` wire drives BOTH Pitch (MIDI 57 = 220 Hz -> MIDI 69 = 440 Hz) AND Gate/Trig.
    let (mut p_one, sec, vco, _env) = make_voice_project();
    let pat = add_node(
        &mut p_one,
        "Melody",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, PitchSpec::Midi(57)) // 220 Hz
                    .with_gate_steps(2.0)
                    .with_velocity(0.9),
                NoteSpan::at_step(4, PitchSpec::Midi(69)) // 440 Hz
                    .with_gate_steps(2.0)
                    .with_velocity(0.9),
            ],
            ..NotesSpec::default()
        }),
    );
    wire_activate(&mut p_one, sec, pat);
    p_one
        .graph
        .connect_wire(
            (pat, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();

    let (_, one_frames) = render_graph_project_f32(&p_one, Vec::new(), sr).unwrap();
    let rms_s0 = stereo_rms(&one_frames, 300, 2 * spf - 300);
    let rms_gap = stereo_rms(&one_frames, 2 * spf + 800, 4 * spf - 100);
    let rms_s4 = stereo_rms(&one_frames, 4 * spf + 300, 6 * spf - 300);
    let zcr_220 = zero_crossing_rate(&one_frames, 300, 2 * spf - 300);
    let zcr_440 = zero_crossing_rate(&one_frames, 4 * spf + 300, 6 * spf - 300);
    assert!(
        rms_s0 > 0.15 && rms_gap < 1e-3 && rms_s4 > 0.15,
        "1-wire Events must gate steps 0..2 & 4..6 cleanly with silent gap (s0={rms_s0:.4}, gap={rms_gap:.5}, s4={rms_s4:.4})"
    );
    let ratio = zcr_440 / zcr_220.max(1e-9);
    assert!(
        (ratio - 2.0).abs() < 0.08,
        "1-wire Events must track octave jump 220Hz->440Hz (ratio={ratio:.3})"
    );

    // Case B: Explicit `InPort::PitchCv` overrides pitch independently while `Events` still triggers gate!
    let (mut p_pitch, sec_p, vco_p, _env_p) = make_voice_project();
    let ev_pat = add_node(
        &mut p_pitch,
        "Gate Source",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, PitchSpec::Midi(57)) // 220 Hz on Events
                    .with_gate_steps(3.0)
                    .with_velocity(0.9),
            ],
            ..NotesSpec::default()
        }),
    );
    let pitch_pat = add_node(
        &mut p_pitch,
        "Pitch Override",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, PitchSpec::Midi(81)) // 880 Hz on PitchCv
                    .with_gate_steps(3.0)
                    .with_velocity(0.9),
            ],
            ..NotesSpec::default()
        }),
    );
    wire_activate(&mut p_pitch, sec_p, ev_pat);
    wire_activate(&mut p_pitch, sec_p, pitch_pat);
    p_pitch
        .graph
        .connect_wire(
            (ev_pat, OutPort::Out),
            (vco_p, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    wire_signal(
        &mut p_pitch,
        (pitch_pat, OutPort::Out),
        (vco_p, InPort::PitchCv),
    );
    let (_, pitch_frames) = render_graph_project_f32(&p_pitch, Vec::new(), sr).unwrap();
    let zcr_override = zero_crossing_rate(&pitch_frames, 300, 2 * spf - 300);
    let override_ratio = zcr_override / zcr_220.max(1e-9);
    assert!(
        (override_ratio - 4.0).abs() < 0.15,
        "explicit PitchCv (880 Hz) must override Events pitch (220 Hz) while keeping Events gate (ratio={override_ratio:.3})"
    );

    // Case C: Explicit `InPort::TrigIn` overrides gate/trigger independently while `Events` sets pitch!
    let (mut p_trig, sec_t, vco_t, env_t) = make_voice_project();
    let ev_pitch = add_node(
        &mut p_trig,
        "Pitch Via Events",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, PitchSpec::Midi(69)) // 440 Hz pitch at step 0
                    .with_gate_steps(2.0)
                    .with_velocity(0.9),
            ],
            ..NotesSpec::default()
        }),
    );
    let trig_override = add_node(
        &mut p_trig,
        "Trig Override",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(4, PitchSpec::Trigger) // triggers strictly at step 4
                    .with_gate_steps(2.0)
                    .with_velocity(0.9),
            ],
            ..NotesSpec::default()
        }),
    );
    wire_activate(&mut p_trig, sec_t, ev_pitch);
    wire_activate(&mut p_trig, sec_t, trig_override);
    p_trig
        .graph
        .connect_wire(
            (ev_pitch, OutPort::Out),
            (vco_t, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    wire_signal(
        &mut p_trig,
        (trig_override, OutPort::Out),
        (env_t, InPort::TrigIn),
    );
    let (_, trig_frames) = render_graph_project_f32(&p_trig, Vec::new(), sr).unwrap();
    let trig_s0 = stereo_rms(&trig_frames, 300, 2 * spf - 300);
    let trig_s4 = stereo_rms(&trig_frames, 4 * spf + 300, 6 * spf - 300);
    let trig_zcr = zero_crossing_rate(&trig_frames, 4 * spf + 300, 6 * spf - 300);
    assert!(
        trig_s0 < 1e-4 && trig_s4 > 0.15,
        "explicit TrigIn at step 4 must override Events trigger at step 0 (s0={trig_s0:.6}, s4={trig_s4:.4})"
    );
    let trig_pitch_ratio = trig_zcr / zcr_440.max(1e-9);
    assert!(
        (trig_pitch_ratio - 1.0).abs() < 0.08,
        "explicit TrigIn must preserve 440 Hz pitch supplied by Events wire (ratio={trig_pitch_ratio:.3})"
    );
}

#[test]
fn multi_section_open_graph_song_reuses_materials_routes_fx_sends_and_measures_stereo_telemetry() {
    let sr = 24_000u32;
    let mut project = Project::new("Open Graph Multi-Section Song");
    project.meta.bpm = 120.0; // 125 ms per 16th step -> 3000 frames per step
    project.meta.end_rule = EndRule::Stop;
    let spf = (sr as usize) / 8; // 3000 frames per 16th step

    let intro = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(n) = project.graph.node_mut(intro) {
        n.name = "Intro".into();
        if let NodeBody::Section(s) = &mut n.body {
            s.bars = 1; // 16 steps
        }
    }

    let verse = add_node(
        &mut project,
        "Verse",
        NodeBody::Section(SectionSpec {
            bars: 1, // 16 steps x 2 passes = 32 steps
            ..SectionSpec::default()
        }),
    );
    let drop_sec = add_node(
        &mut project,
        "Drop",
        NodeBody::Section(SectionSpec {
            bars: 1, // 16 steps
            ..SectionSpec::default()
        }),
    );

    // Song-level default harmony (+2 scale degrees) inherited by Intro & Verse,
    // overridden explicitly on Drop with a 0-degree curve.
    let song_harmony = add_node(
        &mut project,
        "Song Harmony",
        NodeBody::Curve(CurveSpec {
            domain: CurveDomain::Degrees,
            clock: CurveClock::Section,
            length_steps: 16,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 2.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 16.0,
                    value: 2.0,
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    );
    project.meta.default_harmony = Some(song_harmony);

    let drop_harmony = add_node(
        &mut project,
        "Drop Harmony",
        NodeBody::Curve(CurveSpec {
            domain: CurveDomain::Degrees,
            clock: CurveClock::Section,
            length_steps: 16,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 16.0,
                    value: 0.0,
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    );
    project
        .graph
        .connect_wire(
            (drop_harmony, OutPort::Out),
            (drop_sec, InPort::HarmonyIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Score edges: Intro -> Verse (loops x2 via self-edge) -> Drop -> Stop.
    let w_intro_verse = project
        .graph
        .connect_wire(
            (intro, OutPort::Out),
            (verse, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 0,
            }),
        )
        .unwrap();
    let w_verse_loop = project
        .graph
        .connect_wire(
            (verse, OutPort::Out),
            (verse, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::LoopBack { repeats: 1 },
                pickup_steps: 0,
            }),
        )
        .unwrap();
    let w_verse_drop = project
        .graph
        .connect_wire(
            (verse, OutPort::Out),
            (drop_sec, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::Next,
                pickup_steps: 0,
            }),
        )
        .unwrap();

    // Shared harmonic material `Pad Chords` reused directly in Intro, untouched by direct activation
    // in Drop, and pulled upstream by Drop's active `Drop Arp`, `Drop Variation`, `ExtractRhythm`,
    // and `ExtractContour` transforms.
    let pad_chords = add_node(
        &mut project,
        "Pad Chords",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, PitchSpec::degree(1))
                    .with_gate_steps(4.0)
                    .with_velocity(0.85),
                NoteSpan::at_step(4, PitchSpec::degree(3))
                    .with_gate_steps(4.0)
                    .with_velocity(0.80),
                NoteSpan::at_step(8, PitchSpec::degree(5))
                    .with_gate_steps(4.0)
                    .with_velocity(0.90),
                NoteSpan::at_step(12, PitchSpec::degree(1))
                    .with_gate_steps(4.0)
                    .with_velocity(0.80),
            ],
            ..NotesSpec::default()
        }),
    );

    // Pass-2-only counter-melody for Verse (verifies `ActivationSpec.pass = Some(2)`).
    let verse_pass2_lead = add_node(
        &mut project,
        "Verse Pass2 Hook",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                NoteSpan::at_step(0, PitchSpec::Midi(76))
                    .with_gate_steps(3.0)
                    .with_velocity(0.9),
                NoteSpan::at_step(8, PitchSpec::Midi(79))
                    .with_gate_steps(3.0)
                    .with_velocity(0.9),
            ],
            ..NotesSpec::default()
        }),
    );

    // Multi-hop chain downstream of `Pad Chords`:
    //   Pad Chords -> Drop Transpose (+12 st) -> Drop Variation (mute step 4, boost step 0, add step 14)
    let drop_xpose = add_node(
        &mut project,
        "Drop Octave",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    );
    project
        .graph
        .connect_wire(
            (pad_chords, OutPort::Out),
            (drop_xpose, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();

    let drop_var = add_node(
        &mut project,
        "Drop Variation",
        NodeBody::Variation(VariationSpec {
            muted_ticks: vec![4 * TICKS_PER_STEP],
            overrides: vec![VariationOverride {
                target_tick: 0,
                tick_delta: 0,
                transpose_semitones: 7,
                velocity: Some(0.98),
                gate_scale: None,
            }],
            additions: vec![NoteSpan::at_step(14, PitchSpec::Midi(72))
                .with_gate_steps(1.0)
                .with_velocity(0.85)],
            transpose: 0,
            velocity_scale: 1.0,
        }),
    );
    project
        .graph
        .connect_wire(
            (drop_xpose, OutPort::Out),
            (drop_var, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();

    // `ExtractRhythm` & `ExtractContour` pulling the unactivated `Pad Chords` upstream!
    let rhythm_xf = add_node(
        &mut project,
        "Chord Rhythm",
        NodeBody::Transform(TransformOp::ExtractRhythm {
            pitch_midi: drum_midi::BD,
        }),
    );
    project
        .graph
        .connect_wire(
            (pad_chords, OutPort::Out),
            (rhythm_xf, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();

    let contour_xf = add_node(
        &mut project,
        "Chord Contour",
        NodeBody::Transform(TransformOp::ExtractContour { anchor_midi: 48 }),
    );
    project
        .graph
        .connect_wire(
            (pad_chords, OutPort::Out),
            (contour_xf, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();

    // Section Activations:
    // - Intro activates `Pad Chords` with a `[0, 12)` breath window (last beat steps 12..16 silent!)
    project
        .graph
        .connect_wire(
            (intro, OutPort::Activate),
            (pad_chords, InPort::ScoreActivate),
            WirePayload::activate(ActivationSpec {
                window: Some((0, 12)),
                ..ActivationSpec::default()
            }),
        )
        .unwrap();
    // - Verse activates `Pad Chords` baseline (`pass: None`), plus `Verse Pass2 Hook` ONLY on `pass: Some(2)`.
    project
        .graph
        .connect_wire(
            (verse, OutPort::Activate),
            (pad_chords, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (verse, OutPort::Activate),
            (verse_pass2_lead, InPort::ScoreActivate),
            WirePayload::activate(ActivationSpec {
                pass: Some(2),
                ..ActivationSpec::default()
            }),
        )
        .unwrap();
    // - Drop does NOT activate `Pad Chords` directly — it activates `Drop Variation`, `Chord Rhythm`,
    //   and `Chord Contour`, which must pull `Pad Chords` cleanly despite `Pad Chords` being inactive in Drop!
    wire_activate(&mut project, drop_sec, drop_var);
    wire_activate(&mut project, drop_sec, rhythm_xf);
    wire_activate(&mut project, drop_sec, contour_xf);

    // Encapsulated Voice Group (`Pad Texture`): VCO + Env + VCA + post-sum Chorus + Reverb INSIDE the group!
    let pad_vco = add_node(
        &mut project,
        "Pad VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.7,
            ..VcoModule::default()
        }),
    );
    let pad_env = add_node(
        &mut project,
        "Pad Env",
        NodeBody::Env(EnvModule {
            attack_ms: 4.0,
            decay_ms: 80.0,
            sustain: 0.8,
            release_ms: 15.0,
            ..EnvModule::default()
        }),
    );
    let pad_vca = add_node(&mut project, "Pad VCA", NodeBody::Vca(VcaModule::default()));
    let pad_chorus = add_node(
        &mut project,
        "Pad Chorus",
        NodeBody::Chorus(ChorusPatch {
            rate_hz: 1.4,
            depth: 0.75,
            mix: 0.65,
            ..ChorusPatch::default()
        }),
    );
    let pad_reverb = add_node(
        &mut project,
        "Pad Reverb",
        NodeBody::Reverb(ReverbPatch {
            decay_seconds: 0.7,
            mix: 0.45,
            ..ReverbPatch::default()
        }),
    );
    wire_signal(
        &mut project,
        (pad_vco, OutPort::Out),
        (pad_vca, InPort::AudioIn),
    );
    wire_signal(&mut project, (pad_env, OutPort::Out), (pad_vca, InPort::Cv));
    wire_signal(
        &mut project,
        (pad_vca, OutPort::Out),
        (pad_chorus, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (pad_chorus, OutPort::Out),
        (pad_reverb, InPort::AudioIn),
    );

    let pad_members: BTreeSet<_> = [pad_vco, pad_env, pad_vca, pad_chorus, pad_reverb]
        .into_iter()
        .collect();
    let pad_group = project
        .graph
        .create_group("Pad Texture", GroupScope::poly_default(), pad_members)
        .expect("create encapsulated Pad Texture voice group");
    {
        let grp = project.graph.group_mut(pad_group).unwrap();
        grp.kind = GroupKind::Voice;
        grp.output = GroupOutputStage {
            gain: 0.9,
            pan: -0.35, // asymmetric L/R panning for telemetry verification
            muted: false,
            solo: false,
        };
    }
    let boundary = project
        .graph
        .group(pad_group)
        .unwrap()
        .boundary_ports(&project.graph);
    assert!(
        boundary.outputs.is_empty(),
        "before wiring to buses, Pad Texture has zero external boundary outputs"
    );

    // Feed Pad VCO from `Pad Chords`, `Verse Pass2 Hook`, and `Drop Variation`.
    for src in [pad_chords, verse_pass2_lead, drop_var] {
        project
            .graph
            .connect_wire(
                (src, OutPort::Out),
                (pad_vco, InPort::Events),
                WirePayload::events_default(),
            )
            .unwrap();
    }

    // Split Drum Kit (verifies `resolve_kit_pad_labels` + `Drums Bus` insert isolation).
    let drum_split = add_node(
        &mut project,
        "Kit Split",
        NodeBody::Split(SplitSpec::default()),
    );
    let kick_vco = add_node(
        &mut project,
        "BD Kick",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.8,
            ..VcoModule::default()
        }),
    );
    let kick_env = add_node(
        &mut project,
        "BD Env",
        NodeBody::Env(EnvModule {
            attack_ms: 1.0,
            decay_ms: 70.0,
            sustain: 0.0,
            release_ms: 15.0,
            ..EnvModule::default()
        }),
    );
    let kick_vca = add_node(&mut project, "BD VCA", NodeBody::Vca(VcaModule::default()));
    wire_signal(
        &mut project,
        (kick_vco, OutPort::Out),
        (kick_vca, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (kick_env, OutPort::Out),
        (kick_vca, InPort::Cv),
    );
    project
        .graph
        .connect_wire(
            (rhythm_xf, OutPort::Out),
            (drum_split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (drum_split, OutPort::Out),
            (kick_vco, InPort::Events),
            WirePayload::Events(EventRoute {
                low_midi: drum_midi::BD,
                high_midi: drum_midi::BD,
                ..EventRoute::default()
            }),
        )
        .unwrap();

    // Buses + FX Aux Send from non-VCA FX node (`Pad Reverb -> Hall Return` while `Pad Reverb -> Synth Bus`)
    // + Owned `BusSpec.inserts` on Master (`Master Comp`, `Master Limiter`).
    let synth_bus = add_node(&mut project, "Synth Bus", NodeBody::Bus(BusSpec::group()));
    let drums_bus = add_node(&mut project, "Drums Bus", NodeBody::Bus(BusSpec::group()));
    let hall_return = add_node(
        &mut project,
        "Hall Return",
        NodeBody::Bus(BusSpec::aux_return()),
    );
    let hall_verb = add_node(
        &mut project,
        "Hall Verb",
        NodeBody::Reverb(ReverbPatch {
            decay_seconds: 1.1,
            mix: 1.0,
            ..ReverbPatch::default()
        }),
    );
    let master_comp = add_node(
        &mut project,
        "Master Comp",
        NodeBody::Compressor(CompressorPatch {
            threshold_db: -10.0,
            ratio: 3.0,
            ..CompressorPatch::default()
        }),
    );
    let master_lim = add_node(
        &mut project,
        "Master Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            ..LimiterPatch::default()
        }),
    );

    wire_signal(
        &mut project,
        (pad_reverb, OutPort::Out),
        (synth_bus, InPort::AudioIn),
    );
    // Aux send straight off non-VCA serial FX node `Pad Reverb` -> `Hall Return` (pre-fader)!
    let aux_send_wire = project
        .graph
        .connect_wire(
            (pad_reverb, OutPort::Out),
            (hall_return, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .set_wire_pre_fader(aux_send_wire, true)
        .expect("mark aux send pre-fader");

    wire_signal(
        &mut project,
        (kick_vca, OutPort::Out),
        (drums_bus, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (synth_bus, OutPort::Out),
        (master, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (drums_bus, OutPort::Out),
        (master, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (hall_return, OutPort::Out),
        (hall_verb, InPort::AudioIn),
    );
    wire_signal(
        &mut project,
        (hall_verb, OutPort::Out),
        (master, InPort::AudioIn),
    );

    // Attach `Master Comp` and `Master Limiter` as OWNED `BusSpec.inserts` on Master!
    project
        .graph
        .attach_bus_insert(master, master_comp, None)
        .expect("attach Master Comp to Master");
    project
        .graph
        .attach_bus_insert(master, master_lim, None)
        .expect("attach Master Limiter to Master");

    // 1. Validate complete graph + boundary ports + semantic ParamKey / native formatting.
    project
        .validate()
        .expect("multi-section open graph validates cleanly");
    let pad_boundary = project
        .graph
        .group(pad_group)
        .unwrap()
        .boundary_ports(&project.graph);
    assert!(
        pad_boundary
            .outputs
            .iter()
            .any(|&(nid, port, _)| nid == pad_reverb && port == OutPort::Out),
        "Pad Texture boundary exposes Pad Reverb OutPort::Out"
    );
    let key = project
        .graph
        .param_key_for_target(ParamTarget::node(pad_chorus, ParamId(0)))
        .expect("semantic ParamKey resolves");
    assert_eq!(
        project.graph.resolve_param_key(&key),
        Some(ParamTarget::node(pad_chorus, ParamId(0)))
    );
    let formatted_rate = project
        .graph
        .format_param_native(ParamTarget::node(pad_chorus, ParamId(0)), 0.5)
        .expect("native unit formatting");
    assert!(
        formatted_rate.contains("Hz"),
        "Chorus rate native formatting must include Hz, got {formatted_rate}"
    );
    assert!(
        matches!(key, ParamKey::Node { node, .. } if node == pad_chorus),
        "ParamKey carries owning node and slug"
    );

    // 2. Verify owned Master inserts are NOT claimed by `Drums Bus` and appear cleanly on Master!
    let master_ins =
        cadence_app::lens::collect_bus_inline_insert_ids(&project, master, BusRole::Master);
    let drums_ins =
        cadence_app::lens::collect_bus_inline_insert_ids(&project, drums_bus, BusRole::Group);
    assert_eq!(master_ins, vec![master_comp, master_lim]);
    assert!(
        drums_ins.is_empty(),
        "Drums Bus must not claim Master inserts, got {drums_ins:?}"
    );

    // 3. Verify Kit Pad labels propagate through `resolve_kit_pad_labels`.
    let pad_labels = resolve_kit_pad_labels(&project.graph, rhythm_xf);
    assert_eq!(
        pad_labels.get(&drum_midi::BD).map(String::as_str),
        Some("BD")
    );

    // 4. Verify `walk_score` spans, pass-2 override, default/overridden harmony, and `exit_wire_id`!
    let walk = walk_score(&project).expect("walk score");
    assert_eq!(
        walk.spans.len(),
        4,
        "Intro -> Verse(p1) -> Verse(p2) -> Drop"
    );
    assert_eq!(walk.spans[0].exit_wire_id, Some(w_intro_verse));
    assert_eq!(walk.spans[1].exit_wire_id, Some(w_verse_loop));
    assert_eq!(walk.spans[2].exit_wire_id, Some(w_verse_drop));
    assert_eq!(walk.spans[3].exit_wire_id, None);
    assert_eq!(walk.spans[0].harmony_source, Some(song_harmony));
    assert_eq!(walk.spans[1].harmony_source, Some(song_harmony));
    assert_eq!(walk.spans[3].harmony_source, Some(drop_harmony));
    assert!(!walk.spans[1].active_nodes.contains(&verse_pass2_lead));
    assert!(walk.spans[2].active_nodes.contains(&verse_pass2_lead));

    // 5. Verify multi-hop `evaluate_events_window_with_provenance` across
    //    `Pad Chords -> Drop Octave (+12) -> Drop Variation (mute step 4, +7 st on step 0, add step 14)`.
    let prov = evaluate_events_window_with_provenance(
        &project,
        Some(drop_sec),
        Some(1),
        drop_var,
        0.0,
        16.0,
    )
    .expect("multi-hop provenance");
    assert_eq!(
        prov.chain_nodes,
        vec![pad_chords, drop_xpose, drop_var],
        "provenance chain must trace Pad Chords -> Drop Octave -> Drop Variation"
    );
    assert_eq!(
        prov.inputs.len(),
        1,
        "root contributing material is Pad Chords"
    );
    assert_eq!(
        prov.inputs[0].1.len(),
        4,
        "root Pad Chords supplies 4 events"
    );
    assert_eq!(
        prov.outputs.len(),
        4,
        "Variation mutes step 4 (-1) and adds step 14 (+1) -> 4 output events"
    );
    assert!(
        !prov.outputs.iter().any(|e| (e.step_pos - 4.0).abs() < 1e-4),
        "Variation must mute upstream event at step 4"
    );
    assert!(
        prov.outputs
            .iter()
            .any(|e| (e.step_pos - 14.0).abs() < 1e-4 && e.pitch == EvalPitch::Midi(72)),
        "Variation must include added note at step 14"
    );
    let step0_out = prov
        .outputs
        .iter()
        .find(|e| e.step_pos.abs() < 1e-4)
        .expect("step 0 output");
    let step8_out = prov
        .outputs
        .iter()
        .find(|e| (e.step_pos - 8.0).abs() < 1e-4)
        .expect("step 8 output");
    let drop_scale = &walk.spans[3].scale;
    let midi_of = |p: &EvalPitch| match p {
        EvalPitch::Midi(m) => *m,
        EvalPitch::Degree {
            degree,
            accidental,
            semitone_offset,
            ..
        } => i16::from(drop_scale.degree_to_midi(*degree, *accidental, 0)) + *semitone_offset,
        EvalPitch::Voices(vs) => vs.first().copied().map(i16::from).unwrap_or(60),
        EvalPitch::Chord(_) | EvalPitch::Trigger => 60,
    };
    let root_midi = i16::from(drop_scale.degree_to_midi(1, 0, 0));
    assert_eq!(
        midi_of(&step0_out.pitch),
        root_midi + 12 + 7,
        "step 0 must carry +12 st from Drop Octave plus +7 st from Variation override"
    );
    assert_eq!(
        midi_of(&step8_out.pitch),
        i16::from(drop_scale.degree_to_midi(5, 0, 0)) + 12,
        "step 8 must carry +12 st from Drop Octave"
    );

    // Verify ExtractRhythm & ExtractContour pull unactivated `Pad Chords` cleanly in Drop.
    let rhythm_prov = evaluate_events_window_with_provenance(
        &project,
        Some(drop_sec),
        Some(1),
        rhythm_xf,
        0.0,
        16.0,
    )
    .unwrap();
    assert_eq!(rhythm_prov.outputs.len(), 4);
    assert!(rhythm_prov
        .outputs
        .iter()
        .all(|e| e.pitch == EvalPitch::Midi(i16::from(drum_midi::BD))));
    let contour_prov = evaluate_events_window_with_provenance(
        &project,
        Some(drop_sec),
        Some(1),
        contour_xf,
        0.0,
        16.0,
    )
    .unwrap();
    assert_eq!(contour_prov.outputs.len(), 4);
    assert_eq!(contour_prov.outputs[0].pitch, EvalPitch::Midi(48));
    assert!(midi_of(&contour_prov.outputs[2].pitch) > midi_of(&contour_prov.outputs[0].pitch));

    // 6. Compile & render the full 4-bar song and verify audio, FX aux sends, Master inserts,
    //    breath window, and honest stereo telemetry (`output_rms`, `stereo_correlation`)!
    let plan = compile_execution_plan(&project, sr).expect("compile full song plan");
    assert!(
        plan.score
            .mixer
            .master
            .inserts
            .iter()
            .any(|fx| matches!(fx.kind, EffectKind::Compressor(_)))
            && plan
                .score
                .mixer
                .master
                .inserts
                .iter()
                .any(|fx| matches!(fx.kind, EffectKind::Limiter(_))),
        "Master must carry both owned BusSpec inserts (Comp + Limiter)"
    );
    let pad_ch = plan
        .score
        .mixer
        .channels
        .iter()
        .find(|ch| ch.name.contains("Pad"))
        .expect("compiled Pad channel");
    assert!(
        pad_ch.sends.iter().any(|s| s.pre_fader && s.amount > 0.5),
        "FX aux send off Pad Reverb must lower onto Pad channel as a pre-fader send"
    );
    assert!(
        pad_ch
            .inserts
            .iter()
            .any(|fx| matches!(fx.kind, EffectKind::Chorus(_)))
            && pad_ch
                .inserts
                .iter()
                .any(|fx| matches!(fx.kind, EffectKind::Reverb(_))),
        "Encapsulated Pad Chorus & Pad Reverb must lower as post-sum channel inserts"
    );

    let (report, frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render song");
    // Intro bar 0 steps 0..12 sound; steps 13..16 decay due to `[0, 12)` breath window!
    let intro_body = stereo_rms(&frames, spf, 8 * spf);
    let drop_body = stereo_rms(&frames, 48 * spf + 200, 62 * spf);
    assert!(
        intro_body > 0.05 && drop_body > 0.05,
        "Intro and Drop must both render audible audio (intro={intro_body:.4}, drop={drop_body:.4})"
    );

    // Verify honest `RenderChannelReport` telemetry:
    // - Hall Return receives wet audio via pre-fader FX aux send from Pad Reverb!
    // - Pad channel has asymmetric L > R RMS from GroupOutputStage pan = -0.35 AND < 0.99 stereo correlation from Chorus/Reverb!
    let hall_report = report
        .channels
        .iter()
        .find(|c| c.name == "Hall Return")
        .expect("Hall Return channel report");
    assert!(
        hall_report.output_peak_hold[0].max(hall_report.output_peak_hold[1]) > 0.02
            && hall_report.output_rms[0] > 0.005,
        "Hall Return must receive wet audio from Pad Reverb aux send: {hall_report:?}"
    );
    let pad_report = report
        .channels
        .iter()
        .find(|c| c.name.contains("Pad"))
        .expect("Pad channel report");
    assert!(
        pad_report.output_rms[0] > pad_report.output_rms[1] * 1.15,
        "Pad GroupOutputStage pan=-0.35 must yield L > R RMS, got {:?}",
        pad_report.output_rms
    );
    assert!(
        pad_report.stereo_correlation > -1.0 && pad_report.stereo_correlation < 0.99,
        "Chorus + Reverb stereo width must yield honest correlation < 0.99, got {}",
        pad_report.stereo_correlation
    );

    // Finally, drop Pad GroupOutputStage gain to 0.0 and confirm pre-fader aux send STILL feeds Hall Return!
    project.graph.group_mut(pad_group).unwrap().output.gain = 0.0;
    let (pre_only_report, _) =
        render_graph_project_f32(&project, Vec::new(), sr).expect("render pre-fader only");
    let hall_pre = pre_only_report
        .channels
        .iter()
        .find(|c| c.name == "Hall Return")
        .expect("Hall Return report");
    let pad_muted_fader = pre_only_report
        .channels
        .iter()
        .find(|c| c.name.contains("Pad"))
        .expect("Pad channel report");
    assert!(
        pad_muted_fader.output_peak_hold[0] < 1e-6 && pad_muted_fader.output_peak_hold[1] < 1e-6,
        "Pad post-fader output must be silent at gain=0.0, got {:?}",
        pad_muted_fader.output_peak_hold
    );
    assert!(
        hall_pre.output_peak_hold[0].max(hall_pre.output_peak_hold[1]) > 0.02,
        "Pre-fader aux send off Pad Reverb must STILL drive Hall Return at Pad gain=0.0: {hall_pre:?}"
    );
}

#[test]
fn all_showcase_examples_and_fivefold_take_pass_signal_hygiene() {
    let root = common::repo_root();
    let groove_cfg = UserConfig {
        preset_dirs: vec![root.join("presets").to_string_lossy().into_owned()],
        ..UserConfig::default()
    };
    let grooves = FilterGrooveCatalog::discover(None, &groove_cfg);
    let ctx = cadence_core::eval::CompileContext::with_filter_grooves(&grooves);
    let sr = 48_000_u32;

    let showcases = [
        "examples/demo/project.json",
        "examples/shared-ground/project.json",
        "examples/midnight-pulse/project.json",
        "examples/iron-circuit/project.json",
        "examples/glass-cathedral/project.json",
        "examples/fivefold-live/project.json",
        "examples/material-lab/project.json",
    ];

    for rel_path in showcases {
        let abs_path = root.join(rel_path);
        let project =
            load_project(&abs_path).unwrap_or_else(|e| panic!("load showcase {rel_path}: {e:#}"));
        project
            .validate()
            .unwrap_or_else(|e| panic!("validate showcase {rel_path}: {e:#}"));
        let tail = match project.meta.end_rule {
            EndRule::Stop => TailExpectation::Decays,
            EndRule::Loop | EndRule::Continue => TailExpectation::Looping,
        };
        let project_dir = abs_path.parent().unwrap();
        let mut lib = SampleLibrary::from_roots(
            &[
                project_dir.to_path_buf(),
                root.join("factory-samples"),
                root.clone(),
            ],
            Some(&abs_path),
        );
        let load_report = load_graph_samples(&project, &mut lib);
        load_report
            .ensure_ready()
            .unwrap_or_else(|e| panic!("sample readiness for {rel_path}: {e:#}"));
        let plan =
            cadence_core::eval::compile_execution_plan_with_context(&project, None, sr, &ctx)
                .unwrap_or_else(|e| panic!("compile {rel_path}: {e:#}"));
        let report = cadence_engine::audio::render_plan_measure(&plan, load_report.bank, sr)
            .unwrap_or_else(|e| panic!("render {rel_path}: {e:#}"));
        assert_signal_hygiene(
            &HygieneExpectation {
                name: rel_path,
                tail,
            },
            &report,
        );
    }

    // Verify Fivefold Live recorded performance take replays and renders cleanly.
    let take_path = root.join("examples/fivefold-live/takes/set.take.jsonl");
    let take = Take::load(&take_path).expect("load fivefold-live take");
    let cfg = UserConfig {
        sample_dirs: vec![
            root.join("examples/fivefold-live")
                .to_string_lossy()
                .into_owned(),
            root.join("factory-samples").to_string_lossy().into_owned(),
        ],
        ..UserConfig::default()
    };
    let app =
        App::from_project_with_config((*take.header.project).clone(), cfg, Arc::new(CoreHostIo));
    let take_rep = render_take_measure(&take, 2, &app, sr).expect("render fivefold-live take");
    assert_signal_hygiene(
        &HygieneExpectation {
            name: "examples/fivefold-live/takes/set.take.jsonl",
            tail: TailExpectation::Looping,
        },
        &take_rep,
    );
}

#[test]
fn bus_owned_filter_drive_lofi_inserts_compile_without_spurious_voice_groups() {
    let mut project = Project::new("Owned Bus Inserts");
    let master = project.graph.master_bus_id().unwrap();
    let flt = add_node(
        &mut project,
        "Master Filter",
        NodeBody::Filter(FilterModule {
            cutoff_hz: 2_400.0,
            resonance: 0.25,
            ..FilterModule::default()
        }),
    );
    let drv = add_node(
        &mut project,
        "Master Drive",
        NodeBody::Drive(cadence_core::rack::DriveModule::default()),
    );
    if let Some(NodeBody::Bus(bus)) = project.graph.node_mut(master).map(|n| &mut n.body) {
        bus.inserts.push(flt);
        bus.inserts.push(drv);
    }
    project.validate().expect("valid project");
    let plan = compile_execution_plan(&project, 48_000).expect("compile plan");
    assert!(
        plan.score.instruments.is_empty(),
        "Bus-owned Filter/Drive inserts must NOT spawn voice instruments: {:?}",
        plan.score.instruments.len()
    );
    assert_eq!(
        plan.score.mixer.master.inserts.len(),
        2,
        "Master must receive both owned Filter and Drive inserts"
    );
}
