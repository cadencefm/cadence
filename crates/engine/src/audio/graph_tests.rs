//! End-to-end audio rendering, cross-port `PortMask` voice triggering, `Macro` inverse
//! fan-out, mixed-meter volta score walking, unified audition, `SampleBank` loading,
//! and real-time zero-allocation tests for `cadence_core::graph::Project`.

use super::engine::Engine;
use super::shared::Shared;
use super::*;
use crate::mix_engine::tests::assert_no_heap_operations;
use cadence_core::assets::load_graph_samples;
use cadence_core::dsp::AUDIO_SUB_BLOCK_FRAMES;
use cadence_core::eval::{
    compile_audition_plan, compile_audition_score, compile_execution_plan, walk_score,
    AUDITION_GATE_STEPS,
};
use cadence_core::graph::{
    BusSpec, CombineMode, EuclidSpec, GroupScope, InPort, MacroSpec, NodeBody, NoteSpan, NotesSpec,
    OutPort, ParamId, ParamTarget, PitchSpec, Project, ScoreEdge, ScoreTransition, SectionDelta,
    SectionSpec, WireCurve, WirePayload,
};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::rack::{
    EnvModule, FilterModule, ResonatorModule, SamplerModule, VcaModule, VcoModule, Waveform,
};
use cadence_core::sampler::SampleLibrary;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn window_rms(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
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

fn channel_rms(frames: &[[f32; 2]], ch: usize, start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|f| {
            let s = f64::from(f[ch]);
            s * s
        })
        .sum();
    (energy / (slice.len() as f64)).sqrt()
}

fn zero_crossing_rate(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.len() < 2 {
        return 0.0;
    }
    let mut crossings = 0usize;
    let mut prev = 0.5 * (slice[0][0] + slice[0][1]);
    for &[l, r] in &slice[1..] {
        let cur = 0.5 * (l + r);
        if (prev <= 0.0 && cur > 0.0) || (prev >= 0.0 && cur < 0.0) {
            crossings += 1;
        }
        prev = cur;
    }
    (crossings as f64) / ((slice.len() - 1) as f64)
}

#[test]
fn cross_port_pitch_and_trig_resonator_renders_pitch_shifts_without_false_retriggers_zero_alloc() {
    let sr = 48_000_u32;
    let mut project = Project::new("Cross-Port Modal");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");

    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 2; // 32 steps (6_000 frames/step at 120 BPM, 48 kHz)
    }

    // `Prog` feeds ONLY `Resonator.PitchCv`:
    // - step 0: C3 (MIDI 48)
    // - step 5: G3 (MIDI 55) — pitch-only step with NO Euclidean trigger!
    // - step 16: C5 (MIDI 72) — 2 octaves higher on the second bar!
    let prog = project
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
        .expect("prog");

    // `Euclid` feeds ONLY `Resonator.TrigIn`: 2 pulses across 16 steps -> steps 0, 8, 16, 24.
    let euclid = project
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
        .expect("euclid");

    let res = project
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
        .expect("resonator");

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
            (euclid, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act euclid");
    project
        .graph
        .connect_wire(
            (prog, OutPort::Out),
            (res, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .expect("pitch wire");
    project
        .graph
        .connect_wire(
            (euclid, OutPort::Out),
            (res, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .expect("trig wire");
    project
        .graph
        .connect_wire(
            (res, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("audio wire");

    let (report, frames) =
        render_graph_project_f32(&project, Vec::new(), sr).expect("render cross-port graph");
    let spf = 6_000_usize; // 120 BPM => 0.125 s/step * 48_000 Hz = 6_000 frames/step
    assert_eq!(frames.len(), 32 * spf);
    assert!(report.output.peak[0] > 0.02 && report.output.rms[0] > 0.002);

    // Step 0 strike produces audible modal energy, decaying smoothly across steps 1..5.
    let rms_step0 = window_rms(&frames, 0, spf);
    let rms_step4 = window_rms(&frames, 4 * spf, 5 * spf);
    let rms_step5_pitch_only = window_rms(&frames, 5 * spf, 6 * spf);
    let rms_step7 = window_rms(&frames, 7 * spf, 8 * spf);
    let rms_step8_trig_only = window_rms(&frames, 8 * spf, 9 * spf);

    assert!(
        rms_step0 > 0.005,
        "expected strong strike at step 0, got {rms_step0}"
    );
    assert!(
        rms_step5_pitch_only <= rms_step4 * 1.15,
        "PortMask::PitchOnly at step 5 must NOT fire a new strike burst (step4={rms_step4}, step5={rms_step5_pitch_only})"
    );
    assert!(
        rms_step8_trig_only > rms_step7 * 2.0 && rms_step8_trig_only > 0.005,
        "PortMask::TrigOnly at step 8 MUST re-excite the modal resonator (step7={rms_step7}, step8={rms_step8_trig_only})"
    );

    // Compare zero-crossing rate in modal tail after step 0 (C3 = 130.8 Hz) vs step 16 (C5 = 523.25 Hz).
    let zcr_c3 = zero_crossing_rate(&frames, spf / 2, 3 * spf);
    let zcr_c5 = zero_crossing_rate(&frames, 16 * spf + spf / 2, 19 * spf);
    assert!(
        zcr_c5 > zcr_c3 * 2.5,
        "C5 modal strike at step 16 must oscillate significantly faster than C3 at step 0 (zcr_c3={zcr_c3:.5}, zcr_c5={zcr_c5:.5})"
    );

    // Real-time zero-allocation proof across `PitchAndTrig`, `PitchOnly`, and `TrigOnly` steps.
    let plan = compile_execution_plan(&project, sr).expect("compile plan");
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(plan.score, Vec::new(), sr, Arc::clone(&shared));
    let mut block = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    engine.render_block(&mut block);
    assert_no_heap_operations(|| {
        for _ in 0..900 {
            engine.render_block(&mut block);
        }
    });
}

#[test]
fn macro_inverse_fanout_and_live_runtime_hotswap_drive_opposite_audio_changes() {
    let sr = 48_000_u32;
    let mut project = Project::new("Macro Inverse Fanout");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    // Two poly synth voices panned hard Left (Bus A) and hard Right (Bus B).
    let make_voice = |p: &mut Project, label: &str, pan: f32, init_gain: f32, cutoff: f32| {
        let vco = p
            .graph
            .insert_node(
                format!("{label} VCO"),
                NodeBody::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    level: 0.8,
                    ..VcoModule::default()
                }),
            )
            .expect("vco");
        let flt = p
            .graph
            .insert_node(
                format!("{label} Flt"),
                NodeBody::Filter(FilterModule {
                    cutoff_hz: cutoff,
                    resonance: 0.1,
                    ..FilterModule::default()
                }),
            )
            .expect("flt");
        let env = p
            .graph
            .insert_node(
                format!("{label} Env"),
                NodeBody::Env(EnvModule {
                    attack_ms: 2.0,
                    decay_ms: 100.0,
                    sustain: 0.9,
                    release_ms: 80.0,
                    ..EnvModule::default()
                }),
            )
            .expect("env");
        let vca = p
            .graph
            .insert_node(format!("{label} VCA"), NodeBody::Vca(VcaModule::default()))
            .expect("vca");
        p.graph
            .create_group(
                label,
                GroupScope::poly_default(),
                BTreeSet::from([vco, flt, env, vca]),
            )
            .expect("group");
        let bus = p
            .graph
            .insert_node(
                format!("{label} Bus"),
                NodeBody::Bus(BusSpec {
                    gain: init_gain,
                    pan,
                    ..BusSpec::group()
                }),
            )
            .expect("bus");
        p.graph
            .connect_wire(
                (vco, OutPort::Out),
                (flt, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("vco->flt");
        p.graph
            .connect_wire(
                (flt, OutPort::Out),
                (vca, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("flt->vca");
        p.graph
            .connect_wire(
                (env, OutPort::Out),
                (vca, InPort::Cv),
                WirePayload::signal_default(),
            )
            .expect("env->vca");
        p.graph
            .connect_wire(
                (vca, OutPort::Out),
                (bus, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("vca->bus");
        p.graph
            .connect_wire(
                (bus, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("bus->master");
        (vco, flt, bus)
    };

    // Bus A (Left) starts near-silent (gain = 0.005) & dark (220 Hz); Bus B (Right) starts at unity (gain = 1.0) & bright (8 kHz).
    let (vco_a, flt_a, bus_a) = make_voice(&mut project, "VoiceA", -1.0, 0.005, 220.0);
    let (vco_b, _flt_b, bus_b) = make_voice(&mut project, "VoiceB", 1.0, 1.0, 8_000.0);

    let notes = project
        .graph
        .insert_node(
            "Notes",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(55))
                    .with_gate_steps(14.0)
                    .with_velocity(0.9)],
                ..NotesSpec::default()
            }),
        )
        .expect("notes");
    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (notes, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act");
    project
        .graph
        .connect_wire(
            (notes, OutPort::Out),
            (vco_a, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .expect("n->a");
    project
        .graph
        .connect_wire(
            (notes, OutPort::Out),
            (vco_b, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .expect("n->b");

    // Single Macro fanning out positively to Bus A Gain + Filter A Cutoff and negatively to Bus B Gain!
    let mac = project
        .graph
        .insert_node(
            "Crossfade",
            NodeBody::Macro(MacroSpec {
                value: 0.0,
                bipolar: false,
            }),
        )
        .expect("macro");
    project
        .graph
        .connect_wire(
            (mac, OutPort::Out),
            (bus_a, InPort::Param(ParamId(0))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.75,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .expect("mac->bus_a");
    project
        .graph
        .connect_wire(
            (mac, OutPort::Out),
            (flt_a, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.75,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .expect("mac->flt_a");
    project
        .graph
        .connect_wire(
            (mac, OutPort::Out),
            (bus_b, InPort::Param(ParamId(0))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: -0.75,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .expect("mac->bus_b");

    // Render at Macro = 0.0: Right channel (Voice B) dominates, Left channel (Voice A) is quiet.
    let (_, frames_lo) = render_graph_project_f32(&project, Vec::new(), sr).expect("render lo");
    let lo_left = channel_rms(&frames_lo, 0, 2_000, 60_000);
    let lo_right = channel_rms(&frames_lo, 1, 2_000, 60_000);
    assert!(
        lo_right > 0.05 && lo_left < lo_right * 0.10,
        "at Macro=0.0 Right must dominate Left (L={lo_left:.5}, R={lo_right:.5})"
    );

    // Render at Macro = 1.0: Left channel (Voice A) surges & brightens, Right channel (Voice B) drops!
    if let Some(NodeBody::Macro(m)) = project.graph.node_mut(mac).map(|n| &mut n.body) {
        m.value = 1.0;
    }
    let (_, frames_hi) = render_graph_project_f32(&project, Vec::new(), sr).expect("render hi");
    let hi_left = channel_rms(&frames_hi, 0, 2_000, 60_000);
    let hi_right = channel_rms(&frames_hi, 1, 2_000, 60_000);
    assert!(
        hi_left > lo_left * 15.0 && hi_right < lo_right * 0.10 && hi_left > hi_right * 5.0,
        "at Macro=1.0 inverse fan-out must flip L/R balance (L: {lo_left:.5}->{hi_left:.5}, R: {lo_right:.5}->{hi_right:.5})"
    );

    // Also verify live `AudioRuntime::start_graph`, `replace_graph_project`, and `replace_graph_project_with_live`.
    let mut runtime = AudioRuntime::start_graph(&project, true).expect("start_graph silent");
    runtime
        .replace_graph_project(&project)
        .expect("replace_graph_project");
    let mut live_overrides = BTreeMap::new();
    live_overrides.insert(ParamTarget::node(mac, ParamId(0)), 0.5);
    runtime
        .replace_graph_project_with_live(&project, &live_overrides)
        .expect("replace_graph_project_with_live");
    runtime.shutdown();
}

#[test]
fn mixed_meter_volta_score_renders_exact_frame_count_and_delta_swaps_to_wav() {
    let sr = 48_000_u32;
    let mut project = Project::new("Mixed-Meter Volta");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let verse = project.start_section;
    let master = project.graph.master_bus_id().expect("master");

    if let Some(NodeBody::Section(s)) = project.graph.node_mut(verse).map(|n| &mut n.body) {
        s.bars = 1; // 4/4 => 16 steps @ 120 BPM
        s.bpm = Some(120.0);
        s.time_signature = Some(TimeSignature::COMMON);
    }

    let low_pat = project
        .graph
        .insert_node(
            "Verse Low",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: (0..4)
                    .map(|i| {
                        NoteSpan::at_step(i * 4, PitchSpec::Midi(48 + (i as u8) * 2))
                            .with_gate_steps(3.0)
                            .with_velocity(0.85)
                    })
                    .collect(),
                ..NotesSpec::default()
            }),
        )
        .expect("low pat");
    let high_pat = project
        .graph
        .insert_node(
            "Volta High",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: (0..3)
                    .map(|i| {
                        NoteSpan::at_step(i * 4, PitchSpec::Midi(72 + (i as u8) * 2))
                            .with_gate_steps(3.0)
                            .with_velocity(0.90)
                    })
                    .collect(),
                ..NotesSpec::default()
            }),
        )
        .expect("high pat");

    // Volta 1: 7/8 (14 steps) @ 140 BPM -> LoopBack(1) to Verse
    let volta1 = project
        .graph
        .insert_node(
            "Volta 1",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: Some(140.0),
                time_signature: Some(TimeSignature {
                    numerator: 7,
                    denominator: 8,
                }),
                scale: None,
                swing: None,
                base_section: Some(verse),
                deltas: Vec::new(),
                ..SectionSpec::default()
            }),
        )
        .expect("volta1");

    // Volta 2: 3/4 (12 steps) @ 100 BPM with 2-step pickup overlap and SectionDelta::Swap(low_pat -> high_pat)
    let volta2 = project
        .graph
        .insert_node(
            "Volta 2",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: Some(100.0),
                time_signature: Some(TimeSignature {
                    numerator: 3,
                    denominator: 4,
                }),
                scale: None,
                swing: None,
                base_section: Some(verse),
                deltas: vec![SectionDelta::Swap {
                    inherited: low_pat,
                    replacement: high_pat,
                }],
                ..SectionSpec::default()
            }),
        )
        .expect("volta2");

    let vco = project
        .graph
        .insert_node(
            "Lead VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.7,
                ..VcoModule::default()
            }),
        )
        .expect("vco");
    let env = project
        .graph
        .insert_node(
            "Lead Env",
            NodeBody::Env(EnvModule {
                attack_ms: 3.0,
                decay_ms: 120.0,
                sustain: 0.6,
                release_ms: 90.0,
                ..EnvModule::default()
            }),
        )
        .expect("env");
    let vca = project
        .graph
        .insert_node("Lead VCA", NodeBody::Vca(VcaModule::default()))
        .expect("vca");
    project
        .graph
        .create_group(
            "Lead",
            GroupScope::poly_default(),
            BTreeSet::from([vco, env, vca]),
        )
        .expect("group");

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
    project
        .graph
        .connect_wire(
            (verse, OutPort::Activate),
            (low_pat, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act low");
    project
        .graph
        .connect_wire(
            (low_pat, OutPort::Out),
            (vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .expect("low->vco");
    project
        .graph
        .connect_wire(
            (high_pat, OutPort::Out),
            (vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .expect("high->vco");

    project
        .graph
        .connect_wire(
            (verse, OutPort::Out),
            (volta1, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::volta(1)),
        )
        .expect("v->v1");
    project
        .graph
        .connect_wire(
            (volta1, OutPort::Out),
            (verse, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::LoopBack { repeats: 1 },
                pickup_steps: 0,
            }),
        )
        .expect("v1->v");
    project
        .graph
        .connect_wire(
            (verse, OutPort::Out),
            (volta2, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::VoltaPass { pass: 2 },
                pickup_steps: 2,
            }),
        )
        .expect("v->v2");

    let timeline = walk_score(&project).expect("walk_score");
    assert_eq!(timeline.spans.len(), 4);
    assert_eq!(timeline.total_steps, 16 + 14 + 16 + 12);
    assert_eq!(timeline.spans[3].start_step, 46);
    assert_eq!(timeline.spans[3].active_start_step, 44);

    let dir = tempfile::tempdir().expect("tempdir");
    let wav_path = dir.path().join("mixed_volta.wav");
    let wav_report =
        render_graph_project(&project, Vec::new(), &wav_path, sr).expect("render_graph_project");
    assert!(wav_path.is_file(), "expected rendered WAV file on disk");
    assert_eq!(wav_report.frames, timeline.total_frames(sr));
    assert!(
        wav_report.channels.iter().all(|c| !c.clipped),
        "mixed-meter render must not clip"
    );

    let (_, frames) = render_graph_project_f32(&project, Vec::new(), sr).expect("render f32");
    for (idx, span) in timeline.spans.iter().enumerate() {
        let f0 = timeline.bar_map.step_to_frame(span.start_step as f64, sr) as usize;
        let f1 = timeline.bar_map.step_to_frame(span.end_step as f64, sr) as usize;
        let span_rms = window_rms(&frames, f0, f1);
        assert!(
            span_rms > 0.01,
            "span #{idx} (section {:?}, steps {}..{}) must render audible audio, got rms={span_rms}",
            span.section_id,
            span.start_step,
            span.end_step
        );
    }
}

#[test]
fn audition_compiler_renders_synth_waveform_release_tail_and_loaded_graph_samples() {
    let sr = 48_000_u32;
    let mut project = Project::new("Audition & Samples");
    project.meta.bpm = 120.0;
    let master = project.graph.master_bus_id().expect("master");

    // 1. Poly synth with 320 ms release tail -> `compile_audition_plan` renders steady gate + decaying tail.
    let vco = project
        .graph
        .insert_node(
            "Synth VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.75,
                ..VcoModule::default()
            }),
        )
        .expect("vco");
    let env = project
        .graph
        .insert_node(
            "Synth Env",
            NodeBody::Env(EnvModule {
                attack_ms: 4.0,
                decay_ms: 120.0,
                sustain: 0.80,
                release_ms: 320.0,
                ..EnvModule::default()
            }),
        )
        .expect("env");
    let vca = project
        .graph
        .insert_node("Synth VCA", NodeBody::Vca(VcaModule::default()))
        .expect("vca");
    project
        .graph
        .create_group(
            "Pad",
            GroupScope::poly_default(),
            BTreeSet::from([vco, env, vca]),
        )
        .expect("group");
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

    let aud_plan = compile_audition_plan(&project, vco).expect("compile_audition_plan");
    assert_eq!(aud_plan.gate_steps, AUDITION_GATE_STEPS);
    assert!(aud_plan.release_tail_steps >= 4);

    let total_aud_steps = aud_plan.score.arrangement_steps() as u64;
    let (_, aud_frames) =
        render_schedule_f32(&[(0, &aud_plan.score)], 0, total_aud_steps, Vec::new(), sr)
            .expect("render synth audition");
    let spf = 6_000_usize;
    let gate_end = (AUDITION_GATE_STEPS as usize) * spf;
    let rms_sustain = window_rms(&aud_frames, spf, gate_end - spf / 2);
    let rms_release_start = window_rms(&aud_frames, gate_end + 256, gate_end + spf);
    let rms_tail_end = window_rms(
        &aud_frames,
        aud_frames.len().saturating_sub(spf),
        aud_frames.len(),
    );

    assert!(
        rms_sustain > 0.04,
        "audition gate window must produce strong synth waveform, got {rms_sustain}"
    );
    assert!(
        rms_release_start > 0.004 && rms_release_start < rms_sustain,
        "audition release tail must ring smoothly after gate-off (sustain={rms_sustain}, release_start={rms_release_start})"
    );
    assert!(
        rms_tail_end < rms_release_start * 0.15,
        "audition release tail must drain cleanly by end of window (release_start={rms_release_start}, tail_end={rms_tail_end})"
    );

    // 2. Synthetic WAV `Sampler` node loaded via `load_graph_samples` and auditioned via `compile_audition_score`.
    let dir = tempfile::tempdir().expect("tempdir");
    let sample_path = dir.path().join("tone_440.wav");
    let tone_f32: Vec<[f32; 2]> = (0..24_000)
        .map(|i| {
            let phase = (i as f64) * 440.0 / (sr as f64) * std::f64::consts::TAU;
            let s = (phase.sin() * 0.55) as f32;
            [s, s]
        })
        .collect();
    write_stereo_wav_16bit(&sample_path, sr, &tone_f32, false).expect("write synthetic wav");

    let smp_node = project
        .graph
        .insert_node(
            "Tone Sampler",
            NodeBody::Sampler(SamplerModule {
                path: Some("tone_440.wav".into()),
                root_midi: 69,
                level: 0.9,
                one_shot: false,
                ..SamplerModule::default()
            }),
        )
        .expect("sampler node");
    project
        .graph
        .connect_wire(
            (smp_node, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("sampler->master");

    let mut lib = SampleLibrary::from_roots_only(&[dir.path().to_path_buf()], None);
    let loaded = load_graph_samples(&project, &mut lib);
    assert!(
        loaded.issues.is_empty() && !loaded.bank.is_empty(),
        "load_graph_samples must populate SampleBank without issues: {:?}",
        loaded.issues
    );

    let smp_aud_score = compile_audition_score(&project, smp_node).expect("audition sampler");
    let smp_steps = smp_aud_score.arrangement_steps() as u64;
    let (smp_rep, _) = render_schedule_f32(&[(0, &smp_aud_score)], 0, smp_steps, loaded.bank, sr)
        .expect("render sampler audition");
    assert!(
        smp_rep.output.peak[0] > 0.10 && smp_rep.output.rms[0] > 0.01,
        "auditioned Sampler node must render non-silent pitched WAV audio: {:?}",
        smp_rep.output
    );
}

#[test]
fn stream_rhythmic_filter_trig_in_sweeps_cutoff_audibly_and_stays_rt_safe() {
    let sr = 48_000_u32;
    let spf = 6_000_usize; // 120 BPM @ 48 kHz = 6_000 frames/step
    let mut project = Project::new("Stream Rhythmic Filter TrigIn");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Stop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = project.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    // Continuous harmonic-rich Saw drone -> Group Bus -> Stream Filter (dark 140 Hz cutoff, +4.0 oct rhythmic env) -> Master.
    let vco = project
        .graph
        .insert_node(
            "Saw Drone",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                pitch_tracking: cadence_core::rack::PitchTracking::Fixed,
                fixed_hz: 660.0,
                level: 0.6,
                ..VcoModule::default()
            }),
        )
        .expect("vco");
    let bus = project
        .graph
        .insert_node("Drone Bus", NodeBody::Bus(BusSpec::group()))
        .expect("bus");
    let flt = project
        .graph
        .insert_node(
            "Stream Acid Filter",
            NodeBody::Filter(FilterModule {
                mode: cadence_core::rack::FilterMode::AcidLowPass,
                cutoff_hz: 140.0,
                resonance: 0.55,
                env_amount: 4.0,
                env_decay_ms: 80.0,
                ..FilterModule::default()
            }),
        )
        .expect("flt");

    // Normal trigger at step 0 (vel 0.65), silent steps 1..7, accented trigger at step 8 (vel 1.0)!
    let trigs = project
        .graph
        .insert_node(
            "Groove Trigs",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Trigger).with_velocity(0.65),
                    NoteSpan::at_step(8, PitchSpec::Trigger).with_velocity(1.0),
                ],
                ..NotesSpec::default()
            }),
        )
        .expect("trigs");

    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (trigs, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .expect("act");
    project
        .graph
        .connect_wire(
            (vco, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("vco->bus");
    project
        .graph
        .connect_wire(
            (bus, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("bus->flt");
    project
        .graph
        .connect_wire(
            (flt, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("flt->master");
    project
        .graph
        .connect_wire(
            (trigs, OutPort::Out),
            (flt, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .expect("trigs->flt");

    let (_, frames) =
        render_graph_project_f32(&project, Vec::new(), sr).expect("render stream filter");
    // Measure high-frequency slew (1st-difference RMS) on triggered step 0, decayed step 6, and accented step 8!
    let hf_energy = |start: usize, end: usize| -> f64 {
        let slice = &frames[start..end];
        let sum: f64 = slice
            .windows(2)
            .map(|w| {
                let d = f64::from(w[1][0] - w[0][0]);
                d * d
            })
            .sum();
        (sum / slice.len().max(1) as f64).sqrt()
    };
    let hf_step0 = hf_energy(64, spf / 2);
    let hf_step6_idle = hf_energy(6 * spf, 7 * spf);
    let hf_step8_accent = hf_energy(8 * spf + 64, 8 * spf + spf / 2);

    assert!(
        hf_step0 > hf_step6_idle * 4.0,
        "Events -> stream Filter.TrigIn must open cutoff brightly at step 0 vs decayed step 6 (step0={hf_step0:.5}, step6={hf_step6_idle:.5})"
    );
    assert!(
        hf_step8_accent > hf_step0 * 1.25,
        "Accented velocity=1.0 trigger at step 8 must sweep filter higher than unaccented step 0 (step8={hf_step8_accent:.5}, step0={hf_step0:.5})"
    );

    // Zero heap allocations on real-time audio path across all filter triggers.
    let plan = compile_execution_plan(&project, sr).expect("compile plan");
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(plan.score, Vec::new(), sr, Arc::clone(&shared));
    let mut block = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    engine.render_block(&mut block);
    assert_no_heap_operations(|| {
        for _ in 0..900 {
            engine.render_block(&mut block);
        }
    });
}
