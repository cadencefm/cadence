//! Comprehensive unit tests for `cadence_core::eval`: `ValueScale::Log`, `walk_score`,
//! mixed-meter `BarMap`, all 16 `TransformOp`s, `Macro` + `WireParam`, cross-port `PortMask`,
//! parallel `Limiter` PDC, sidechain ducking, and `compile_audition_score`.

use super::*;
use crate::dsp::limiter_lookahead_frames;
use crate::graph::{
    ActivationSpec, ArpMode, BusSpec, ChordVoicing, CombineMode, CurveClock, CurveDomain,
    CurvePoint, CurveSpec, EuclidSpec, EventRoute, GroupScope, InPort, MacroSpec, NodeBody,
    NoteSpan, NotesSpec, OutPort, ParamId, ParamTarget, PitchSpec, Project, ScaleSpec, ScoreEdge,
    SectionDelta, SectionSpec, SegmentShape, SplitSpec, TransformOp, TransposeMode, ValueScale,
    WireCurve, WirePayload, ACTIVATE_PARAM_PASS, ACTIVATE_PARAM_PHASE, ACTIVATE_PARAM_SUPPRESS,
    ACTIVATE_PARAM_TRANSPOSE, ACTIVATE_PARAM_WIN_END, ACTIVATE_PARAM_WIN_START, WIRE_PARAM_AMOUNT,
};
use crate::mixer::{CompressorPatch, LimiterPatch, ReverbPatch};
use crate::music::{EndRule, TimeSignature};
use crate::rack::{EnvModule, LfoModule, LfoShape, ResonatorModule, SamplerModule, VcoModule};
use crate::score::{PortMask, SIDECHAIN_ONLY_INST};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn value_scale_log_roundtrips_and_covers_all_wide_range_tapers() {
    let sc = ValueScale::Log {
        min: 1.0,
        max: 1_000.0,
        unit: "ms",
    };
    assert!((sc.denormalize(0.0) - 1.0).abs() < 1e-4);
    assert!((sc.denormalize(0.5) - 31.622_776).abs() < 1e-3);
    assert!((sc.denormalize(1.0) - 1_000.0).abs() < 1e-3);
    assert!((sc.normalize(31.622_776) - 0.5).abs() < 1e-4);
    let parsed = sc.parse("100 ms").unwrap();
    assert!((sc.denormalize(parsed) - 100.0).abs() < 1e-2);
    assert!(sc.nudge(0.5, 1, false) > 0.5);
    assert!(sc.format(0.5).ends_with("ms"));

    // Verify all 9 required wide-range non-Hz tapers use `ValueScale::Log`.
    let bodies_and_params: &[(NodeBody, &[u16])] = &[
        (NodeBody::Env(EnvModule::default()), &[1, 3, 5]),
        (NodeBody::Resonator(ResonatorModule::default()), &[6]),
        (NodeBody::Eq(Default::default()), &[4]),
        (NodeBody::Compressor(CompressorPatch::default()), &[1, 2, 3]),
        (NodeBody::Limiter(LimiterPatch::default()), &[2]),
    ];
    for (body, pids) in bodies_and_params {
        for &pid in *pids {
            let spec = body.param_spec(ParamId(pid)).expect("param spec exists");
            assert!(
                matches!(spec.scale, ValueScale::Log { .. }),
                "{} param {:?} should use ValueScale::Log, got {:?}",
                body.kind_label(),
                spec.name,
                spec.scale
            );
        }
    }
}

#[test]
fn walk_score_handles_mixed_meter_volta_loopback_pickup_and_deltas() {
    let mut proj = Project::new("Mixed Volta");
    let sec_a = proj.start_section;

    let n_base = proj
        .graph
        .insert_node("Base Riff", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let n_alt = proj
        .graph
        .insert_node("Alt Riff", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let n_extra = proj
        .graph
        .insert_node("Extra Perc", NodeBody::Euclidean(EuclidSpec::default()))
        .unwrap();
    let macro_id = proj
        .graph
        .insert_node(
            "Tone Macro",
            NodeBody::Macro(MacroSpec {
                value: 0.2,
                bipolar: false,
            }),
        )
        .unwrap();

    // Section A: 2 bars of 4/4 @ 120 BPM, activates n_base + n_extra.
    if let Some(NodeBody::Section(s)) = proj.graph.nodes.get_mut(&sec_a).map(|n| &mut n.body) {
        s.bars = 2;
        s.bpm = Some(120.0);
        s.time_signature = Some(TimeSignature::COMMON);
    }
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Activate),
            (n_base, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Activate),
            (n_extra, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();

    // Ending 1 (pass 1): 1 bar of 7/8 (14 sixteenth steps) @ 140 BPM, inherits A with Swap + Suppress + Pin,
    // loops back to A once (`LoopBack { repeats: 1 }`) with a 2-step pickup!
    let ts_7_8 = TimeSignature {
        numerator: 7,
        denominator: 8,
    };
    let end_1 = proj
        .graph
        .insert_node(
            "Volta 1",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: Some(140.0),
                time_signature: Some(ts_7_8),
                scale: None,
                swing: Some(0.12),
                base_section: Some(sec_a),
                deltas: vec![SectionDelta::Pin {
                    target: ParamTarget::node(macro_id, ParamId(0)),
                    norm: 0.85,
                }],
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .upsert_activation_wire(end_1, n_base, ActivationSpec::suppressed())
        .unwrap();
    proj.graph
        .upsert_activation_wire(end_1, n_alt, ActivationSpec::full())
        .unwrap();
    proj.graph
        .upsert_activation_wire(end_1, n_extra, ActivationSpec::suppressed())
        .unwrap();

    // Ending 2 (pass 2): 1 bar of 3/4 (12 sixteenth steps) @ 96 BPM with 2-step anacrusis pickup.
    let ts_3_4 = TimeSignature {
        numerator: 3,
        denominator: 4,
    };
    let end_2 = proj
        .graph
        .insert_node(
            "Volta 2",
            NodeBody::Section(SectionSpec {
                bars: 1,
                bpm: Some(96.0),
                time_signature: Some(ts_3_4),
                scale: Some(ScaleSpec::major(62)),
                swing: None,
                base_section: Some(sec_a),
                deltas: Vec::new(),
                ..SectionSpec::default()
            }),
        )
        .unwrap();

    proj.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (end_1, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::volta(1)),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (end_2, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::volta(2).with_pickup(2)),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (end_1, OutPort::Out),
            (sec_a, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::loop_back(1)),
        )
        .unwrap();

    let tl = walk_score(&proj).unwrap();
    // Unrolled order: A(pass 1/2, 2 bars=32 steps) -> End1(1/1, 1 bar=14 steps) -> A(pass 2/2, 2 bars=32 steps) -> End2(1/1, 1 bar=12 steps).
    assert_eq!(tl.spans.len(), 4);
    assert_eq!(tl.total_bars, 6);
    assert_eq!(tl.total_steps, 32 + 14 + 32 + 12);

    assert_eq!(
        (
            tl.spans[0].section_id,
            tl.spans[0].pass_index,
            tl.spans[0].pass_total
        ),
        (sec_a, 1, 2)
    );
    assert_eq!(
        (
            tl.spans[1].section_id,
            tl.spans[1].start_step,
            tl.spans[1].end_step
        ),
        (end_1, 32, 46)
    );
    assert!(tl.spans[1].active_nodes.contains(&n_alt));
    assert!(!tl.spans[1].active_nodes.contains(&n_base));
    assert!(!tl.spans[1].active_nodes.contains(&n_extra));
    assert_eq!(
        tl.spans[1]
            .pins
            .get(&ParamTarget::node(macro_id, ParamId(0)))
            .copied(),
        Some(0.85)
    );

    assert_eq!((tl.spans[2].section_id, tl.spans[2].pass_index), (sec_a, 2));
    assert_eq!(
        (
            tl.spans[3].section_id,
            tl.spans[3].start_step,
            tl.spans[3].active_start_step
        ),
        (end_2, 78, 76)
    );

    // Verify BarMap round-trips across mixed meters & tempos.
    let sr = 48_000;
    for step_int in [0_u64, 15, 32, 45, 60, 78, 89] {
        let (b, bt, st) = tl.bar_map.step_to_bar_beat_step(step_int);
        let back = tl.bar_map.bar_beat_step_to_step(b, bt, st as f64);
        assert!((back - (step_int as f64)).abs() < 1e-6);
        let step = step_int as f64 + 0.25;
        let f = tl.bar_map.step_to_frame(step, sr);
        let f_step = tl.bar_map.frame_to_step(f, sr);
        assert!((f_step - step).abs() < 0.02);
    }
}

#[test]
fn all_sixteen_transform_operators_evaluate_deterministically() {
    let mut proj = Project::new("Transform Algebra");
    let scale = ScaleSpec::minor(60);

    let main_notes = proj
        .graph
        .insert_node(
            "Main",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan {
                        start_tick: 24,
                        dur_tick: 480,
                        notes: vec![PitchSpec::Degree {
                            degree: 1,
                            accidental: 0,
                            octave: 0,
                            chord: ChordVoicing::Triad,
                        }],
                        velocity: 0.8,
                        probability: 1.0,
                        condition: None,
                        ratchet: 1,
                        slide: false,
                        tie_next: false,
                        tuplet_group: None,
                        locks: Vec::new(),
                    },
                    NoteSpan {
                        start_tick: 960,
                        dur_tick: 240,
                        notes: vec![PitchSpec::Degree {
                            degree: 3,
                            accidental: 0,
                            octave: 0,
                            chord: ChordVoicing::Single,
                        }],
                        velocity: 0.6,
                        probability: 1.0,
                        condition: None,
                        ratchet: 2,
                        slide: true,
                        tie_next: false,
                        tuplet_group: None,
                        locks: Vec::new(),
                    },
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    let side_gate = proj
        .graph
        .insert_node(
            "Mask Gate",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 2,
                steps: 8,
                rotate: 0,
                pitch: PitchSpec::Trigger,
                velocity: 1.0,
                accent: 0.0,
                gate: 2.0,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();

    let prog_curve = proj
        .graph
        .insert_node(
            "Harmony",
            NodeBody::Curve(CurveSpec {
                length_steps: 8,
                clock: CurveClock::Section,
                domain: CurveDomain::Degrees,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.0,
                        shape: SegmentShape::Hold,
                    },
                    CurvePoint {
                        step_pos: 4.0,
                        value: 4.0,
                        shape: SegmentShape::Hold,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();

    let shape_curve = proj
        .graph
        .insert_node(
            "Shape Curve",
            NodeBody::Curve(CurveSpec {
                length_steps: 8,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![CurvePoint {
                    step_pos: 0.0,
                    value: 0.5,
                    shape: SegmentShape::Hold,
                }],
                seed: None,
            }),
        )
        .unwrap();

    let env = EventEvalEnv {
        section_start_song_step: 0.0,
        bpm: 120.0,
        time_signature: TimeSignature::new(2, 4).unwrap(),
        scale: &scale,
        section_swing: 0.0,
        capo: 0,
        harmony_source: None,
        pins: None,
        live: None,
        active_nodes: None,
        section_bound_nodes: None,
        active_windows: None,
        mute_overrides: None,
        node_phase_offsets: None,
        node_transposes: None,
        solo_nodes: None,
        unmute_node: None,
        ancestor_activated: false,
    };

    // Exercise every single one of the 16 TransformOp variants!
    let unary_ops = vec![
        TransformOp::Transpose {
            mode: TransposeMode::Semitones,
            amount: 5,
        },
        TransformOp::Fold {
            low_midi: 60,
            high_midi: 67,
        },
        TransformOp::Arp {
            mode: ArpMode::Up,
            rate_div: 8,
            octaves: 2,
            gate: 0.75,
        },
        TransformOp::Velocity { scale: 0.75 },
        TransformOp::TimeScale { num: 2, den: 1 },
        TransformOp::Swing { amount: 0.2 },
        TransformOp::Rotate { steps: 2 },
        TransformOp::Reverse,
        TransformOp::Ratchet {
            count: 3,
            decay: -0.5,
        },
        TransformOp::Degrade {
            prob: 0.35,
            seed: 42,
        },
        TransformOp::Every {
            period: 2,
            cycle_hit: 2,
            op: Box::new(TransformOp::Transpose {
                mode: TransposeMode::Degrees,
                amount: 2,
            }),
        },
    ];

    for (idx, op) in unary_ops.into_iter().enumerate() {
        let tid = proj
            .graph
            .insert_node(format!("Unary {idx}"), NodeBody::Transform(op.clone()))
            .unwrap();
        proj.graph
            .connect_wire(
                (main_notes, OutPort::Out),
                (tid, InPort::MainIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        let evs_a = evaluate_events_window(&proj.graph, tid, &env, 0.0, 16.0).unwrap();
        let evs_b = evaluate_events_window(&proj.graph, tid, &env, 0.0, 16.0).unwrap();
        assert_eq!(evs_a, evs_b, "Determinism failed for {op:?}");
        assert!(!evs_a.is_empty(), "Expected non-empty events for {op:?}");
    }

    // Reverse involution: Reverse(Reverse(P)) == P on non-ratcheted step pattern!
    let simple = proj
        .graph
        .insert_node(
            "Simple",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(1, PitchSpec::Midi(60)),
                    NoteSpan::at_step(6, PitchSpec::Midi(67)),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let rev1 = proj
        .graph
        .insert_node("Rev1", NodeBody::Transform(TransformOp::Reverse))
        .unwrap();
    let rev2 = proj
        .graph
        .insert_node("Rev2", NodeBody::Transform(TransformOp::Reverse))
        .unwrap();
    proj.graph
        .connect_wire(
            (simple, OutPort::Out),
            (rev1, InPort::MainIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (rev1, OutPort::Out),
            (rev2, InPort::MainIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let base_evs = evaluate_events_window(&proj.graph, simple, &env, 0.0, 8.0).unwrap();
    let rev_rev_evs = evaluate_events_window(&proj.graph, rev2, &env, 0.0, 8.0).unwrap();
    assert_eq!(
        base_evs
            .iter()
            .map(|e| (e.step_pos, e.pitch.clone()))
            .collect::<Vec<_>>(),
        rev_rev_evs
            .iter()
            .map(|e| (e.step_pos, e.pitch.clone()))
            .collect::<Vec<_>>()
    );

    // Binary / Sidechain transforms: Follow(voice_lead=true), Mask, Shape, Concat, Stack.
    let follow_id = proj
        .graph
        .insert_node(
            "Follow VL",
            NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (main_notes, OutPort::Out),
            (follow_id, InPort::MainIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (prog_curve, OutPort::Out),
            (follow_id, InPort::SideIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let follow_evs = evaluate_events_window(&proj.graph, follow_id, &env, 0.0, 8.0).unwrap();
    assert!(!follow_evs.is_empty());

    let shape_id = proj
        .graph
        .insert_node("Shape", NodeBody::Transform(TransformOp::Shape))
        .unwrap();
    proj.graph
        .connect_wire(
            (main_notes, OutPort::Out),
            (shape_id, InPort::MainIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (shape_curve, OutPort::Out),
            (shape_id, InPort::SideIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let shaped = evaluate_events_window(&proj.graph, shape_id, &env, 0.0, 8.0).unwrap();
    assert!((shaped[0].velocity - 0.4).abs() < 1e-4);

    for (name, bin_op) in [
        ("Mask", TransformOp::Mask),
        ("Concat", TransformOp::Concat),
        ("Stack", TransformOp::Stack),
    ] {
        let bid = proj
            .graph
            .insert_node(name, NodeBody::Transform(bin_op))
            .unwrap();
        proj.graph
            .connect_wire(
                (main_notes, OutPort::Out),
                (bid, InPort::MainIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (side_gate, OutPort::Out),
                (bid, InPort::SideIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        let res = evaluate_events_window(&proj.graph, bid, &env, 0.0, 16.0).unwrap();
        assert!(!res.is_empty(), "{name} produced empty output");
    }
}

#[test]
fn compile_execution_plan_handles_cross_port_kit_macro_wireparam_sidechain_and_pdc() {
    let mut proj = Project::new("Full Compiler");
    let sec = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();

    // 1. Cross-port continuous Resonator: `Prog -> PitchCv` + `Euclid -> TrigIn`.
    let prog = proj
        .graph
        .insert_node(
            "Prog",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(60)),
                    NoteSpan::at_step(8, PitchSpec::Midi(67)),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let euclid = proj
        .graph
        .insert_node(
            "Euclid",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 3,
                steps: 16,
                rotate: 0,
                pitch: PitchSpec::Trigger,
                velocity: 0.9,
                accent: 0.0,
                gate: 1.0,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    let res = proj
        .graph
        .insert_node("Modal", NodeBody::Resonator(ResonatorModule::default()))
        .unwrap();

    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (prog, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (euclid, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (prog, OutPort::Out),
            (res, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (euclid, OutPort::Out),
            (res, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Parallel routing from `res`: dry -> `Master` AND parallel -> `Limiter -> Master`!
    let lim = proj
        .graph
        .insert_node("Par Limiter", NodeBody::Limiter(LimiterPatch::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (res, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (res, OutPort::Out),
            (lim, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lim, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // 2. Split kit with choke group + Macro inverse fan-out + LFO -> WireParam + SidechainTrig!
    let drum_split = proj
        .graph
        .insert_node("Drums Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let ch_hat = proj
        .graph
        .insert_node("CH", NodeBody::Noise(Default::default()))
        .unwrap();
    let oh_hat = proj
        .graph
        .insert_node("OH", NodeBody::Noise(Default::default()))
        .unwrap();
    let grp_bus = proj
        .graph
        .insert_node("Drum Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    proj.graph
        .connect_wire(
            (drum_split, OutPort::Out),
            (ch_hat, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(42).with_choke_group(Some(1))),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (drum_split, OutPort::Out),
            (oh_hat, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(46).with_choke_group(Some(1))),
        )
        .unwrap();
    let _kit = proj
        .graph
        .create_group(
            "Drums",
            GroupScope::Visual,
            BTreeSet::from([drum_split, ch_hat, oh_hat, grp_bus]),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (ch_hat, OutPort::Out),
            (grp_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (oh_hat, OutPort::Out),
            (grp_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (grp_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Pure sidechain trigger stream (`SIDECHAIN_ONLY_INST`) ducking `Drum Bus`.
    let sc_kick = proj
        .graph
        .insert_node(
            "SC Pulse",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 4,
                steps: 16,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (sc_kick, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sc_kick, OutPort::Out),
            (grp_bus, InPort::SidechainTrig),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Macro inverse fan-out + Lfo modulating Macro->Resonator wire `amount` (`WireParam`)!
    let mac = proj
        .graph
        .insert_node(
            "Morph",
            NodeBody::Macro(MacroSpec {
                value: 0.75,
                bipolar: false,
            }),
        )
        .unwrap();
    let lfo = proj
        .graph
        .insert_node(
            "Depth LFO",
            NodeBody::Lfo(LfoModule {
                shape: LfoShape::Sine,
                sync: true,
                division_steps: 16.0,
                bipolar: false,
                ..LfoModule::default()
            }),
        )
        .unwrap();
    let w_pos = proj
        .graph
        .connect_wire(
            (mac, OutPort::Out),
            (res, InPort::Param(ParamId(7))), // Brightness (+)
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.30,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (mac, OutPort::Out),
            (res, InPort::Param(ParamId(5))), // Structure (-)
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: -0.40,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lfo, OutPort::Out),
            (
                res,
                InPort::WireParam {
                    wire: w_pos,
                    param: WIRE_PARAM_AMOUNT,
                },
            ),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.50,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let sr = 48_000;
    let plan = compile_execution_plan(&proj, sr).unwrap();

    // Verify PDC latency from parallel Limiter branch!
    assert_eq!(plan.master_pdc_frames, limiter_lookahead_frames(sr as f64));

    // Verify step 0 has `PitchOnly` ordered strictly before `TrigOnly` on the Resonator!
    let step0 = plan.score.step_events(0);
    let pitch_idx = step0
        .iter()
        .position(|e| e.port_mask() == PortMask::PitchOnly)
        .expect("step 0 PitchOnly event");
    let trig_idx = step0
        .iter()
        .position(|e| e.port_mask() == PortMask::TrigOnly && e.inst_idx != SIDECHAIN_ONLY_INST)
        .expect("step 0 TrigOnly event");
    assert!(pitch_idx < trig_idx);

    // Step 8 has `PitchOnly` (MIDI 67) WITHOUT a `TrigOnly` hit on Resonator (3-in-16 hits 0, 6, 11)!
    let step8 = plan.score.step_events(8);
    assert!(step8
        .iter()
        .any(|e| e.port_mask() == PortMask::PitchOnly && e.midi == 67));
    assert!(!step8
        .iter()
        .any(|e| e.port_mask() == PortMask::TrigOnly && e.inst_idx != SIDECHAIN_ONLY_INST));

    // Sidechain duck registered & `SIDECHAIN_ONLY_INST` events scheduled!
    assert_eq!(plan.score.mixer.ducks.len(), 1);
    assert!(plan
        .score
        .events
        .iter()
        .any(|e| e.inst_idx == SIDECHAIN_ONLY_INST));

    // Dynamic `WireParam` modulation created a `ModLane` on Resonator Brightness, while static
    // inverse Structure modulation baked directly into Resonator!
    assert!(!plan.score.mod_lanes.is_empty());

    // LiveValue override updates Macro cleanly.
    let live = BTreeMap::from([(ParamTarget::node(mac, ParamId(0)), 1.0_f32)]);
    let plan_live = compile_execution_plan_with_live(&proj, Some(&live), sr).unwrap();
    assert_ne!(plan.score.instruments, plan_live.score.instruments);
}

#[test]
fn compile_audition_score_covers_sections_unconnected_events_synths_samplers_and_effects() {
    let mut proj = Project::new("Audition Suite");
    let master = proj.graph.master_bus_id().unwrap();

    // 1. Section audition -> EndRule::Loop.
    let sec_plan = compile_audition_plan(&proj, proj.start_section).unwrap();
    assert_eq!(sec_plan.score.end_rule, EndRule::Loop);

    // 2. Unconnected `Notes` generator -> default preview synth + non-empty events + EndRule::Loop.
    let orphan_notes = proj
        .graph
        .insert_node(
            "Orphan Arp",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(64))],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let ev_plan = compile_audition_plan(&proj, orphan_notes).unwrap();
    assert_eq!(ev_plan.score.end_rule, EndRule::Loop);
    assert!(!ev_plan.score.instruments.is_empty());
    assert!(!ev_plan.score.events.is_empty());

    // 3. Bare `Vco` -> steady gated `C3` (`48`) + release tail drain + EndRule::Stop.
    let bare_vco = proj
        .graph
        .insert_node("Bare VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let vco_plan = compile_audition_plan(&proj, bare_vco).unwrap();
    assert_eq!(vco_plan.score.end_rule, EndRule::Stop);
    assert_eq!(vco_plan.gate_steps, AUDITION_GATE_STEPS);
    assert!(vco_plan.release_tail_steps >= 8);
    assert!(vco_plan
        .score
        .step_events(0)
        .iter()
        .any(|e| e.midi == AUDITION_REFERENCE_MIDI));

    // 4. Bare `Sampler` -> uses `smp.root_midi` (`38`)!
    let smp = proj
        .graph
        .insert_node(
            "Snare Sampler",
            NodeBody::Sampler(SamplerModule {
                root_midi: 38,
                ..SamplerModule::default()
            }),
        )
        .unwrap();
    let smp_plan = compile_audition_plan(&proj, smp).unwrap();
    assert!(smp_plan.score.step_events(0).iter().any(|e| e.midi == 38));

    // 5. Bare studio `Reverb` -> injects reference synth -> Reverb -> Master + tail drain!
    let rvb = proj
        .graph
        .insert_node("Hall", NodeBody::Reverb(ReverbPatch::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (rvb, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let rvb_plan = compile_audition_plan(&proj, rvb).unwrap();
    assert_eq!(rvb_plan.score.end_rule, EndRule::Stop);
    assert!(rvb_plan.release_tail_steps >= 16);
}

#[test]
fn split_multizone_wiring_emits_single_event_per_hit_and_skips_unwired_pads() {
    let mut proj = Project::new("Split Multi-Zone Routing");
    let sec = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();

    let split = proj
        .graph
        .insert_node("Hat Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kick = proj
        .graph
        .insert_node("Kick", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let ch = proj
        .graph
        .insert_node("CH", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let oh = proj
        .graph
        .insert_node("OH", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();

    // `Hat Split` routes ONLY `CH` (42) and `OH` (46), NOT `Kick` (36).
    proj.graph
        .connect_wire(
            (split, OutPort::Out),
            (ch, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(42).with_choke_group(Some(1))),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (split, OutPort::Out),
            (oh, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(46).with_choke_group(Some(1))),
        )
        .unwrap();

    for n in [kick, ch, oh] {
        proj.graph
            .connect_wire(
                (n, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    let hat_pat = proj
        .graph
        .insert_node(
            "Hat Pat",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(46)),
                    NoteSpan::at_step(4, PitchSpec::Midi(42)),
                    NoteSpan::at_step(8, PitchSpec::Midi(36)), // unwired Kick pitch!
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (hat_pat, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (hat_pat, OutPort::Out),
            (split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();

    let score = compile_graph_project(&proj).unwrap();
    assert_eq!(score.step_events(0).len(), 1);
    assert_eq!(score.step_events(0)[0].midi, 46);
    assert_eq!(score.step_events(4).len(), 1);
    assert_eq!(score.step_events(4)[0].midi, 42);
    assert!(
        score.step_events(8).is_empty(),
        "note targeting unwired Split zone 36 must not emit a ScoreEvent"
    );
}

#[test]
fn events_audition_follows_transitive_transform_chains_and_mutes_unrelated_drones() {
    let mut proj = Project::new("Transitive Events Audition");
    let sec = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();

    let notes = proj
        .graph
        .insert_node(
            "Riff",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(48))],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let xpose = proj
        .graph
        .insert_node(
            "Octave Up",
            NodeBody::Transform(TransformOp::Transpose {
                amount: 12,
                mode: TransposeMode::Semitones,
            }),
        )
        .unwrap();
    let lead_vco = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let lead_env = proj
        .graph
        .insert_node("Lead Env", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let lead_vca = proj
        .graph
        .insert_node("Lead VCA", NodeBody::Vca(Default::default()))
        .unwrap();
    proj.graph
        .create_group(
            "Lead",
            GroupScope::poly_default(),
            BTreeSet::from([lead_vco, lead_env, lead_vca]),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lead_vco, OutPort::Out),
            (lead_vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lead_env, OutPort::Out),
            (lead_vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lead_vca, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Unrelated ungated continuous drone oscillator in the same project.
    let drone_vco = proj
        .graph
        .insert_node("Background Drone", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (drone_vco, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (notes, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (notes, OutPort::Out),
            (xpose, InPort::MainIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (xpose, OutPort::Out),
            (lead_vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Auditioning `notes` must traverse `notes -> xpose -> lead_vco` WITHOUT spawning a duplicate
    // Preview Synth, and must mute `drone_vco`'s mixer channel!
    let notes_aud = compile_audition_score(&proj, notes).unwrap();
    assert_eq!(
        notes_aud.instruments.len(),
        2,
        "must not inject duplicate Preview Synth when transitive Transform reaches Lead"
    );
    assert_eq!(notes_aud.step_events(0).len(), 1);
    assert_eq!(notes_aud.step_events(0)[0].midi, 60);
    let drone_inst = notes_aud
        .instruments
        .iter()
        .find(|i| i.name.contains("Drone"))
        .unwrap();
    assert!(
        notes_aud
            .mixer
            .flags
            .channel_muted(crate::mixer::ChannelRef::Channel(drone_inst.channel)),
        "unrelated ungated drone must be muted during Events audition"
    );

    // Auditioning `xpose` directly must activate upstream `notes` feeder and emit MIDI 60.
    let xpose_aud = compile_audition_score(&proj, xpose).unwrap();
    assert_eq!(xpose_aud.step_events(0).len(), 1);
    assert_eq!(xpose_aud.step_events(0)[0].midi, 60);
}

#[test]
fn full_24_member_zone_full_range_cables_and_20khz_studio_filter_lower_cleanly() {
    use crate::rack::{FilterModule, VcaModule};
    let mut proj = Project::new("Full Zone & Cable Range");
    let master = proj
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Bus(_)).then_some(id))
        .unwrap();

    // 24 user modules inside a single Poly voice group (+ 1 synthetic Out = 25 modules).
    let vco_carrier = proj
        .graph
        .insert_node("Carrier", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let vco_mod = proj
        .graph
        .insert_node("Modulator", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let flt = proj
        .graph
        .insert_node("Voice Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let env = proj
        .graph
        .insert_node("Mod Env", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let vca = proj
        .graph
        .insert_node("Out VCA", NodeBody::Vca(VcaModule::default()))
        .unwrap();

    let mut members = BTreeSet::from([vco_carrier, vco_mod, flt, env, vca]);
    for idx in 0..(crate::graph::MAX_ZONE_MEMBERS - members.len()) {
        let extra = proj
            .graph
            .insert_node(
                format!("Extra LFO {idx}"),
                NodeBody::Lfo(LfoModule::default()),
            )
            .unwrap();
        members.insert(extra);
    }
    assert_eq!(members.len(), 24);

    proj.graph
        .connect_wire(
            (vco_carrier, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (flt, OutPort::Out),
            (vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (env, OutPort::Out),
            (vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
    // Full-range cables: +48 st PitchCv (amount = 4.0), +6 oct Filter.Cv (amount = 3.0), +1.0 FmIn (amount = 3.0).
    proj.graph
        .connect_wire(
            (env, OutPort::Out),
            (vco_carrier, InPort::PitchCv),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 4.0,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (env, OutPort::Out),
            (flt, InPort::Cv),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 3.0,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco_mod, OutPort::Out),
            (vco_carrier, InPort::FmIn),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 3.0,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    proj.graph
        .create_group("Full 24 Rig", GroupScope::poly_default(), members)
        .unwrap();

    // Studio insert filter at 20,000 Hz ceiling between voice group and Master.
    let studio_flt = proj
        .graph
        .insert_node(
            "Studio Air Filter",
            NodeBody::Filter(FilterModule {
                cutoff_hz: 20_000.0,
                ..FilterModule::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vca, OutPort::Out),
            (studio_flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (studio_flt, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let plan = compile_execution_plan(&proj, 48_000).unwrap();
    assert_eq!(plan.score.instruments.len(), 1);
    let zone = &plan.score.instruments[0].rack.zones[0];
    assert_eq!(
        zone.modules.len(),
        25,
        "24 user modules + 1 synthetic Out must fit cleanly in MAX_MODULES_PER_ZONE"
    );

    let pitch_cable = zone
        .cables
        .iter()
        .find(|c| c.to_port == crate::rack::InPort::PitchCv)
        .unwrap();
    assert!((pitch_cable.amount - 48.0).abs() < 1e-5);

    let fm_cable = zone
        .cables
        .iter()
        .find(|c| c.to_port == crate::rack::InPort::FmIn)
        .unwrap();
    assert!((fm_cable.amount - 1.0).abs() < 1e-5);

    let flt_mid = zone
        .modules
        .iter()
        .find(|m| matches!(m.kind, crate::rack::ModuleKind::Filter(_)))
        .unwrap()
        .id;
    let flt_cv = zone
        .cables
        .iter()
        .find(|c| c.to_module == flt_mid && c.to_port == crate::rack::InPort::Cv)
        .unwrap();
    assert!((flt_cv.amount - 6.0).abs() < 1e-5);

    let (_, dev) = plan.score.find_device(1).expect("lowered studio Filter");
    match dev.kind {
        crate::mixer::EffectKind::Filter(p) => {
            assert!((p.cutoff_hz - 20_000.0).abs() < 1e-2, "got {}", p.cutoff_hz);
        }
        other => panic!("expected studio Filter, got {other:?}"),
    }
}

#[test]
fn split_event_route_validation_param_sculpting_and_audition() {
    use crate::graph::{
        EVENT_PARAM_CHOKE_GROUP, EVENT_PARAM_HIGH_MIDI, EVENT_PARAM_HIGH_VEL, EVENT_PARAM_LOW_MIDI,
        EVENT_PARAM_LOW_VEL, EVENT_PARAM_TRANSPOSE,
    };

    // 1. EventRoute bounds validation: invalid key/vel/choke/transpose rejected cleanly.
    let mut p = Project::new("Split Validation");
    let master = p.graph.master_bus_id().unwrap();
    let split = p
        .graph
        .insert_node("Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let bus = p
        .graph
        .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let vco = p
        .graph
        .insert_node("Pad", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let vca = p
        .graph
        .insert_node("VCA", NodeBody::Vca(crate::rack::VcaModule::default()))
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
            (vca, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    p.graph
        .connect_wire(
            (bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    // Non-Events port rejects WirePayload::Events.
    assert!(p
        .graph
        .connect_wire(
            (vco, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::events_default(),
        )
        .is_err());

    // Split.Out rejects non-Events Signal payload and invalid EventRoute bounds.
    assert!(p
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::signal_default(),
        )
        .is_err());
    for bad in [
        EventRoute {
            low_midi: 60,
            high_midi: 48,
            ..EventRoute::pass_through()
        },
        EventRoute {
            high_midi: 128,
            ..EventRoute::pass_through()
        },
        EventRoute {
            low_vel: 0.8,
            high_vel: 0.2,
            ..EventRoute::pass_through()
        },
        EventRoute {
            choke_group: Some(0),
            ..EventRoute::pass_through()
        },
        EventRoute {
            choke_group: Some(9),
            ..EventRoute::pass_through()
        },
        EventRoute {
            transpose: 49,
            ..EventRoute::pass_through()
        },
    ] {
        assert!(
            p.graph
                .connect_wire(
                    (split, OutPort::Out),
                    (vco, InPort::Events),
                    WirePayload::Events(bad),
                )
                .is_err(),
            "invalid EventRoute must be rejected: {bad:?}"
        );
    }

    // 2. Valid EventRoute wire exposes 6 sculptable ParamSpecs and roundtrips normalized writes.
    let wid = p
        .graph
        .connect_wire(
            (split, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
    {
        let w = p.graph.wire_mut(wid).unwrap();
        assert_eq!(w.param_specs().len(), 6);
        assert!(w.write_param_norm(EVENT_PARAM_LOW_MIDI, 48.0 / 127.0));
        assert!(w.write_param_norm(EVENT_PARAM_HIGH_MIDI, 60.0 / 127.0));
        assert!(w.write_param_norm(EVENT_PARAM_LOW_VEL, 0.25));
        assert!(w.write_param_norm(EVENT_PARAM_HIGH_VEL, 0.90));
        assert!(w.write_param_norm(EVENT_PARAM_CHOKE_GROUP, 2.0 / 8.0));
        assert!(w.write_param_norm(EVENT_PARAM_TRANSPOSE, 60.0 / 96.0)); // +12 semitones
        let WirePayload::Events(r) = w.payload else {
            panic!("expected WirePayload::Events");
        };
        assert_eq!(r.low_midi, 48);
        assert_eq!(r.high_midi, 60);
        assert!((r.low_vel - 0.25).abs() < 1e-4);
        assert!((r.high_vel - 0.90).abs() < 1e-4);
        assert_eq!(r.choke_group, Some(2));
        assert_eq!(r.transpose, 12);
        assert!((w.read_param_norm(EVENT_PARAM_CHOKE_GROUP).unwrap() - 2.0 / 8.0).abs() < 1e-4);
        assert!((w.read_param_norm(EVENT_PARAM_TRANSPOSE).unwrap() - 60.0 / 96.0).abs() < 1e-4);
    }

    // 3. Audition compiles cleanly on both `NodeBody::Split` and a `Visual` group wrapping it.
    let gid = p
        .graph
        .create_group(
            "Drum Kit",
            GroupScope::Visual,
            BTreeSet::from([split, bus, vco, vca]),
        )
        .unwrap();
    let split_aud = compile_audition_score(&p, split).expect("audition Split node");
    assert!(
        !split_aud.events.is_empty(),
        "auditioning Split node must schedule at least 1 preview hit"
    );
    let grp_aud = compile_group_audition_score(&p, gid).expect("audition Visual Split group");
    assert!(
        !grp_aud.events.is_empty(),
        "auditioning Visual group wrapping Split must schedule preview hits"
    );

    // 4. EventRoute `root_override` and `transpose` apply cleanly during score compilation.
    let sec = p.start_section;
    let pat = p
        .graph
        .insert_node(
            "Pat",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(52))
                    .with_gate_steps(1.0)
                    .with_velocity(0.7)],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    p.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (pat, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    p.graph
        .connect_wire(
            (pat, OutPort::Out),
            (split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    if let Some(w) = p.graph.wire_mut(wid) {
        w.payload = WirePayload::Events(EventRoute {
            low_midi: 48,
            high_midi: 60,
            root_override: Some(60),
            transpose: 7,
            ..EventRoute::pass_through()
        });
    }
    let plan =
        compile_execution_plan(&p, 48_000).expect("compile Split with root_override+transpose");
    let evs = plan.score.step_events(0);
    assert_eq!(evs.len(), 1);
    assert_eq!(
        evs[0].midi, 67,
        "root_override(60) + transpose(+7) = MIDI 67"
    );
}

#[test]
fn nonlinear_score_walk_unrolls_dal_segno_da_capo_to_coda_fine_and_rejects_cycles() {
    use crate::graph::demo::canonical_open_graph_project;

    // 1. Canonical demo unrolls into the exact 9-span nonlinear D.S. al Coda + Volta + LoopBack roadmap.
    let demo = canonical_open_graph_project();
    let tl = walk_score(&demo).expect("walk canonical demo");
    let names_and_passes: Vec<(&str, u16, u16)> = tl
        .spans
        .iter()
        .map(|s| (s.section_name.as_str(), s.pass_index, s.pass_total))
        .collect();
    assert_eq!(
        names_and_passes,
        vec![
            ("Intro", 1, 1),
            ("Verse", 1, 3),
            ("Turnaround", 1, 1),
            ("Verse", 2, 3),
            ("Chorus", 1, 2),
            ("Bridge Delta", 1, 1),
            ("Verse", 3, 3),
            ("Chorus", 2, 2),
            ("Coda", 1, 1),
        ]
    );
    assert_eq!(tl.total_bars, 9);
    // 8 bars of 4/4 (3840 ticks each) + 1 bar of 3/4 (2880 ticks on Bridge Delta)
    assert_eq!(tl.spans[5].length_ticks(), 2_880);
    assert_eq!(tl.spans[5].capo, 3);
    assert_eq!(tl.total_ticks, 8 * 3_840 + 2_880);
    assert!(tl.spans[1].is_segno);
    assert!(tl.spans[8].is_coda && tl.spans[8].is_fine);
    assert!(
        !tl.spans[1].active_parts.is_empty(),
        "Arrangement summary must enumerate active parts per span"
    );

    // 2. Da Capo al Fine: A -> B(Fine) -> C(DaCapo) unrolls A, B, C, A, B.
    let mut dc = Project::new("Da Capo al Fine");
    let sec_a = dc.start_section;
    dc.graph.node_mut(sec_a).unwrap().name = "A".into();
    let sec_b = dc
        .graph
        .insert_node(
            "B",
            NodeBody::Section(SectionSpec {
                bars: 1,
                is_fine: true,
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let sec_c = dc
        .graph
        .insert_node(
            "C",
            NodeBody::Section(SectionSpec {
                bars: 1,
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    dc.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();
    dc.graph
        .connect_wire(
            (sec_b, OutPort::Out),
            (sec_c, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();
    dc.graph
        .connect_wire(
            (sec_c, OutPort::Out),
            (sec_a, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::da_capo()),
        )
        .unwrap();
    let dc_tl = walk_score(&dc).expect("walk Da Capo al Fine");
    let dc_names: Vec<&str> = dc_tl
        .spans
        .iter()
        .map(|s| s.section_name.as_str())
        .collect();
    assert_eq!(dc_names, vec!["A", "B", "C", "A", "B"]);

    // 3. Unbounded `Next` cycle is rejected cleanly by walk_score.
    let mut cyc = Project::new("Cycle Guard");
    let s1 = cyc.start_section;
    let s2 = cyc
        .graph
        .insert_node("S2", NodeBody::Section(SectionSpec::default()))
        .unwrap();
    cyc.graph
        .connect_wire(
            (s1, OutPort::Out),
            (s2, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();
    cyc.graph
        .connect_wire(
            (s2, OutPort::Out),
            (s1, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();
    assert!(walk_score(&cyc).is_err());
}

#[test]
fn section_orchestration_spot_resolves_and_compiles_capo_phase_offset_and_transpose() {
    let mut proj = Project::new("Orchestration SPOT");
    let sec_a = proj.start_section;
    if let NodeBody::Section(s) = &mut proj.graph.node_mut(sec_a).unwrap().body {
        s.bars = 1;
    }
    let master = proj.graph.master_bus_id().unwrap();

    // Degree synth line + fixed-MIDI drum pad line.
    let mel = proj
        .graph
        .insert_node(
            "Melody",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::degree(1))],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let kick = proj
        .graph
        .insert_node(
            "Kick",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(36))],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let synth_vco = proj
        .graph
        .insert_node("Synth VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let kick_smp = proj
        .graph
        .insert_node(
            "Kick Pad",
            NodeBody::Sampler(SamplerModule {
                root_midi: 36,
                ..SamplerModule::default()
            }),
        )
        .unwrap();

    for (src, dst) in [(mel, synth_vco), (kick, kick_smp)] {
        proj.graph
            .connect_wire(
                (sec_a, OutPort::Activate),
                (src, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (src, OutPort::Out),
                (dst, InPort::Events),
                WirePayload::events_default(),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (dst, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    // Section B inherits A with Capo +3st, PhaseOffset(+2 steps) on Melody, and Transpose(+5st) on Melody.
    let sec_b = proj
        .graph
        .insert_node(
            "Bridge",
            NodeBody::Section(SectionSpec {
                bars: 1,
                capo: Some(3),
                base_section: Some(sec_a),
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .upsert_activation_wire(
            sec_b,
            mel,
            ActivationSpec::full().with_phase(2).with_transpose(5),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();

    let resolved_b = proj.resolve_section(sec_b).unwrap();
    assert_eq!(resolved_b.capo, 3);
    assert_eq!(resolved_b.phase_offsets.get(&mel), Some(&2));
    assert_eq!(resolved_b.transposes.get(&mel), Some(&5));

    let score = compile_graph_project(&proj).unwrap();
    // Section A downbeat (step 0): Melody degree 1 in C minor = MIDI 60, Kick = MIDI 36.
    let step0_midis: Vec<u8> = score.step_events(0).iter().map(|e| e.midi).collect();
    assert!(step0_midis.contains(&60));
    assert!(step0_midis.contains(&36));

    // Section B downbeat (step 16): Kick stays FIXED at MIDI 36 (unaffected by capo!),
    // while Melody shifted +2 steps (to step 18) and transposed by capo(+3) + delta(+5) = 68!
    let step16_midis: Vec<u8> = score.step_events(16).iter().map(|e| e.midi).collect();
    assert!(
        step16_midis.contains(&36),
        "Fixed MIDI drum pad must not shift under section capo"
    );
    assert!(
        !step16_midis.contains(&68),
        "PhaseOffset(+2) must shift Melody off step 16"
    );
    let step18_midis: Vec<u8> = score.step_events(18).iter().map(|e| e.midi).collect();
    assert!(
        step18_midis.contains(&68),
        "Melody in Bridge must land at step 18 with MIDI 60 + capo(3) + transpose(5) = 68, got {step18_midis:?}"
    );
}

#[test]
fn rational_960_ppq_polyphonic_chords_tuplets_ties_and_dynamic_meters() {
    use crate::graph::{TupletGroup, TICKS_PER_BEAT};

    let mut proj = Project::new("Rational 960 PPQ");
    let scale = ScaleSpec::major(60);

    // 1. Polyphonic chord + exact /3 triplet (320t) + exact /5 quintuplet (192t) + tie_next sustain merge.
    let chord_and_tie = proj
        .graph
        .insert_node(
            "ChordsAndTies",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::chord(
                        0,
                        TICKS_PER_BEAT,
                        vec![
                            PitchSpec::Midi(60),
                            PitchSpec::Midi(64),
                            PitchSpec::Midi(67),
                        ],
                    )
                    .with_tie(true),
                    NoteSpan::chord(
                        TICKS_PER_BEAT,
                        TICKS_PER_BEAT / 2,
                        vec![
                            PitchSpec::Midi(60),
                            PitchSpec::Midi(64),
                            PitchSpec::Midi(67),
                        ],
                    ),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    let tuplets = proj
        .graph
        .insert_node(
            "Tuplets",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    // Beat 1: exact /3 triplet (0, 320, 640 ticks)
                    NoteSpan::new(0, 320, PitchSpec::Midi(60)).with_tuplet(TupletGroup::triplet(0)),
                    NoteSpan::new(320, 320, PitchSpec::Midi(62))
                        .with_tuplet(TupletGroup::triplet(1)),
                    NoteSpan::new(640, 320, PitchSpec::Midi(64))
                        .with_tuplet(TupletGroup::triplet(2)),
                    // Beat 2: exact /5 quintuplet (960, 1152, 1344, 1536, 1728 ticks)
                    NoteSpan::new(960, 192, PitchSpec::Midi(65))
                        .with_tuplet(TupletGroup::quintuplet(0)),
                    NoteSpan::new(1152, 192, PitchSpec::Midi(67))
                        .with_tuplet(TupletGroup::quintuplet(1)),
                    NoteSpan::new(1344, 192, PitchSpec::Midi(69))
                        .with_tuplet(TupletGroup::quintuplet(2)),
                    NoteSpan::new(1536, 192, PitchSpec::Midi(71))
                        .with_tuplet(TupletGroup::quintuplet(3)),
                    NoteSpan::new(1728, 192, PitchSpec::Midi(72))
                        .with_tuplet(TupletGroup::quintuplet(4)),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    let env_4_4 = EventEvalEnv {
        section_start_song_step: 0.0,
        bpm: 120.0,
        time_signature: TimeSignature::COMMON,
        scale: &scale,
        section_swing: 0.0,
        capo: 0,
        harmony_source: None,
        pins: None,
        live: None,
        active_nodes: None,
        section_bound_nodes: None,
        active_windows: None,
        mute_overrides: None,
        node_phase_offsets: None,
        node_transposes: None,
        solo_nodes: None,
        unmute_node: None,
        ancestor_activated: false,
    };

    // Tied polyphonic chord merges into 1 onset with combined duration (960 + 480 = 1440t = 6.0 steps).
    let ct_evs = evaluate_events_window(&proj.graph, chord_and_tie, &env_4_4, 0.0, 16.0).unwrap();
    assert_eq!(
        ct_evs.len(),
        1,
        "tie_next must merge contiguous matching chords into 1 onset"
    );
    assert!((ct_evs[0].gate - 6.0).abs() < 1e-4);
    assert_eq!(
        ct_evs[0].pitch.resolve_tones(&scale, 0),
        Some(vec![60, 64, 67])
    );

    // Tuplet positions match exact rational 960 PPQ step ratios.
    let tup_evs = evaluate_events_window(&proj.graph, tuplets, &env_4_4, 0.0, 8.0).unwrap();
    assert_eq!(tup_evs.len(), 8);
    assert!((tup_evs[1].step_pos - (4.0 / 3.0)).abs() < 1e-6);
    assert!((tup_evs[2].step_pos - (8.0 / 3.0)).abs() < 1e-6);
    assert!((tup_evs[4].step_pos - 4.8).abs() < 1e-6);
    assert!((tup_evs[7].step_pos - 7.2).abs() < 1e-6);

    // Dynamic meter wrapping: 7/8 = 3360 ticks = 14 steps (never hardcoded 3840!).
    let ts_7_8 = TimeSignature::new(7, 8).unwrap();
    let ts_5_4 = TimeSignature::new(5, 4).unwrap();
    assert!(
        (event_node_period_steps_in(&proj.graph, chord_and_tie, ts_7_8).unwrap() - 14.0).abs()
            < 1e-6
    );
    assert!(
        (event_node_period_steps_in(&proj.graph, chord_and_tie, ts_5_4).unwrap() - 20.0).abs()
            < 1e-6
    );

    let env_7_8 = EventEvalEnv {
        time_signature: ts_7_8,
        ..env_4_4
    };
    let evs_7_8 = evaluate_events_window(&proj.graph, chord_and_tie, &env_7_8, 0.0, 28.0).unwrap();
    assert_eq!(evs_7_8.len(), 2);
    assert!((evs_7_8[0].step_pos - 0.0).abs() < 1e-6);
    assert!((evs_7_8[1].step_pos - 14.0).abs() < 1e-6);
}

#[test]
fn rhythmic_stream_filter_lowering_bus_duck_depth_and_sampler_frame_scaling() {
    use crate::mixer::{EffectKind, EffectParam, MixerParamTarget};
    use crate::rack::{FilterModule, ModuleParam, SamplerParams};
    use crate::score::{FILTER_TRIG_LANE_BIT, SIDECHAIN_ONLY_INST};

    let mut proj = Project::new("Stream Filter & Sampler Scaling");
    let sec = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = proj.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }

    // 1. Stream Filter fed by a Group Bus with BOTH ungrouped LFO -> Cv AND Events -> TrigIn
    //    must remain a stream mixer insert (never absorbed into a voice) and lower rhythmic groove params + triggers.
    let vco = proj
        .graph
        .insert_node("Drone", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let bus = proj
        .graph
        .insert_node(
            "Synth Bus",
            NodeBody::Bus(BusSpec {
                duck_depth: 0.42,
                ..BusSpec::group()
            }),
        )
        .unwrap();
    let flt = proj
        .graph
        .insert_node(
            "Groove Filter",
            NodeBody::Filter(FilterModule {
                cutoff_hz: 320.0,
                resonance: 0.4,
                env_pattern: 5,
                env_amount: 2.5,
                env_decay_ms: 180.0,
                ..FilterModule::default()
            }),
        )
        .unwrap();
    let lfo = proj
        .graph
        .insert_node("Cutoff LFO", NodeBody::Lfo(LfoModule::default()))
        .unwrap();
    let trig_notes = proj
        .graph
        .insert_node(
            "Filter Trigs",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Trigger).with_velocity(0.75),
                    NoteSpan::at_step(6, PitchSpec::Trigger).with_velocity(1.0),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let mod_curve = proj
        .graph
        .insert_node(
            "Env Sweep",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.5,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 16.0,
                        value: 1.0,
                        shape: SegmentShape::Linear,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();

    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (trig_notes, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (lfo, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (mod_curve, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (bus, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (flt, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lfo, OutPort::Out),
            (flt, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (trig_notes, OutPort::Out),
            (flt, InPort::TrigIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (trig_notes, OutPort::Out),
            (bus, InPort::SidechainTrig),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (mod_curve, OutPort::Out),
            (flt, InPort::Param(FilterModule::PARAM_ENV_AMOUNT)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.25,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (mod_curve, OutPort::Out),
            (flt, InPort::Param(FilterModule::PARAM_ENV_DECAY)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.20,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    // 2. Sampler exact frame modulation + per-note lock scaling (`SAMPLER_PARAM_MAX_FRAMES = 1 << 24`)
    //    for a short 4_800-frame asset: frame 1_200 -> 2_400 ramp and per-note lock at frame 3_600 roundtrip bit-exactly!
    let smp = proj
        .graph
        .insert_node("Chop", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let start_spec = NodeBody::Sampler(SamplerModule::default())
        .param_spec(SamplerModule::PARAM_START)
        .unwrap();
    let loop_end_spec = NodeBody::Sampler(SamplerModule::default())
        .param_spec(SamplerModule::PARAM_LOOP_END)
        .unwrap();
    let norm_1200 = start_spec.normalize(1_200.0);
    let norm_2400 = start_spec.normalize(2_400.0);
    let norm_3600 = loop_end_spec.normalize(3_600.0);

    let smp_curve = proj
        .graph
        .insert_node(
            "Frame Sweep",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: norm_1200,
                        shape: SegmentShape::Hold,
                    },
                    CurvePoint {
                        step_pos: 8.0,
                        value: norm_2400,
                        shape: SegmentShape::Hold,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();
    let mut smp_hit = NoteSpan::at_step(0, PitchSpec::Midi(60));
    smp_hit.locks.push((
        ParamTarget::node(smp, SamplerModule::PARAM_LOOP_END),
        norm_3600,
    ));
    let smp_notes = proj
        .graph
        .insert_node(
            "Chop Notes",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![smp_hit],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (smp_curve, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (smp_notes, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (smp_notes, OutPort::Out),
            (smp, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (smp_curve, OutPort::Out),
            (smp, InPort::Param(SamplerModule::PARAM_START)),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 1.0,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (smp, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let plan = compile_execution_plan(&proj, 48_000).expect("compile rhythmic stream filter plan");

    // Verify stream Filter insert carries lowered rhythmic groove fields + TriggerTrack + EnvAmount/EnvDecay automation.
    let flt_dev = plan
        .score
        .mixer
        .channels
        .iter()
        .flat_map(|ch| ch.inserts.iter())
        .chain(plan.score.mixer.master.inserts.iter())
        .find(|fx| matches!(fx.kind, EffectKind::Filter(_)))
        .expect("stream Filter lowered to mixer insert");
    match &flt_dev.kind {
        EffectKind::Filter(fp) => {
            assert_eq!(fp.env_pattern, 5);
            assert!(
                fp.env_decay_ms > 250.0 && fp.env_decay_ms < 320.0,
                "Macro (0.5 * 0.20 = +0.10 norm) must elevate lowered env_decay_ms above 180 ms, got {}",
                fp.env_decay_ms
            );
            assert_eq!(fp.env_node_id, Some(trig_notes.get()));
        }
        other => panic!("expected Filter insert, got {other:?}"),
    }
    assert!(
        plan.score
            .mixer
            .filter_env_triggers
            .iter()
            .any(|(id, _)| *id == flt_dev.id),
        "stream Filter.TrigIn must populate mixer.filter_env_triggers"
    );
    let trig_lane = FILTER_TRIG_LANE_BIT | flt_dev.id;
    assert!(
        plan.score
            .step_events(0)
            .iter()
            .any(|e| e.inst_idx == SIDECHAIN_ONLY_INST && e.lane_id == Some(trig_lane)),
        "stream Filter.TrigIn must emit sample-accurate ScoreEvent at step 0"
    );
    assert!(
        plan.score
            .step_events(6)
            .iter()
            .any(|e| e.inst_idx == SIDECHAIN_ONLY_INST && e.lane_id == Some(trig_lane)),
        "stream Filter.TrigIn must emit sample-accurate ScoreEvent at step 6"
    );
    assert!(plan.score.mixer.automations.iter().any(|a| matches!(
        a.target,
        MixerParamTarget::Device {
            param: EffectParam::EnvAmount,
            ..
        }
    )));
    assert!(plan.score.mixer.automations.iter().any(|a| matches!(
        a.target,
        MixerParamTarget::Device {
            param: EffectParam::EnvDecay,
            ..
        }
    )));

    // Verify configurable BusSpec.duck_depth (0.42) lowered onto mixer.ducks!
    assert!(
        plan.score
            .mixer
            .ducks
            .iter()
            .any(|d| (d.depth - 0.42).abs() < 1e-4),
        "Events -> Bus.SidechainTrig must use BusSpec.duck_depth (0.42), got {:?}",
        plan.score.mixer.ducks
    );

    // Verify Sampler ModLane (1_200 -> 2_400 frames) and ParamLock (3_600 frames) roundtrip bit-exactly on a 4_800-frame sample!
    let smp_lane = plan
        .score
        .mod_lanes
        .iter()
        .find(|l| {
            matches!(
                l.target,
                crate::rack::InstrumentParam::Module {
                    param: ModuleParam::SampleStart,
                    ..
                }
            )
        })
        .expect("Sampler SampleStart ModLane");
    let mut rt_smp = SamplerParams::from_module(&SamplerModule::default());
    rt_smp.write_normalized(ModuleParam::SampleStart, smp_lane.values[0], 4_800);
    assert_eq!(rt_smp.sample_start, 1_200);
    rt_smp.write_normalized(ModuleParam::SampleStart, smp_lane.values[8], 4_800);
    assert_eq!(rt_smp.sample_start, 2_400);

    let smp_lock = plan
        .score
        .locks
        .iter()
        .find(|l| {
            matches!(
                l.target,
                crate::rack::InstrumentParam::Module {
                    param: ModuleParam::LoopEnd,
                    ..
                }
            )
        })
        .expect("Sampler LoopEnd ParamLock");
    rt_smp.write_normalized(ModuleParam::LoopEnd, smp_lock.value, 4_800);
    assert_eq!(rt_smp.loop_end, 3_600);
}

#[test]
fn phrase_clock_song_step_conditions_subsection_windows_and_multi_side_lcm() {
    use crate::graph::PhraseClock;
    use crate::music::StepCondition;

    let mut proj = Project::new("Polymetric & Sub-Section Windows");
    let sec_a = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = proj.graph.node_mut(sec_a).map(|n| &mut n.body) {
        s.bars = 1; // 16 steps
    }
    let sec_b = proj
        .graph
        .insert_node(
            "Section B",
            NodeBody::Section(SectionSpec {
                bars: 1, // steps 16..32
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();

    // 1. 5-step Euclidean with PhraseClock::Song continues across step 16 (`0, 5, 10, 15, 20, 25, 30` — NO reset hit at 16!).
    let song_euclid = proj
        .graph
        .insert_node(
            "Canon 5",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 1,
                steps: 5,
                rotate: 0,
                pitch: PitchSpec::Midi(60),
                velocity: 0.9,
                accent: 0.0,
                gate: 1.0,
                clock: PhraseClock::Song,
            }),
        )
        .unwrap();

    // 2. 1-bar NotesSpec with StepCondition 2:2 on step 2 (fires only on even passes -> pass 2 in Section B under Song clock!).
    let mut cond_note = NoteSpan::at_step(2, PitchSpec::Midi(72));
    cond_note.condition = Some(StepCondition { turn: 2, every: 2 });
    let song_notes = proj
        .graph
        .insert_node(
            "Conditional Riff",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![cond_note],
                clock: PhraseClock::Song,
            }),
        )
        .unwrap();

    // 3. Sub-section active window `[0, 12)` in Section B restricts `windowed_pulses` (every 4 steps) to steps 16, 20, 24 (dropping 28!).
    let windowed_pulses = proj
        .graph
        .insert_node(
            "Pre-Drop Hats",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 4,
                steps: 16,
                rotate: 0,
                pitch: PitchSpec::Midi(84),
                velocity: 0.8,
                accent: 0.0,
                gate: 0.5,
                clock: PhraseClock::Section,
            }),
        )
        .unwrap();
    // Wire Section B -> windowed_pulses via Activate(window: (0, 12)).
    proj.graph
        .upsert_activation_wire(
            sec_b,
            windowed_pulses,
            ActivationSpec::full().with_window(0, 12),
        )
        .unwrap();

    let vco = proj
        .graph
        .insert_node("Lead", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    for s in [sec_a, sec_b] {
        for gen in [song_euclid, song_notes] {
            proj.graph
                .connect_wire(
                    (s, OutPort::Activate),
                    (gen, InPort::ScoreActivate),
                    WirePayload::activate_default(),
                )
                .unwrap();
        }
    }
    // Windowed activation wire for `windowed_pulses` was already attached above.
    for gen in [song_euclid, song_notes, windowed_pulses] {
        proj.graph
            .connect_wire(
                (gen, OutPort::Out),
                (vco, InPort::Events),
                WirePayload::events_default(),
            )
            .unwrap();
    }

    let score = compile_graph_project(&proj).expect("compile Song clock + window score");
    let steps_for_midi = |m: u8| -> Vec<u64> {
        (0..32)
            .filter(|&st| score.step_events(st).iter().any(|e| e.midi == m))
            .collect()
    };
    assert_eq!(
        steps_for_midi(60),
        vec![0, 5, 10, 15, 20, 25, 30],
        "PhraseClock::Song 5-step Euclidean must continue phase across section boundary without resetting at step 16"
    );
    assert_eq!(
        steps_for_midi(72),
        vec![18],
        "StepCondition 2:2 under PhraseClock::Song must skip pass 1 (step 2) and fire on pass 2 (step 18)"
    );
    assert_eq!(
        steps_for_midi(84),
        vec![16, 20, 24],
        "SectionDelta::Activate window (0, 12) in Section B must silence step 28 (section step 12)"
    );

    // 4. Multi-SideIn `Stack` and `Mask` fold `lcm_period` across all unmuted `SideIn` wires (3, 4, 5 -> 60).
    let p3 = proj
        .graph
        .insert_node(
            "P3",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 1,
                steps: 3,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    let p4 = proj
        .graph
        .insert_node(
            "P4",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 1,
                steps: 4,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    let p5 = proj
        .graph
        .insert_node(
            "P5",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 1,
                steps: 5,
                ..EuclidSpec::default()
            }),
        )
        .unwrap();
    for (name, op) in [
        ("MultiStack", TransformOp::Stack),
        ("MultiMask", TransformOp::Mask),
    ] {
        let tx = proj
            .graph
            .insert_node(name, NodeBody::Transform(op))
            .unwrap();
        proj.graph
            .connect_wire(
                (p3, OutPort::Out),
                (tx, InPort::MainIn),
                WirePayload::events_default(),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (p4, OutPort::Out),
                (tx, InPort::SideIn),
                WirePayload::events_default(),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (p5, OutPort::Out),
                (tx, InPort::SideIn),
                WirePayload::events_default(),
            )
            .unwrap();
        let lcm = event_node_period_steps_in(&proj.graph, tx, TimeSignature::COMMON).unwrap();
        assert!(
            (lcm - 60.0).abs() < 1e-6,
            "{name} period must fold LCM across MainIn(3) + SideIn(4) + SideIn(5) = 60, got {lcm}"
        );
    }
}

#[test]
fn sample_pitch_lock_every_turnarounds_and_bake_events_to_notes_spec() {
    use super::bake_events_node_to_notes_spec;
    use crate::graph::PhraseClock;
    use crate::rack::FilterModule;

    let mut proj = Project::new("SamplePitch Lock Turnaround Bake");
    let sec = proj.start_section;
    if let Some(NodeBody::Section(s)) = proj.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 4;
        s.scale = Some(ScaleSpec::minor(60)); // C minor: [60, 62, 63, 65, 67, 68, 70]
    }
    let flt = proj
        .graph
        .insert_node("Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let cutoff_target = ParamTarget::node(flt, FilterModule::PARAM_CUTOFF);

    // 1-bar pulse at steps 0 and 8 (`Trigger` -> pitched by `SamplePitch`).
    let pulses = proj
        .graph
        .insert_node(
            "Pulses",
            NodeBody::Euclidean(EuclidSpec {
                pulses: 2,
                steps: 16,
                rotate: 0,
                pitch: PitchSpec::Trigger,
                velocity: 0.85,
                accent: 0.0,
                gate: 2.0,
                clock: PhraseClock::Section,
            }),
        )
        .unwrap();
    // Degrees curve: 0 deg at step 0 (-> degree 1 = C4 = 60), +4 deg at step 8 (-> degree 5 = G4 = 67), +1 offset -> D4 (62), Ab4 (68).
    let pitch_curve = proj
        .graph
        .insert_node(
            "Melody Contour",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Degrees,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.0,
                        shape: SegmentShape::Hold,
                    },
                    CurvePoint {
                        step_pos: 8.0,
                        value: 4.0,
                        shape: SegmentShape::Hold,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();
    let sample_pitch = proj
        .graph
        .insert_node(
            "Sample Pitch",
            NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 1 }),
        )
        .unwrap();

    // Unipolar lock curve: 0.25 at step 0, 0.90 at step 8 -> stamped onto `cutoff_target`.
    let lock_curve = proj
        .graph
        .insert_node(
            "Cutoff Contour",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.25,
                        shape: SegmentShape::Hold,
                    },
                    CurvePoint {
                        step_pos: 8.0,
                        value: 0.90,
                        shape: SegmentShape::Hold,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();
    let lock_tx = proj
        .graph
        .insert_node(
            "Stamp Cutoff",
            NodeBody::Transform(TransformOp::Lock {
                target: cutoff_target,
            }),
        )
        .unwrap();

    // Turnaround phrase for bar 4 (`Every { period: 4, cycle_hit: 4 }` via `Events -> SideIn`): single high C5 (72) at step 12!
    let turnaround = proj
        .graph
        .insert_node(
            "Bar 4 Fill",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(12, PitchSpec::Midi(72)).with_velocity(1.0)],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    let every_fill = proj
        .graph
        .insert_node(
            "Every 4 Turnaround",
            NodeBody::Transform(TransformOp::Every {
                period: 4,
                cycle_hit: 4,
                op: Box::new(TransformOp::Reverse),
            }),
        )
        .unwrap();

    for n in [pulses, pitch_curve, lock_curve, turnaround] {
        proj.graph
            .connect_wire(
                (sec, OutPort::Activate),
                (n, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
    }
    proj.graph
        .connect_wire(
            (pulses, OutPort::Out),
            (sample_pitch, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (pitch_curve, OutPort::Out),
            (sample_pitch, InPort::SideIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sample_pitch, OutPort::Out),
            (lock_tx, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lock_curve, OutPort::Out),
            (lock_tx, InPort::SideIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lock_tx, OutPort::Out),
            (every_fill, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (turnaround, OutPort::Out),
            (every_fill, InPort::SideIn),
            WirePayload::events_default(),
        )
        .unwrap();

    proj.validate()
        .expect("SamplePitch + Lock + Every turnaround graph validates");

    // Bake the full 4-bar (`64`-step) procedural chain into a standalone `NotesSpec`!
    let baked = bake_events_node_to_notes_spec(&proj, Some(sec), every_fill)
        .expect("bake procedural chain to NotesSpec");
    assert!(NodeBody::Notes(baked.clone()).validate().is_ok());
    assert_eq!(
        baked.length_bars, 4,
        "Every(4) over 1-bar main + 1-bar fill bakes to 4 bars"
    );
    // Bars 1..=3 each have 2 hits (6 hits total) + Bar 4 replaces MainIn with 1 turnaround hit at bar 4 step 12 (`60` steps)!
    assert_eq!(baked.events.len(), 7);
    // Step 0: C minor degree 2 (`0 + offset 1 = +1` from degree 1) = D4 (MIDI 62) with lock 0.25
    assert_eq!(baked.events[0].start_tick, 0);
    assert_eq!(baked.events[0].notes, vec![PitchSpec::Midi(62)]);
    assert_eq!(baked.events[0].locks, vec![(cutoff_target, 0.25)]);
    // Step 8: C minor degree 6 (`4 + offset 1 = +5` from degree 1) = Ab4 (MIDI 68) with lock 0.90
    assert_eq!(baked.events[1].start_tick, 8 * crate::graph::TICKS_PER_STEP);
    assert_eq!(baked.events[1].notes, vec![PitchSpec::Midi(68)]);
    assert_eq!(baked.events[1].locks, vec![(cutoff_target, 0.90)]);
    // Bar 4 turnaround hit at step `3 * 16 + 12 = 60` -> MIDI 72!
    let last = baked.events.last().unwrap();
    assert_eq!(last.start_tick, 60 * crate::graph::TICKS_PER_STEP);
    assert_eq!(last.notes, vec![PitchSpec::Midi(72)]);
}

#[test]
fn shared_material_reuse_pass_scoped_activations_and_wire_param_sculpting() {
    let mut proj = Project::new("Shared Material Reuse");
    let intro = proj.start_section;
    let master = proj.graph.master_bus_id().unwrap();
    if let Some(NodeBody::Section(s)) = proj.graph.node_mut(intro).map(|n| &mut n.body) {
        s.bars = 1;
    }

    let drop = proj
        .graph
        .insert_node(
            "Drop",
            NodeBody::Section(SectionSpec {
                bars: 1,
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let chorus = proj
        .graph
        .insert_node(
            "Chorus",
            NodeBody::Section(SectionSpec {
                bars: 1,
                ..SectionSpec::default()
            }),
        )
        .unwrap();

    // Score roadmap: Intro -> Drop (LoopBack x1 = 2 passes) -> Chorus
    let w_intro_drop = proj
        .graph
        .connect_wire(
            (intro, OutPort::Out),
            (drop, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();
    let w_drop_loop = proj
        .graph
        .connect_wire(
            (drop, OutPort::Out),
            (drop, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::loop_back(1)),
        )
        .unwrap();
    let w_drop_chorus = proj
        .graph
        .connect_wire(
            (drop, OutPort::Out),
            (chorus, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::next()),
        )
        .unwrap();

    // Shared `Pad Chords` material: MIDI 60 at step 0 and step 8.
    let pad_chords = proj
        .graph
        .insert_node(
            "Pad Chords",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(60)).with_gate_steps(4.0),
                    NoteSpan::at_step(8, PitchSpec::Midi(60)).with_gate_steps(4.0),
                ],
                ..NotesSpec::default()
            }),
        )
        .unwrap();
    // Gate mask pattern at step 0 only (bound to Intro as well so it is in section_bound_nodes).
    let gate_mask = proj
        .graph
        .insert_node(
            "Gate Mask",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(48)).with_gate_steps(1.0)],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    // Two distinct downstream transforms reusing `Pad Chords`:
    // 1. `Drop Shift`: transposes `Pad Chords` by +7st (MIDI 67)
    // 2. `Drop Mask`: masks `Pad Chords` by `Gate Mask` (only step 0 survives) and shifts +12st (MIDI 72)
    let drop_shift = proj
        .graph
        .insert_node(
            "Drop Shift",
            NodeBody::Transform(TransformOp::Transpose {
                amount: 7,
                mode: TransposeMode::Semitones,
            }),
        )
        .unwrap();
    let drop_mask = proj
        .graph
        .insert_node("Drop Mask", NodeBody::Transform(TransformOp::Mask))
        .unwrap();

    // Distinct sink VCOs so we can tell exactly which path fired on which step.
    let pad_vco = proj
        .graph
        .insert_node("Pad VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let lead_vco = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let pluck_vco = proj
        .graph
        .insert_node("Pluck VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    for v in [pad_vco, lead_vco, pluck_vco] {
        proj.graph
            .connect_wire(
                (v, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    // Wire Materials -> Transforms -> Voices
    proj.graph
        .connect_wire(
            (pad_chords, OutPort::Out),
            (pad_vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (pad_chords, OutPort::Out),
            (drop_shift, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (drop_shift, OutPort::Out),
            (lead_vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (pad_chords, OutPort::Out),
            (drop_mask, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (gate_mask, OutPort::Out),
            (drop_mask, InPort::SideIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (drop_mask, OutPort::Out),
            (pluck_vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();

    // Intro activates `Pad Chords` and `Gate Mask` directly (NOT `Drop Shift` or `Drop Mask`).
    proj.graph
        .upsert_activation_wire(intro, pad_chords, ActivationSpec::full())
        .unwrap();
    proj.graph
        .upsert_activation_wire(intro, gate_mask, ActivationSpec::full())
        .unwrap();

    // Drop activates `Drop Shift` (baseline: all passes) AND `Drop Mask` (pass 2 ONLY with +12st transpose)!
    // Neither `Pad Chords` nor `Gate Mask` is directly activated in Drop!
    proj.graph
        .upsert_activation_wire(drop, drop_shift, ActivationSpec::full())
        .unwrap();
    let pass2_wid = proj
        .graph
        .upsert_activation_wire(
            drop,
            drop_mask,
            ActivationSpec::full().with_pass(2).with_transpose(12),
        )
        .unwrap();

    // Chorus activates BOTH `Pad Chords` in [0, 8) AND `Drop Shift(Pad Chords)` in [8, 16) simultaneously!
    proj.graph
        .upsert_activation_wire(chorus, pad_chords, ActivationSpec::full().with_window(0, 8))
        .unwrap();
    proj.graph
        .upsert_activation_wire(
            chorus,
            drop_shift,
            ActivationSpec::full().with_window(8, 16),
        )
        .unwrap();

    // Verify ScoreTimeline exit_wire_id progression and pass counts.
    let tl = walk_score(&proj).expect("walk score");
    assert_eq!(tl.spans.len(), 4);
    assert_eq!(tl.spans[0].exit_wire_id, Some(w_intro_drop));
    assert_eq!(tl.spans[1].exit_wire_id, Some(w_drop_loop));
    assert_eq!(tl.spans[2].exit_wire_id, Some(w_drop_chorus));
    assert_eq!(tl.spans[3].exit_wire_id, None);
    assert!(!tl.spans[1].active_nodes.contains(&drop_mask));
    assert!(tl.spans[2].active_nodes.contains(&drop_mask));

    let score = compile_graph_project(&proj).expect("compile shared material reuse");
    let midis_at = |step: u64| -> Vec<u8> {
        let mut m: Vec<u8> = score.step_events(step).iter().map(|e| e.midi).collect();
        m.sort();
        m
    };

    // Span 0 (Intro, steps 0..16): Pad Chords plays MIDI 60 at steps 0 & 8; Drop transforms stay silent!
    assert_eq!(midis_at(0), vec![60]);
    assert_eq!(midis_at(8), vec![60]);

    // Span 1 (Drop pass 1, steps 16..32): Pad Chords direct voice is SILENT (no 60!),
    // while `Drop Shift(Pad Chords)` plays MIDI 67 at steps 16 & 24, and pass-2 `Drop Mask` stays silent!
    assert_eq!(midis_at(16), vec![67]);
    assert_eq!(midis_at(24), vec![67]);

    // Span 2 (Drop pass 2, steps 32..48): BOTH `Drop Shift` (67 at 32 & 40) AND pass-2 `Drop Mask`
    // (60 + 12 = 72 at step 32 only, masked by Gate Mask!) fire, while raw Pad Chords (60) stays silent!
    assert_eq!(midis_at(32), vec![67, 72]);
    assert_eq!(midis_at(40), vec![67]);

    // Span 3 (Chorus, steps 48..64): Pad Chords plays [0, 8) -> step 48 = MIDI 60,
    // while `Drop Shift(Pad Chords)` plays [8, 16) -> step 56 = MIDI 67 (NOT clipped by Pad Chords' [0, 8) window!).
    assert_eq!(midis_at(48), vec![60]);
    assert_eq!(midis_at(56), vec![67]);

    // Verify SmartWire parameter sculpting across all 6 `ACTIVATE_PARAM_*` parameters.
    let w = proj.graph.wire_mut(pass2_wid).unwrap();
    assert!(w.read_param_norm(ACTIVATE_PARAM_PASS).unwrap() > 0.0);
    assert!(w.write_param_norm(ACTIVATE_PARAM_WIN_START, 4.0 / 256.0));
    assert!(w.write_param_norm(ACTIVATE_PARAM_WIN_END, 12.0 / 256.0));
    assert!(w.write_param_norm(ACTIVATE_PARAM_PHASE, 0.5));
    assert!(w.write_param_norm(ACTIVATE_PARAM_TRANSPOSE, 0.5));
    assert!(w.write_param_norm(ACTIVATE_PARAM_PASS, 0.0));
    assert!(w.write_param_norm(ACTIVATE_PARAM_SUPPRESS, 1.0));
    assert!(w.read_param_norm(ACTIVATE_PARAM_SUPPRESS).unwrap() > 0.5);
    assert!(matches!(
        w.payload,
        WirePayload::Activate(ActivationSpec {
            window: Some((4, 12)),
            phase_offset_steps: 0,
            transpose_semitones: 0,
            pass: None,
            suppress: true,
        })
    ));
}
