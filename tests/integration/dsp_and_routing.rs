//! Integration tests for synthesis/effect DSP routing on `cadence_core::graph::Project`:
//! FM audio-rate modulation, `Eq` frequency shaping, `SidechainTrig` bus ducking,
//! parallel `Limiter` lookahead PDC phase alignment, and `Section` `Δ` inheritance.

use crate::common::{self, add_node, wire_activate, wire_signal};
use cadence_core::{
    dsp::lin_to_db_f64,
    graph::{
        BusSpec, CombineMode, EuclidSpec, GroupScope, InPort, MacroSpec, NodeBody, NoteSpan,
        NotesSpec, OutPort, ParamId, ParamTarget, PitchSpec, Project, ScoreEdge, ScoreTransition,
        SectionDelta, SectionSpec, WireCurve, WirePayload,
    },
    mixer::{EqPatch, LimiterPatch},
    music::EndRule,
    rack::{EnvModule, FilterMode, FilterModule, PitchTracking, VcaModule, VcoModule, Waveform},
};
use cadence_engine::audio::render_graph_project_f32;
use std::collections::BTreeSet;

#[test]
fn fm_modulation_eq_high_shelf_and_sidechain_trig_ducking_shape_audio() {
    let sr = 24_000_u32;

    // 1. Audio-rate FM (`Mod VCO -> Carrier VCO.FmIn`) enriches sinusoidal spectrum (raises ZCR / harmonics)
    //    and `EqPatch` `+12 dB` high boost vs `-12 dB` cut alters treble energy.
    let render_fm_eq = |fm_amount: f32, high_db: f32| -> Vec<[f32; 2]> {
        let mut p = Project::new("FM & EQ");
        p.meta.bpm = 120.0;
        p.meta.end_rule = EndRule::Stop;
        let sec = p.start_section;
        let master = p.graph.master_bus_id().unwrap();
        if let Some(NodeBody::Section(s)) = p.graph.node_mut(sec).map(|n| &mut n.body) {
            s.bars = 1;
        }

        let mod_vco = add_node(
            &mut p,
            "Modulator",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                tune_semitones: 19.0, // 3:1 harmonic ratio above carrier
                level: 0.9,
                ..VcoModule::default()
            }),
        );
        let car_vco = add_node(
            &mut p,
            "Carrier",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                level: 0.6,
                ..VcoModule::default()
            }),
        );
        let env = add_node(
            &mut p,
            "Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 20.0,
                sustain: 1.0,
                ..EnvModule::default()
            }),
        );
        let vca = add_node(&mut p, "VCA", NodeBody::Vca(VcaModule::default()));
        p.graph
            .create_group(
                "FM Synth",
                GroupScope::poly_default(),
                BTreeSet::from([mod_vco, car_vco, env, vca]),
            )
            .unwrap();

        if fm_amount > 0.0 {
            p.graph
                .connect_wire(
                    (mod_vco, OutPort::Out),
                    (car_vco, InPort::FmIn),
                    WirePayload::Signal {
                        mode: CombineMode::Add,
                        amount: fm_amount,
                        range: None,
                        curve: WireCurve::Linear,
                    },
                )
                .unwrap();
        }
        let eq = add_node(
            &mut p,
            "Tone EQ",
            NodeBody::Eq(EqPatch {
                hpf_hz: 20.0,
                low_db: 0.0,
                mid_db: high_db,
                mid_hz: 3_200.0,
                mid_q: 0.7,
                high_db,
            }),
        );
        for (from, to) in [
            ((car_vco, OutPort::Out), (vca, InPort::AudioIn)),
            ((env, OutPort::Out), (vca, InPort::Cv)),
            ((vca, OutPort::Out), (eq, InPort::AudioIn)),
            ((eq, OutPort::Out), (master, InPort::AudioIn)),
        ] {
            wire_signal(&mut p, from, to);
        }

        let notes = add_node(
            &mut p,
            "Note",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(84))
                    .with_gate_steps(14.0)
                    .with_velocity(0.9)],
                ..NotesSpec::default()
            }),
        );
        wire_activate(&mut p, sec, notes);
        for osc in [mod_vco, car_vco] {
            wire_signal(&mut p, (notes, OutPort::Out), (osc, InPort::PitchCv));
        }
        wire_signal(&mut p, (notes, OutPort::Out), (env, InPort::TrigIn));

        render_graph_project_f32(&p, Vec::new(), sr).unwrap().1
    };

    let pure_sine = render_fm_eq(0.0, 0.0);
    let fm_rich = render_fm_eq(0.85, 0.0);
    let fm_boost = render_fm_eq(0.85, 12.0);
    let fm_cut = render_fm_eq(0.85, -12.0);

    assert!(
        common::zero_crossing_rate(&fm_rich, 2_000, 30_000)
            > common::zero_crossing_rate(&pure_sine, 2_000, 30_000) * 1.35,
        "FM modulation must introduce upper sidebands above pure carrier sine"
    );
    let boost_rms = common::stereo_rms(&fm_boost, 2_000, 30_000);
    let cut_rms = common::stereo_rms(&fm_cut, 2_000, 30_000);
    assert!(
        lin_to_db_f64(boost_rms / cut_rms) > 4.0,
        "EQ high_db +12 dB vs -12 dB must audibly boost FM sideband energy"
    );

    // 2. `Events -> Bus.SidechainTrig` ducks a sustained pad bus on beats 0 and 8!
    let mut duck_proj = Project::new("Sidechain Ducking");
    duck_proj.meta.bpm = 120.0; // 3_000 frames/step at 24 kHz
    duck_proj.meta.end_rule = EndRule::Stop;
    let sec = duck_proj.start_section;
    let master = duck_proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = duck_proj.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    let pad_vco = add_node(
        &mut duck_proj,
        "Pad",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 220.0,
            level: 0.6,
            ..VcoModule::default()
        }),
    );
    let pad_bus = add_node(
        &mut duck_proj,
        "Ducked Bus",
        NodeBody::Bus(BusSpec {
            gain: 0.9,
            duck_release_ms: 140.0,
            ..BusSpec::group()
        }),
    );
    let pulse = add_node(
        &mut duck_proj,
        "Duck Trigger",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 2, // steps 0 and 8
            steps: 16,
            rotate: 0,
            pitch: PitchSpec::Trigger,
            velocity: 1.0,
            accent: 0.0,
            gate: 1.0,
            ..EuclidSpec::default()
        }),
    );

    wire_signal(
        &mut duck_proj,
        (pad_vco, OutPort::Out),
        (pad_bus, InPort::AudioIn),
    );
    wire_signal(
        &mut duck_proj,
        (pad_bus, OutPort::Out),
        (master, InPort::AudioIn),
    );
    wire_activate(&mut duck_proj, sec, pulse);
    duck_proj
        .graph
        .connect_wire(
            (pulse, OutPort::Out),
            (pad_bus, InPort::SidechainTrig),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.95,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let (_, duck_frames) = render_graph_project_f32(&duck_proj, Vec::new(), sr).unwrap();
    let spf = 3_000_usize;
    let ducked_rms = common::stereo_rms(&duck_frames, 100, spf / 2);
    let recovered_rms = common::stereo_rms(&duck_frames, 5 * spf, 7 * spf);
    assert!(
        recovered_rms > ducked_rms * 2.0,
        "SidechainTrig must duck step 0 and recover by steps 5..7 (ducked={ducked_rms:.4}, recovered={recovered_rms:.4})"
    );
}

#[test]
fn parallel_limiter_pdc_alignment_and_section_delta_inheritance() {
    let sr = 24_000_u32;

    // 1. Parallel Limiter Lookahead PDC:
    //    Splitting a low-level sine into two parallel Group Buses — one dry (`0` latency), one through
    //    a `Limiter` (`ceiling_db = -0.1`, `input_drive_db = 0.0`, unity gain, lookahead latency > 0) —
    //    must align both branches in phase at Master (`+6.02 dB` sum, zero comb cancellation!).
    let mut pdc_proj = Project::new("Parallel PDC");
    pdc_proj.meta.bpm = 120.0;
    pdc_proj.meta.end_rule = EndRule::Stop;
    let sec = pdc_proj.start_section;
    let master = pdc_proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = pdc_proj.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    let sine_spec = VcoModule {
        waveform: Waveform::Sine,
        pitch_tracking: PitchTracking::Fixed,
        fixed_hz: 1_000.0, // 24 samples/cycle -> unaligned lookahead would cancel/comb!
        level: 0.25,
        ..VcoModule::default()
    };
    let vco_dry = add_node(&mut pdc_proj, "Dry Sine", NodeBody::Vco(sine_spec));
    let vco_lim = add_node(&mut pdc_proj, "Limited Sine", NodeBody::Vco(sine_spec));
    let dry_bus = add_node(&mut pdc_proj, "Dry Branch", NodeBody::Bus(BusSpec::group()));
    let lim_bus = add_node(&mut pdc_proj, "Lim Branch", NodeBody::Bus(BusSpec::group()));
    let lim = add_node(
        &mut pdc_proj,
        "Branch Limiter",
        NodeBody::Limiter(LimiterPatch {
            ceiling_db: -0.1,
            input_drive_db: 0.0,
            release_ms: 50.0,
            mix: 1.0,
        }),
    );

    for (from, to) in [
        ((vco_dry, OutPort::Out), (dry_bus, InPort::AudioIn)),
        ((vco_lim, OutPort::Out), (lim_bus, InPort::AudioIn)),
        ((dry_bus, OutPort::Out), (master, InPort::AudioIn)),
        ((lim_bus, OutPort::Out), (lim, InPort::AudioIn)),
        ((lim, OutPort::Out), (master, InPort::AudioIn)),
    ] {
        wire_signal(&mut pdc_proj, from, to);
    }

    let (_, both_frames) = render_graph_project_f32(&pdc_proj, Vec::new(), sr).unwrap();
    pdc_proj.graph.node_mut(vco_lim).unwrap().muted = true;
    let (_, single_frames) = render_graph_project_f32(&pdc_proj, Vec::new(), sr).unwrap();

    let rms_both = common::stereo_rms(&both_frames, 4_000, 30_000);
    let rms_single = common::stereo_rms(&single_frames, 4_000, 30_000);
    let sum_db = lin_to_db_f64(rms_both / rms_single);
    assert!(
        (sum_db - 6.02).abs() < 0.35,
        "PDC-compensated parallel Limiter + Dry branches must sum coherently at +6.02 dB (got {sum_db:+.2} dB)"
    );

    // 2. `Section` `Δ` inheritance (`Activate`, `Suppress`, `Swap`, `Pin`):
    let mut delta_proj = Project::new("Section Deltas");
    delta_proj.meta.bpm = 120.0;
    delta_proj.meta.end_rule = EndRule::Stop;
    let s1 = delta_proj.start_section;
    let d_master = delta_proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = delta_proj.graph.node_mut(s1).map(|n| &mut n.body) {
        s.bars = 1;
    }

    let synth_vco = add_node(&mut delta_proj, "Saw", NodeBody::Vco(VcoModule::default()));
    let synth_flt = add_node(
        &mut delta_proj,
        "LP",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 300.0,
            ..FilterModule::default()
        }),
    );
    let synth_env = add_node(&mut delta_proj, "Env", NodeBody::Env(EnvModule::default()));
    let synth_vca = add_node(&mut delta_proj, "VCA", NodeBody::Vca(VcaModule::default()));
    delta_proj
        .graph
        .create_group(
            "Lead",
            GroupScope::poly_default(),
            BTreeSet::from([synth_vco, synth_flt, synth_env, synth_vca]),
        )
        .unwrap();
    for (from, to) in [
        ((synth_vco, OutPort::Out), (synth_flt, InPort::AudioIn)),
        ((synth_flt, OutPort::Out), (synth_vca, InPort::AudioIn)),
        ((synth_env, OutPort::Out), (synth_vca, InPort::Cv)),
        ((synth_vca, OutPort::Out), (d_master, InPort::AudioIn)),
    ] {
        wire_signal(&mut delta_proj, from, to);
    }

    let mac = add_node(
        &mut delta_proj,
        "Brightness",
        NodeBody::Macro(MacroSpec {
            value: 0.0,
            bipolar: false,
        }),
    );
    delta_proj
        .graph
        .connect_wire(
            (mac, OutPort::Out),
            (synth_flt, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.75,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let make_motif = |midi: u8| {
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![NoteSpan::at_step(0, PitchSpec::Midi(midi))
                .with_gate_steps(12.0)
                .with_velocity(0.9)],
            ..NotesSpec::default()
        })
    };
    let pat_low = add_node(&mut delta_proj, "Low Motif", make_motif(48));
    let pat_high = add_node(&mut delta_proj, "High Motif", make_motif(72));

    wire_activate(&mut delta_proj, s1, pat_low);
    for pat in [pat_low, pat_high] {
        wire_signal(
            &mut delta_proj,
            (pat, OutPort::Out),
            (synth_vco, InPort::PitchCv),
        );
        wire_signal(
            &mut delta_proj,
            (pat, OutPort::Out),
            (synth_env, InPort::TrigIn),
        );
    }

    // Section 2 inherits `s1`, replaces `pat_low` with `pat_high`, and pins `Brightness` Macro to `1.0`;
    // Section 3 inherits `s2` and suppresses `pat_high` (silent break)!
    let s2 = add_node(
        &mut delta_proj,
        "Climax",
        NodeBody::Section(SectionSpec {
            bars: 1,
            base_section: Some(s1),
            deltas: vec![SectionDelta::pin(ParamTarget::node(mac, ParamId(0)), 1.0)],
            ..SectionSpec::default()
        }),
    );
    delta_proj
        .graph
        .upsert_activation_wire(
            s2,
            pat_low,
            cadence_core::graph::ActivationSpec::suppressed(),
        )
        .unwrap();
    delta_proj
        .graph
        .upsert_activation_wire(s2, pat_high, cadence_core::graph::ActivationSpec::full())
        .unwrap();
    let s3 = add_node(
        &mut delta_proj,
        "Silence",
        NodeBody::Section(SectionSpec {
            bars: 1,
            base_section: Some(s2),
            ..SectionSpec::default()
        }),
    );
    delta_proj
        .graph
        .upsert_activation_wire(
            s3,
            pat_high,
            cadence_core::graph::ActivationSpec::suppressed(),
        )
        .unwrap();

    let next_edge = WirePayload::Score(ScoreEdge {
        transition: ScoreTransition::Next,
        pickup_steps: 0,
    });
    delta_proj
        .graph
        .connect_wire((s1, OutPort::Out), (s2, InPort::ScoreIn), next_edge)
        .unwrap();
    delta_proj
        .graph
        .connect_wire((s2, OutPort::Out), (s3, InPort::ScoreIn), next_edge)
        .unwrap();

    let (_, d_frames) = render_graph_project_f32(&delta_proj, Vec::new(), sr).unwrap();
    let bar_len = 16 * 3_000_usize;
    let rms_s1 = common::stereo_rms(&d_frames, 1_000, bar_len - 4_000);
    let rms_s2 = common::stereo_rms(&d_frames, bar_len + 1_000, 2 * bar_len - 4_000);
    let rms_s3 = common::stereo_rms(&d_frames, 2 * bar_len + 6_000, 3 * bar_len - 1_000);
    let zcr_s1 = common::zero_crossing_rate(&d_frames, 1_000, bar_len - 8_000);
    let zcr_s2 = common::zero_crossing_rate(&d_frames, bar_len + 1_000, 2 * bar_len - 8_000);
    assert!(
        rms_s2 > rms_s1 * 1.2 && zcr_s2 > zcr_s1 * 2.5,
        "Section 2 Macro Pin=1.0 + Swap (C3->C5) must open filter & raise pitch above Section 1 (rms: {rms_s2:.4} vs {rms_s1:.4}, zcr: {zcr_s2:.4} vs {zcr_s1:.4})"
    );
    assert!(
        rms_s3 < 1e-4,
        "Section 3 Suppress delta must silence inherited pattern (got {rms_s3:.6})"
    );
}
