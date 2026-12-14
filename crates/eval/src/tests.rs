use super::*;
use cadence_music::event::NoteGate;
use cadence_music::event::Velocity;
use crate::evaluate::evaluate_notes_at;
use cadence_sound::mixer::{EffectDevice, EffectKind};
use cadence_model::music::{self};
use cadence_music::event::ChordTone;
use cadence_music::time::EndRule;
use cadence_music::event::NoteEvent;
use cadence_music::event::Pitch;
use cadence_music::event::StepChange;
use cadence_sound::control::resolve_control_for_rack;
use cadence_model::params::AddressClass;
use cadence_model::params::ConductorSlotParam;
use cadence_sound::control::ControlResolveError;
use cadence_sound::control::InstrumentParam;
use cadence_model::params::NodeParam;
use cadence_model::params::ParamRef;
use cadence_sound::rack::RackParam;
use cadence_sound::mixer::ValueMode;
use cadence_model::params::VoiceSlotParam;
use cadence_sound::rack::{InPort, LoFiModule, ModuleKind, ModuleParam, PanelPin, PatchCable, RackModule, RackPatch, RackZone, ZoneParam};

fn note_ev(step: u32, degree: i16, gate: f32) -> NoteEvent {
    NoteEvent::degree(step, degree)
        .with_velocity(Velocity::new(0.8).unwrap())
        .with_gate(NoteGate::new(gate).unwrap())
}

#[test]
fn evaluate_memoized_temporal_dag_keys_by_id_and_time() {
    let mut p = Project::empty();
    // Source rhythm: [true, false, false, false] (active ONLY on step 0 mod 4)
    p.nodes.push(Node::named(
        1,
        "Pulse",
        NodeBody::Rhythm {
            steps: vec![true, false, false, false],
        },
    ));
    // Shifted by +1 -> active ONLY on step 1 mod 4
    p.nodes.push(Node::named(
        2,
        "ShiftedPulse",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 1 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    // Stack of Pulse (active @ 0) and ShiftedPulse (active @ 1) sharing source 1 in one DAG.
    p.nodes.push(Node::named(
        3,
        "Combined",
        NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    // Notes node + Mask sharing shifted source.
    p.nodes.push(Node::named(
        4,
        "Notes",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 1, 0.5), note_ev(2, 3, 0.5)],
        },
    ));
    p.nodes.push(Node::named(
        5,
        "ShiftedNotes",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 2 },
            bypassed: false,
            main: 4,
            side: Vec::new(),
        },
    ));
    // Mask: ShiftedNotes (active at 0 & 2, degree 3 at 0) masked by source 4 (active at 0 & 2).
    p.nodes.push(Node::named(
        6,
        "MaskedShared",
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 5,
            side: vec![4],
        },
    ));

    assert_eq!(p.evaluate_node(3, 0).unwrap(), NodeValue::Rhythm(true));
    assert_eq!(
        p.evaluate_node(3, 1).unwrap(),
        NodeValue::Rhythm(true),
        "Shift(source, 1) must NOT see memoized (source, 1)=false from sibling branch"
    );
    assert_eq!(p.evaluate_node(3, 2).unwrap(), NodeValue::Rhythm(false));

    let masked0 = p.evaluate_node(6, 0).unwrap();
    let NodeValue::Notes(evs) = masked0 else {
        panic!("expected Notes");
    };
    assert_eq!(evs.len(), 1);
    assert_eq!(
        evs[0].pitch,
        Pitch::degree(3),
        "ShiftedNotes at t=0 reads source(t=-2)=deg 3 while Mask rhythm reads source(t=0)=deg 1"
    );
}

#[test]
fn timescale_on_rhythm_uses_onset_interval_for_double_and_half_time() {
    let mut p = Project::empty();
    p.nodes.push(Node::named(
        1,
        "OffHit",
        NodeBody::Rhythm {
            steps: vec![false, true],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "FastOff",
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 2, den: 1 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    // Double-time [false, true]: interval [0, 2) contains source step 1 (true) -> NOT skipped.
    assert_eq!(p.evaluate_node(2, 0).unwrap(), NodeValue::Rhythm(true));
    assert_eq!(p.evaluate_node(2, 1).unwrap(), NodeValue::Rhythm(true));

    // Half-time [true, false]: only fires at even steps 0, 4, 8 (NOT double-triggered at 1).
    p.nodes.push(Node::named(
        3,
        "OnHit",
        NodeBody::Rhythm {
            steps: vec![true, false],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "SlowOn",
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 1, den: 2 },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    let slow_hits: Vec<bool> = (0..8)
        .map(|t| p.evaluate_node(4, t).unwrap().active())
        .collect();
    assert_eq!(
        slow_hits,
        vec![true, false, false, false, true, false, false, false]
    );

    // NotesFromValues over double-time Rhythm emits both 32nd-note sub-step hits.
    p.nodes.push(Node::named(
        5,
        "AllTrue",
        NodeBody::Rhythm { steps: vec![true] },
    ));
    p.nodes.push(Node::named(
        6,
        "DoubleTrue",
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 2, den: 1 },
            bypassed: false,
            main: 5,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        7,
        "DegVal",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    ));
    p.nodes.push(Node::named(
        8,
        "DoubleNFV",
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::new(0.5).unwrap(),
            },
            bypassed: false,
            main: 7,
            side: vec![6],
        },
    ));
    let evs = evaluate_notes_at(&p, 8, 0).unwrap();
    assert_eq!(evs.len(), 2);
    assert!(evs[0].offset.abs() < 1e-4);
    assert!((evs[1].offset - 0.5).abs() < 1e-4);
}

#[test]
fn swing_and_ratchet_carry_overflowing_substeps_across_step_boundaries() {
    let mut p = Project::empty();
    // Step 0 = rest, step 1 = 4 notes at offsets 0.0, 0.25, 0.5, 0.75.
    p.nodes.push(Node::named(
        1,
        "SubNotes",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![
                NoteEvent::degree(1, 1).with_offset(0.0).unwrap(),
                NoteEvent::degree(1, 2).with_offset(0.25).unwrap(),
                NoteEvent::degree(1, 3).with_offset(0.50).unwrap(),
                NoteEvent::degree(1, 4).with_offset(0.75).unwrap(),
            ],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "SwungSub",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.35 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    // Step 1 (odd): 0.0->0.35, 0.25->0.60, 0.50->0.85 stay in step 1; 0.75->1.10 carries to step 2.
    let s1 = evaluate_notes_at(&p, 2, 1).unwrap();
    assert_eq!(s1.len(), 3);
    assert!((s1[0].offset - 0.35).abs() < 1e-4);
    assert!((s1[1].offset - 0.60).abs() < 1e-4);
    assert!((s1[2].offset - 0.85).abs() < 1e-4);
    let s2 = evaluate_notes_at(&p, 2, 2).unwrap();
    assert_eq!(s2.len(), 1);
    assert_eq!(s2[0].event.pitch, Pitch::degree(4));
    assert!(
        (s2[0].offset - 0.10).abs() < 1e-4,
        "overflowing Swing hit must carry into step 2 at 0.10, got {}",
        s2[0].offset
    );

    // Ratchet(count=4) over Swing(amount=0.40) on odd step 1 -> offsets 1.40, 1.65, 1.90, 2.15.
    p.nodes.push(Node::named(
        3,
        "TwoNotes",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![note_ev(1, 5, 1.0)],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "Swing40",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.40 },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        5,
        "RatchetOverSwing",
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 4 },
            bypassed: false,
            main: 4,
            side: Vec::new(),
        },
    ));
    let r1 = evaluate_notes_at(&p, 5, 1).unwrap();
    assert_eq!(r1.len(), 3);
    assert!((r1[0].offset - 0.40).abs() < 1e-4);
    assert!((r1[1].offset - 0.65).abs() < 1e-4);
    assert!((r1[2].offset - 0.90).abs() < 1e-4);
    let r2 = evaluate_notes_at(&p, 5, 2).unwrap();
    assert_eq!(r2.len(), 1);
    assert!(
        (r2[0].offset - 0.15).abs() < 1e-4,
        "4th ratchet hit over swung step must carry into step 2 at 0.15, got {}",
        r2[0].offset
    );
}

#[test]
fn reverse_preserves_substep_timing_and_involution_for_notes_and_values() {
    let mut p = Project::empty();
    // 1. Values(Ramp): period 4, (0, 0.0) -> (3, 1.0)
    p.nodes.push(Node::named(
        1,
        "Ramp",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 3,
                    value: 1.0,
                },
            ],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "RevRamp",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        3,
        "RevRevRamp",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 2,
            side: Vec::new(),
        },
    ));
    assert!((p.value_at(2, 0.0).unwrap() - 1.0).abs() < 1e-5);
    assert!((p.value_at(2, 3.0).unwrap() - 0.0).abs() < 1e-5);
    // Reversed Ramp interpolates smoothly across the cyclic wrap segment [3.0, 4.0) (0.5 at 3.5).
    assert!((p.value_at(2, 3.5).unwrap() - 0.5).abs() < 1e-5);
    for &t in &[0.0, 0.25, 1.5, 2.75, 3.5] {
        assert!(
            (p.value_at(3, t).unwrap() - p.value_at(1, t).unwrap()).abs() < 1e-5,
            "Reverse(Reverse(Ramp)) must equal Ramp at t={t}"
        );
    }

    // 2. Values(Hold): step-held reflection keeps sub-steps inside their reversed step.
    p.nodes.push(Node::named(
        4,
        "Hold",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.1,
                },
                ValuePoint {
                    step: 1,
                    value: 0.2,
                },
                ValuePoint {
                    step: 2,
                    value: 0.3,
                },
                ValuePoint {
                    step: 3,
                    value: 0.4,
                },
            ],
        },
    ));
    p.nodes.push(Node::named(
        5,
        "RevHold",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 4,
            side: Vec::new(),
        },
    ));
    assert!((p.value_at(5, 0.0).unwrap() - 0.4).abs() < 1e-5);
    assert!((p.value_at(5, 0.5).unwrap() - 0.4).abs() < 1e-5);
    assert!((p.value_at(5, 3.5).unwrap() - 0.1).abs() < 1e-5);

    // 3. Notes with sub-step triplets: TimeScale(3/2, [1, 2, 3]) has period 2.
    p.nodes.push(Node::named(
        6,
        "TriSrc",
        NodeBody::Notes {
            length_steps: 3,
            events: vec![note_ev(0, 1, 0.5), note_ev(1, 2, 0.5), note_ev(2, 3, 0.5)],
        },
    ));
    p.nodes.push(Node::named(
        7,
        "Triplets",
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 3, den: 2 },
            bypassed: false,
            main: 6,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        8,
        "RevTriplets",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 7,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        9,
        "RevRevTriplets",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 8,
            side: Vec::new(),
        },
    ));
    let mut rev_times: Vec<(f32, Pitch)> = Vec::new();
    for t in 0..2 {
        for ev in evaluate_notes_at(&p, 8, t).unwrap() {
            rev_times.push((t as f32 + ev.offset, ev.event.pitch));
        }
    }
    assert_eq!(rev_times.len(), 3);
    // Exact uniform 2/3-step spacing preserved under Reverse.
    assert!((rev_times[1].0 - rev_times[0].0 - 2.0 / 3.0).abs() < 1e-3);
    assert!((rev_times[2].0 - rev_times[1].0 - 2.0 / 3.0).abs() < 1e-3);
    // Involution: Reverse(Reverse(Triplets)) == Triplets.
    for t in 0..2 {
        let orig = evaluate_notes_at(&p, 7, t).unwrap();
        let round = evaluate_notes_at(&p, 9, t).unwrap();
        assert_eq!(orig.len(), round.len());
        for (a, b) in orig.iter().zip(&round) {
            assert_eq!(a.event.pitch, b.event.pitch);
            assert!((a.offset - b.offset).abs() < 1e-3);
        }
    }
}

#[test]
fn validated_extreme_degree_compositions_compile_cleanly() {
    let mut p = Project::demo();
    let high_notes = p.max_id() + 1;
    p.nodes.push(Node::named(
        high_notes,
        "HighNotes",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![note_ev(0, cadence_music::pitch::MAX_DEGREE, 0.5)],
        },
    ));
    let deg_plus = p.max_id() + 1;
    p.nodes.push(Node::named(
        deg_plus,
        "Plus63",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 63.0,
            }],
        },
    ));
    let added = p.max_id() + 1;
    p.nodes.push(Node::named(
        added,
        "ExtremeAdd",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: high_notes,
            side: vec![deg_plus],
        },
    ));
    let nfv = p.max_id() + 1;
    p.nodes.push(Node::named(
        nfv,
        "ExtremeNFV",
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 63,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::new(0.5).unwrap(),
            },
            bypassed: false,
            main: deg_plus,
            side: vec![3],
        },
    ));
    p.lanes[0].placements[0].node = added;
    p.lanes[1].placements[0].node = nfv;
    p.validate().unwrap();
    let score = p.compile().unwrap();
    assert!(!score.events.is_empty());
}

#[test]
fn arp_held_chord_survives_intervening_short_note() {
    let mut p = Project::empty();
    let chord = note_ev(0, 1, 4.0)
        .with_chord(vec![
            ChordTone {
                pitch: Pitch::degree(3),
                velocity: Velocity::new(0.8).unwrap(),
                gate: NoteGate::new(4.0).unwrap(),
            },
            ChordTone {
                pitch: Pitch::degree(5),
                velocity: Velocity::new(0.8).unwrap(),
                gate: NoteGate::new(4.0).unwrap(),
            },
        ])
        .unwrap();
    // Step 0: 3-note chord held for 4 steps; Step 1: short passing note (gate=0.5); Step 2..3: rest.
    p.nodes.push(Node::named(
        1,
        "ChordPlusGrace",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![chord, note_ev(1, 2, 0.5)],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "ArpOverChord",
        NodeBody::Apply {
            op: TransformOp::Arp {
                mode: ArpMode::Up,
                rate: 1,
            },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    // At step 2, the short note at step 1 has ended, but step 0's chord (gate=4.0) is still held.
    let s2 = evaluate_notes_at(&p, 2, 2).unwrap();
    assert_eq!(
        s2.len(),
        1,
        "Arp must keep arpeggiating step 0's held chord at step 2 despite short note at step 1"
    );
    assert_eq!(s2[0].event.pitch, Pitch::degree(5));
}

#[test]
fn midi_to_degree_unclamped_roundtrips_all_midi_including_chromatic_high_notes() {
    let scales: [&[i8]; 5] = [
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], // chromatic
        &[0, 2, 4, 5, 7, 9, 11],                 // major
        &[0, 2, 3, 5, 7, 8, 10],                 // minor
        &[0, 3, 5, 7, 10],                       // pentatonic
        &[0],                                    // single-note scale
    ];
    for scale in scales {
        for root_midi in [0u8, 36, 42, 60, 62, 127] {
            let mut p = Project::empty();
            p.root_midi = root_midi;
            p.scale = scale.to_vec();
            for midi in 0u8..=127 {
                let (deg, acc) = p.midi_to_degree(midi);
                assert!(
                    (cadence_music::pitch::MIN_DEGREE..=cadence_music::pitch::MAX_DEGREE).contains(&deg),
                    "deg {deg} out of bounds for root={root_midi} midi={midi}"
                );
                assert!((-6..=6).contains(&acc));
                assert_eq!(
                    p.pitch_midi(deg, acc, 0),
                    midi,
                    "roundtrip failed for root={root_midi} scale={scale:?} midi={midi} -> ({deg}, {acc})"
                );
            }
        }
    }
}

#[test]
fn value_mode_ramp_preserved_filter_pattern_64_substep_and_consumers() {
    let mut p = Project::demo();
    let ramp_id = 7; // Energy (ValueMode::Ramp)
    let shifted = p.max_id() + 1;
    p.nodes.push(Node::named(
        shifted,
        "ShiftedEnergy",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 4 },
            bypassed: false,
            main: ramp_id,
            side: Vec::new(),
        },
    ));
    let reversed = p.max_id() + 1;
    p.nodes.push(Node::named(
        reversed,
        "RevEnergy",
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: shifted,
            side: Vec::new(),
        },
    ));
    assert_eq!(p.value_mode(shifted).unwrap(), ValueMode::Ramp);
    assert_eq!(p.value_mode(reversed).unwrap(), ValueMode::Ramp);

    // Compiling a modulation referencing a derived Ramp emits ValueMode::Ramp.
    p.modulations[0].node = reversed;
    let score = p.compile().unwrap();
    assert_eq!(score.mixer.automations[0].mode, ValueMode::Ramp);

    // FreezeNode preserves ValueMode::Ramp through derived node.
    let frozen_id = p.max_id() + 1;
    p.apply(Edit::FreezeNode {
        source: reversed,
        id: frozen_id,
        name: Some("FrozenEnergy".into()),
        start: 0,
        length: 16,
    })
    .unwrap();
    assert_eq!(p.value_mode(frozen_id).unwrap(), ValueMode::Ramp);

    // compile_filter_node: preserves smooth_attack on derived Ramp, rejects Values(Degrees),
    // detects sub-step >= 0.125, and supports up to 64 steps.
    assert!(p.compile_filter_node(reversed).unwrap().smooth_attack);
    assert!(
        p.compile_filter_node(2).is_none(),
        "Values(Degrees) must be rejected for filter envelope"
    );
    let sub_id = p.max_id() + 1;
    p.nodes.push(Node::named(
        sub_id,
        "Swung32",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.15 },
            bypassed: false,
            main: 6, // 16-step Pulse
            side: Vec::new(),
        },
    ));
    // Make a 32-step swung node so 32 * 2 = 64 filter env steps.
    let long_pulse = p.max_id() + 1;
    p.nodes.push(Node::named(
        long_pulse,
        "Pulse32",
        NodeBody::Notes {
            length_steps: 32,
            events: (0..32u32)
                .filter(|i| i % 2 == 1)
                .map(|i| note_ev(i, 1, 0.5))
                .collect(),
        },
    ));
    let swung32 = p.max_id() + 1;
    p.nodes.push(Node::named(
        swung32,
        "Swung32Long",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.15 },
            bypassed: false,
            main: long_pulse,
            side: Vec::new(),
        },
    ));
    let compiled_flt = p.compile_filter_node(swung32).unwrap();
    assert_eq!(compiled_flt.resolution, 32);
    assert_eq!(compiled_flt.length, 64);

    // Validate rejects Filter with Values(Degrees) env_node_id, accepts swung32,
    // and Project::consumers() includes both env_node_id and Boundary::Cycle.
    let flt_id = p.max_id() + 1;
    let mut flt = EffectDevice::filter(flt_id);
    if let EffectKind::Filter(ref mut fp) = flt.kind {
        fp.env_node_id = Some(2); // Harmony = Values(Degrees)
    }
    p.master.chain.push(flt);
    assert!(p.validate().is_err());

    if let EffectKind::Filter(ref mut fp) = p.master.chain.last_mut().unwrap().kind {
        fp.env_node_id = Some(swung32);
    }
    p.timing.launch = Boundary::Cycle { node: sub_id };
    p.validate().unwrap();
    assert!(p
        .consumers(swung32)
        .iter()
        .any(|c| c.kind == "effect" && c.id == flt_id));
    assert!(p.consumers(sub_id).iter().any(|c| c.kind == "timing"));
}

#[test]
fn per_note_controls_sample_fractional_offset_and_a_live_override_replaces_only_its_own_lane() {
    let mut p = Project::demo();
    let ramp_id = p.max_id() + 1;
    p.nodes.push(Node::named(
        ramp_id,
        "StepRamp",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 2,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 1,
                    value: 1.0,
                },
            ],
        },
    ));
    let ratch_id = p.max_id() + 1;
    p.nodes.push(Node::named(
        ratch_id,
        "Ratch4",
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 4 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    let ctrl_id = p.max_id() + 1;
    p.nodes.push(Node::named(
        ctrl_id,
        "CutoffRatch",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "cutoff".into(),
            },
            bypassed: false,
            main: ratch_id,
            side: vec![ramp_id],
        },
    ));
    p.lanes[0].placements[0].node = ctrl_id;
    let score = p.compile().unwrap();
    let evs: Vec<_> = score
        .step_events(0)
        .iter()
        .filter(|e| e.lane_id == Some(p.lanes[0].id))
        .collect();
    assert_eq!(evs.len(), 4);
    let lock_vals: Vec<f32> = evs.iter().map(|e| score.event_locks(e)[0].value).collect();
    assert!((lock_vals[0] - 0.0).abs() < 1e-4);
    assert!((lock_vals[1] - 0.25).abs() < 1e-4);
    assert!((lock_vals[2] - 0.50).abs() < 1e-4);
    assert!((lock_vals[3] - 0.75).abs() < 1e-4);

    // A live Override on lane 2 (configured to share Instrument 1 with lane 1) replaces what
    // lane 2 was playing and nothing else: Instrument 1 hears both lanes in lane order.
    let sparse_node = p.max_id() + 1;
    p.nodes.push(Node::named(
        sparse_node,
        "SparseHigh",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![note_ev(0, 15, 0.5)],
        },
    ));
    p.lanes[0].placements[0].node = 1; // 5-step Motif on lane 1 (active on step 0 AND step 1)
    p.lanes[1].rack = 1;
    p.lanes[1].launch.push(Launchable::new(sparse_node));
    p.validate().unwrap();

    let flags = LiveFlags::default();
    let active = [Override {
        lane: p.lanes[1].id,
        entry: Launchable::new(sparse_node),
        anchor: 0,
    }];
    let seg = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live_score = p
        .compile_live(
            &flags,
            0,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &active,
                timeline: Some(seg),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    let rack0 = live_score.rack_index(1).unwrap();
    let heard = |step: u64| -> Vec<Option<Id>> {
        live_score
            .step_events(step)
            .iter()
            .filter(|event| usize::from(event.rack_idx) == rack0)
            .map(|event| event.lane_id)
            .collect()
    };
    // Step 0: lane 1's arranged hit, then the Override's hit on lane 2.
    assert_eq!(heard(0), [Some(p.lanes[0].id), Some(p.lanes[1].id)]);
    // Step 1: the Override rests and lane 1's arrangement keeps playing.
    assert_eq!(heard(1), [Some(p.lanes[0].id)]);
    // Lane 2's own arrangement is replaced for as long as the Override is active.
    assert!(live_score
        .provenance
        .iter()
        .all(|origin| origin.lane != p.lanes[1].id || origin.node == sparse_node));
}

#[test]
fn rack_voice_and_patchbay_edits_enforce_invariants() {
    use cadence_sound::mixer::{Rack, RackRef};

    let mut p = Project::demo();
    let voice_id = p.voice_racks().next().unwrap().id;
    let bus_id = p.max_id() + 1;
    p.apply(Edit::CreateRack {
        rack: Rack::bus(bus_id, "Sub Bus"),
    })
    .unwrap();

    // 1. CreateRack rejects duplicate IDs.
    let dup_err = p
        .apply(Edit::CreateRack {
            rack: Rack::voice(voice_id, "Duplicate", RackPatch::default_synth()),
        })
        .expect_err("CreateRack must reject existing rack ID");
    assert!(dup_err.to_string().contains("already exists"));

    // 2. UpdateRackMeta updates trimmed name and/or output without touching voice patch.
    let original_voice = p
        .voice_rack(voice_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .clone();
    p.apply(Edit::UpdateRackMeta {
        id: voice_id,
        name: Some("  Saw Renamed  ".into()),
        output: Some(RackRef::Rack(bus_id)),
        sends: None,
    })
    .expect("UpdateRackMeta must succeed");
    let updated = p.rack(voice_id).unwrap();
    assert_eq!(updated.name, "Saw Renamed");
    assert_eq!(updated.out().output(), RackRef::Rack(bus_id));
    assert_eq!(updated.voice_patch().unwrap(), &original_voice);
    assert!(p
        .apply(Edit::UpdateRackMeta {
            id: 999_999,
            name: Some("Ghost".into()),
            output: None,
            sends: None,
        })
        .is_err());

    // 3. Create a fresh modular Voice Rack and exercise granular zone/module/cable/pin edits.
    let rack_id = p.max_id() + 1;
    p.apply(Edit::CreateRack {
        rack: Rack::voice(rack_id, "ModLab", RackPatch::default_synth()),
    })
    .unwrap();

    // Cannot remove the only zone.
    assert!(p
        .apply(Edit::RemoveRackZone {
            rack: rack_id,
            zone: 1,
        })
        .is_err());

    // Add a second zone, reorder it to index 0, then verify both zones stay intact.
    let z2 = RackZone::sample_pad(2, "Snare", 38, "snare.wav");
    p.apply(Edit::AddRackZone {
        rack: rack_id,
        zone: z2,
        index: None,
    })
    .unwrap();
    assert_eq!(
        p.voice_rack(rack_id)
            .unwrap()
            .voice_patch()
            .unwrap()
            .zones()
            .len(),
        2
    );
    p.apply(Edit::ReorderRackZone {
        rack: rack_id,
        zone: 2,
        target_index: 0,
    })
    .unwrap();
    assert_eq!(
        p.voice_rack(rack_id)
            .unwrap()
            .voice_patch()
            .unwrap()
            .zones()[0]
            .id(),
        2
    );
    assert_eq!(
        p.voice_rack(rack_id)
            .unwrap()
            .voice_patch()
            .unwrap()
            .zones()[1]
            .id(),
        1
    );

    // Add a LoFi module onto zone 1, rename it, patch it, adjust cable amount, and pin it.
    let lofi_id = p
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .zone(1)
        .unwrap()
        .next_module_id();
    p.apply(Edit::AddRackModule {
        rack: rack_id,
        zone: 1,
        module: RackModule::new(lofi_id, "Crunch", ModuleKind::LoFi(LoFiModule::default())),
    })
    .unwrap();
    p.apply(Edit::RenameRackModule {
        rack: rack_id,
        zone: 1,
        module: lofi_id,
        name: "  BitCrush  ".into(),
    })
    .unwrap();
    assert_eq!(
        p.voice_rack(rack_id)
            .unwrap()
            .voice_patch()
            .unwrap()
            .zone(1)
            .unwrap()
            .module(lofi_id)
            .unwrap()
            .name,
        "BitCrush"
    );

    // Cannot add a second Out module or remove the mandatory Out module.
    let out_id = p
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .zone(1)
        .unwrap()
        .out_module()
        .unwrap()
        .id;
    assert!(p
        .apply(Edit::AddRackModule {
            rack: rack_id,
            zone: 1,
            module: RackModule::new(
                lofi_id + 1,
                "Out2",
                ModuleKind::Out(cadence_sound::rack::OutModule::default()),
            ),
        })
        .is_err());
    assert!(p
        .apply(Edit::RemoveRackModule {
            rack: rack_id,
            zone: 1,
            module: out_id,
        })
        .is_err());

    // Patch VCA (#3) -> BitCrush -> Out (#6), tweak cable amount, pin bits, then remove module.
    let cable_in_id = p
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .zone(1)
        .unwrap()
        .next_cable_id();
    let score = p
        .apply_transaction(&[
            Edit::ConnectCable {
                rack: rack_id,
                zone: 1,
                cable: PatchCable::new(cable_in_id, 3, lofi_id, InPort::In, 0.75),
            },
            Edit::SetParam {
                address: ParamRef::Cable {
                    rack: rack_id,
                    zone: 1,
                    cable: cable_in_id,
                },
                value: 1.25,
            },
            Edit::PinPanelControl {
                rack: rack_id,
                pin: PanelPin::module(1, lofi_id, ModuleParam::Bits, "Bits"),
                index: Some(0),
            },
        ])
        .unwrap();
    let compiled_rack = score.racks.iter().find(|r| r.rack.id == rack_id).unwrap();
    let g1 = compiled_rack.compiled_zone(1).unwrap();
    let c_idx = g1.cable_index_for_id(cable_in_id).unwrap();
    assert!((g1.cables[c_idx].amount - 1.25).abs() < 1e-6);
    assert_eq!(
        p.voice_rack(rack_id)
            .unwrap()
            .voice_patch()
            .unwrap()
            .panel_pins()[0]
            .label,
        "Bits"
    );

    // Removing BitCrush automatically disconnects its cable AND prunes its panel pin!
    p.apply(Edit::RemoveRackModule {
        rack: rack_id,
        zone: 1,
        module: lofi_id,
    })
    .unwrap();
    assert!(p
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .zone(1)
        .unwrap()
        .cable(cable_in_id)
        .is_none());
    assert!(p
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .panel_pins()
        .iter()
        .all(|pin| pin.label != "Bits"));

    // Unpin removes a panel pin cleanly; missing rack ID rejected by UpdateRackVoice.
    let before_pins = p
        .voice_rack(rack_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .panel_pins()
        .len();
    p.apply(Edit::UnpinPanelControl {
        rack: rack_id,
        index: 0,
    })
    .unwrap();
    assert_eq!(
        p.voice_rack(rack_id)
            .unwrap()
            .voice_patch()
            .unwrap()
            .panel_pins()
            .len(),
        before_pins - 1
    );
    assert!(p
        .apply(Edit::UpdateRackVoice {
            id: 888_888,
            voice: RackPatch::default_synth(),
        })
        .is_err());
}

#[test]
fn rack_structural_edits_prune_stale_pins_macros_modulations_and_section_values() {
    use cadence_model::macros::{MacroBinding, MacroControl};
    use cadence_sound::mixer::Rack;

    let mut p = Project::demo();
    let kit_id = p.max_id() + 1;
    let mod_z1_filter = kit_id + 2;
    let mod_z1_cable = kit_id + 3;
    let mod_z2_gain = kit_id + 4;
    let val_node_id = p.nodes[6].id;

    let mut initial_rack = RackPatch::default_synth();
    initial_rack
        .add_zone(RackZone::sample_pad(2, "Snare", 38, "snare.wav"))
        .unwrap();
    // `default_synth()` already pins cable 5 ("Env Mod"); also pin zone 2's Gain.
    assert!(initial_rack
        .panel_pins()
        .iter()
        .any(|pin| pin.target == InstrumentParam::Cable { zone: 1, cable: 5 }));
    initial_rack
        .pin_control(PanelPin::zone(2, ZoneParam::Gain, "SnareLvl"), None)
        .unwrap();

    let z1_filter_addr = ParamRef::Module {
        rack: kit_id,
        zone: 1,
        module: 2,
        param: ModuleParam::Cutoff,
    };
    let z1_cable_addr = ParamRef::Cable {
        rack: kit_id,
        zone: 1,
        cable: 5,
    };
    let z2_gain_addr = ParamRef::Zone {
        rack: kit_id,
        zone: 2,
        param: ZoneParam::Gain,
    };

    let mut mac = MacroControl::new(0, "Rack Macro");
    mac.value = 0.75;
    mac.bindings = vec![
        // Survives all structural edits below (Rack bus gain).
        MacroBinding::new(
            ParamRef::Rack {
                rack: kit_id,
                param: RackParam::Gain,
            },
            0.0,
            1.0,
        ),
        // Survives zone 2 removal, pruned when cable 5 is disconnected.
        MacroBinding::new(z1_cable_addr, 0.5, 1.0),
        // Pruned when zone 2 is removed.
        MacroBinding::new(z2_gain_addr, 0.0, 1.0),
        // Pruned when Filter module #2 is removed.
        MacroBinding::new(z1_filter_addr, 0.0, 1.0),
    ];

    let score = p
        .apply_transaction(&[
            Edit::CreateRack {
                rack: Rack::voice(kit_id, "HybridRack", initial_rack.clone()),
            },
            Edit::SetSectionValue {
                section: 1,
                address: z1_filter_addr,
                value: Some(1200.0),
            },
            Edit::SetSectionValue {
                section: 1,
                address: z1_cable_addr,
                value: Some(1.5),
            },
            Edit::SetInstanceValue {
                instance: 1,
                address: z2_gain_addr,
                value: Some(-3.0),
            },
            Edit::PutModulation {
                modulation: Modulation {
                    id: mod_z1_filter,
                    name: "Z1 Cutoff".into(),
                    target: z1_filter_addr,
                    node: val_node_id,
                },
            },
            Edit::PutModulation {
                modulation: Modulation {
                    id: mod_z1_cable,
                    name: "Z1 EnvMod".into(),
                    target: z1_cable_addr,
                    node: val_node_id,
                },
            },
            Edit::PutModulation {
                modulation: Modulation {
                    id: mod_z2_gain,
                    name: "Z2 Gain".into(),
                    target: z2_gain_addr,
                    node: val_node_id,
                },
            },
            Edit::PutMacro { macro_control: mac },
        ])
        .expect("initial Rack setup with macro/mod/section/pin bindings must compile");

    // Verify static Macro binding on cable #5 propagated into CompiledZoneGraph.
    let sc_rack = score.racks.iter().find(|r| r.rack.id == kit_id).unwrap();
    let g1 = sc_rack.compiled_zone(1).unwrap();
    let c5 = g1.cables[g1.cable_index_for_id(5).unwrap()];
    // Macro value 0.75 over [0.5, 1.0] => norm 0.875 on Filter Cv (-6..=6 oct) => +4.5 oct.
    assert!(
        (c5.amount - 4.5).abs() < 1e-4,
        "static macro must update CompiledCable.amount, got {}",
        c5.amount
    );

    // Step A: Reordering zones preserves EVERY reference (stable zone_id).
    p.apply(Edit::ReorderRackZone {
        rack: kit_id,
        zone: 2,
        target_index: 0,
    })
    .unwrap();
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 4);
    assert_eq!(p.section(1).unwrap().values.len(), 2);
    assert_eq!(p.instance(1).unwrap().values.len(), 1);

    // Step B: RemoveRackZone(2) via apply_edit_only prunes zone 2 refs across all tables.
    let mut direct = p.clone();
    direct
        .apply_edit_only(&Edit::RemoveRackZone {
            rack: kit_id,
            zone: 2,
        })
        .unwrap();
    direct
        .validate()
        .expect("apply_edit_only(RemoveRackZone) must prune stale refs and stay valid");
    assert_eq!(direct.macro_control(0).unwrap().bindings.len(), 3);
    assert!(direct.instance(1).unwrap().values.is_empty());
    assert!(direct
        .voice_rack(kit_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .panel_pins()
        .iter()
        .all(|pin| pin.label != "SnareLvl"));

    p.apply(Edit::RemoveRackZone {
        rack: kit_id,
        zone: 2,
    })
    .unwrap();
    assert!(!p.modulations.iter().any(|m| m.id == mod_z2_gain));
    assert!(p.instance(1).unwrap().values.is_empty());

    // Step C: DisconnectCable(5) prunes cable 5 pin, modulation, section value, and macro binding.
    p.apply(Edit::DisconnectCable {
        rack: kit_id,
        zone: 1,
        cable: 5,
    })
    .unwrap();
    assert!(!p.modulations.iter().any(|m| m.id == mod_z1_cable));
    assert_eq!(p.section(1).unwrap().values.len(), 1);
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 2);
    assert!(p
        .voice_rack(kit_id)
        .unwrap()
        .voice_patch()
        .unwrap()
        .panel_pins()
        .iter()
        .all(|pin| pin.target != InstrumentParam::Cable { zone: 1, cable: 5 }));

    // Step D: RemoveRackModule(Filter #2) prunes Filter cutoff modulation, section value, macro, and pins.
    p.apply(Edit::RemoveRackModule {
        rack: kit_id,
        zone: 1,
        module: 2,
    })
    .unwrap();
    assert!(!p.modulations.iter().any(|m| m.id == mod_z1_filter));
    assert!(p.section(1).unwrap().values.is_empty());
    let remaining = &p.macro_control(0).unwrap().bindings;
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].target,
        ParamRef::Rack {
            rack: kit_id,
            param: RackParam::Gain,
        }
    );

    // Step E: UpdateRackVoice to a bare blank_modular also validates cleanly.
    p.apply(Edit::UpdateRackVoice {
        id: kit_id,
        voice: RackPatch::blank_modular(),
    })
    .unwrap();
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 1);
}

#[test]
fn typed_rack_and_effect_edits_enforce_structural_invariants_and_round_trip() {
    use cadence_model::macros::{MacroBinding, MacroControl};
    use cadence_sound::mixer::{EffectKind, EffectParam, OutParam, Rack, RackRef, RackRole, RackSend};
    use cadence_dsp::biquad::EqPatch;
    use cadence_model::params::ParamRef;
    use cadence_model::take::diff_project_edits;

    let mut p = Project::demo();
    let voice_id = p.voice_racks().next().unwrap().id;
    let other_voice_id = p.voice_racks().find(|r| r.id != voice_id).unwrap().id;

    // 1. CreateRack rejects duplicate rack IDs and duplicate effect device IDs.
    let dup_rack = Rack::bus(voice_id, "Duplicate");
    let err = p
        .apply(Edit::CreateRack { rack: dup_rack })
        .expect_err("CreateRack must reject existing rack ID");
    assert!(err.to_string().contains("already exists"));

    let ret_id = p.max_id() + 1;
    let mut ret_rack = Rack::return_rack(ret_id, "Verb Return");
    let existing_dev_id = p.all_effects().next().map(|d| d.id);
    if let Some(dup_dev_id) = existing_dev_id {
        let mut bad_rack = ret_rack.clone();
        bad_rack.chain.push(EffectDevice::reverb(dup_dev_id));
        assert!(
            p.apply(Edit::CreateRack { rack: bad_rack }).is_err(),
            "CreateRack must reject colliding effect device ID"
        );
    }
    let dup_internal_id = ret_id + 1;
    let mut bad_internal = ret_rack.clone();
    bad_internal
        .chain
        .push(EffectDevice::reverb(dup_internal_id));
    bad_internal
        .chain
        .push(EffectDevice::delay(dup_internal_id));
    assert!(
        p.apply(Edit::CreateRack { rack: bad_internal }).is_err(),
        "CreateRack must reject duplicate device IDs inside chain"
    );

    // Creating a fresh Return rack succeeds.
    ret_rack.set_out_gain(0.85).unwrap();
    p.apply(Edit::CreateRack {
        rack: ret_rack.clone(),
    })
    .expect("CreateRack must accept fresh Return rack");
    assert_eq!(p.rack(ret_id).unwrap().role(), RackRole::Return);

    // Sneaky RemoveRack + CreateRack changing RackRole in one tx is rejected!
    let ret_as_bus = Rack::bus(ret_id, "Morph Attempt");
    let err = p
        .apply_transaction_validated(&[
            Edit::RemoveRack { id: ret_id },
            Edit::CreateRack { rack: ret_as_bus },
        ])
        .expect_err("RemoveRack + CreateRack role swap must fail");
    assert!(err.to_string().contains("Return") && err.to_string().contains("Bus"));

    // 2. UpdateRackMeta updates name, output, and sends without touching role, out gain/pan, or chain.
    let bus_id = p.max_id() + 1;
    p.apply(Edit::CreateRack {
        rack: Rack::bus(bus_id, "Drum Bus"),
    })
    .unwrap();
    let prev_gain = p.rack(voice_id).unwrap().out().gain();
    let prev_pan = p.rack(voice_id).unwrap().out().pan();
    let prev_chain = p.rack(voice_id).unwrap().chain.clone();
    p.apply(Edit::UpdateRackMeta {
        id: voice_id,
        name: Some("  Lead Bus  ".into()),
        output: Some(RackRef::Rack(bus_id)),
        sends: Some(vec![RackSend::new(ret_id, 0.35).unwrap()]),
    })
    .expect("UpdateRackMeta must succeed");
    let updated_rack = p.rack(voice_id).unwrap();
    assert_eq!(updated_rack.name, "Lead Bus");
    assert_eq!(updated_rack.role(), RackRole::Voice);
    assert_eq!(updated_rack.out().output(), RackRef::Rack(bus_id));
    assert_eq!(updated_rack.out().sends().len(), 1);
    assert_eq!(updated_rack.out().sends()[0].target(), ret_id);
    assert_eq!(updated_rack.out().gain(), prev_gain);
    assert_eq!(updated_rack.out().pan(), prev_pan);
    assert_eq!(updated_rack.chain, prev_chain);

    assert!(
        p.apply(Edit::UpdateRackMeta {
            id: 999_999,
            name: Some("Ghost".into()),
            output: None,
            sends: None,
        })
        .is_err(),
        "UpdateRackMeta must reject missing rack"
    );

    // 3. AddEffect adds strictly new device IDs onto racks & Master and rejects duplicates/OOB.
    let eq_id = p.max_id() + 1;
    let comp_id = eq_id + 1;
    p.apply(Edit::AddEffect {
        rack: RackRef::Rack(voice_id),
        device: EffectDevice::eq(eq_id),
        index: None,
    })
    .expect("AddEffect on Voice rack must succeed");
    assert_eq!(p.device(eq_id).unwrap().0, RackRef::Rack(voice_id));

    // Duplicate device ID rejected across both same rack and Master.
    assert!(
        p.apply(Edit::AddEffect {
            rack: RackRef::Master,
            device: EffectDevice::delay(eq_id),
            index: None,
        })
        .is_err(),
        "AddEffect must reject duplicate device ID"
    );
    // Out-of-bounds index rejected.
    assert!(
        p.apply(Edit::AddEffect {
            rack: RackRef::Rack(voice_id),
            device: EffectDevice::compressor(comp_id),
            index: Some(99),
        })
        .is_err(),
        "AddEffect must reject out-of-range index"
    );
    // Explicit index 0 inserts ahead of EQ.
    p.apply(Edit::AddEffect {
        rack: RackRef::Rack(voice_id),
        device: EffectDevice::compressor(comp_id),
        index: Some(0),
    })
    .unwrap();
    assert_eq!(p.rack(voice_id).unwrap().chain[0].id, comp_id);
    assert_eq!(p.rack(voice_id).unwrap().chain[1].id, eq_id);

    // 4. UpdateEffect updates name, bypassed, and same-kind patch; rejects cross-kind mutations!
    let next_eq = EqPatch {
        low_db: 3.5,
        hpf_hz: 80.0,
        ..EqPatch::default()
    };
    p.apply(Edit::UpdateEffect {
        device: eq_id,
        name: Some("  Warm EQ  ".into()),
        bypassed: Some(true),
        kind: Some(EffectKind::Eq(next_eq)),
    })
    .expect("UpdateEffect with matching EffectKind must succeed");
    let (_, eq_dev) = p.device(eq_id).unwrap();
    assert_eq!(eq_dev.name, "Warm EQ");
    assert!(eq_dev.bypassed);
    assert_eq!(eq_dev.kind, EffectKind::Eq(next_eq));

    let err = p
        .apply(Edit::UpdateEffect {
            device: eq_id,
            name: None,
            bypassed: None,
            kind: Some(EffectDevice::delay(eq_id).kind),
        })
        .expect_err("UpdateEffect must reject EQ -> Delay kind swap");
    assert!(err.to_string().contains("EQ") && err.to_string().contains("Delay"));

    // Sneaky RemoveEffect + AddEffect swapping EffectKind in one tx is also rejected!
    let err = p
        .apply_transaction_validated(&[
            Edit::RemoveEffect { device: eq_id },
            Edit::AddEffect {
                rack: RackRef::Master,
                device: EffectDevice::reverb(eq_id),
                index: None,
            },
        ])
        .expect_err("RemoveEffect + AddEffect kind swap must fail");
    assert!(err.to_string().contains("EQ") && err.to_string().contains("Reverb"));

    // 5. MoveEffect reorders within a rack and moves across racks & Master preserving
    //    id, name, bypassed, kind, AND Macro bindings!
    let mut mac = MacroControl::new(0, "Tone");
    mac.bindings.push(MacroBinding::new(
        ParamRef::Effect {
            device: eq_id,
            param: EffectParam::Low,
        },
        0.2,
        0.8,
    ));
    p.apply(Edit::PutMacro { macro_control: mac }).unwrap();

    // Same-rack reorder: move EQ ahead of Comp (slot 0).
    p.apply(Edit::MoveEffect {
        device: eq_id,
        target_rack: RackRef::Rack(voice_id),
        target_slot: Some(0),
    })
    .unwrap();
    assert_eq!(p.rack(voice_id).unwrap().chain[0].id, eq_id);
    assert_eq!(p.rack(voice_id).unwrap().chain[1].id, comp_id);

    // Move across Voice racks.
    p.apply(Edit::MoveEffect {
        device: eq_id,
        target_rack: RackRef::Rack(other_voice_id),
        target_slot: None,
    })
    .unwrap();
    assert_eq!(p.device(eq_id).unwrap().0, RackRef::Rack(other_voice_id));
    assert_eq!(p.device(eq_id).unwrap().1.name, "Warm EQ");
    assert!(p.device(eq_id).unwrap().1.bypassed);
    assert_eq!(p.device(eq_id).unwrap().1.kind, EffectKind::Eq(next_eq));
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 1);

    // Move onto Master at slot 0.
    p.apply(Edit::MoveEffect {
        device: eq_id,
        target_rack: RackRef::Master,
        target_slot: Some(0),
    })
    .unwrap();
    assert_eq!(p.device(eq_id).unwrap().0, RackRef::Master);
    assert_eq!(p.master.chain[0].id, eq_id);
    assert_eq!(p.device(eq_id).unwrap().1.name, "Warm EQ");
    assert!(p.device(eq_id).unwrap().1.bypassed);
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 1);

    // Out-of-bounds MoveEffect target_slot is rejected.
    assert!(p
        .apply(Edit::MoveEffect {
            device: eq_id,
            target_rack: RackRef::Master,
            target_slot: Some(99),
        })
        .is_err());

    // 6. RemoveEffect removes from rack or Master, prunes stale Macro bindings, and rejects missing IDs.
    p.apply(Edit::RemoveEffect { device: eq_id }).unwrap();
    assert!(p.device(eq_id).is_none());
    assert!(
        p.macro_control(0).unwrap().bindings.is_empty(),
        "RemoveEffect must prune stale Macro bindings"
    );
    assert!(p.apply(Edit::RemoveEffect { device: eq_id }).is_err());

    // 7. diff_project_edits round-trips complex rack/chain changes using only typed rack/effect/param edits!
    let before = p.clone();
    let mut after = before.clone();
    // Create a brand new Return rack with a moved device + brand new device.
    let new_ret_id = after.max_id() + 1;
    let new_dly_id = new_ret_id + 1;
    let mut new_ret = Rack::return_rack(new_ret_id, "Delay Return")
        .with_out_gain(0.72)
        .and_then(|r| r.with_out_pan(-0.25))
        .unwrap();
    // Move comp_id from voice_id to new_ret, rename & bypass it, and put a brand new Delay ahead of it.
    let mut moved_comp = after.rack_mut(voice_id).unwrap().chain.remove(0);
    assert_eq!(moved_comp.id, comp_id);
    moved_comp.name = "Ret Comp".into();
    moved_comp.bypassed = true;
    new_ret.chain.push(EffectDevice::delay(new_dly_id));
    new_ret.chain.push(moved_comp);
    after.racks.push(new_ret);

    // Update voice_id metadata + out gain/pan, and Master out gain/pan + add a Master Limiter.
    let lim_id = new_dly_id + 1;
    let rack = after.rack_mut(voice_id).unwrap();
    rack.name = "Lead Strip".into();
    rack.set_out_gain(1.25).unwrap();
    rack.set_out_pan(0.4).unwrap();
    rack.add_send(RackSend::new(new_ret_id, 0.5).unwrap())
        .unwrap();
    after.master.set_out_gain(0.92).unwrap();
    after.master.set_out_pan(-0.1).unwrap();
    after.master.chain.insert(0, EffectDevice::limiter(lim_id));

    let edits = diff_project_edits(&before, &after);
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::CreateRack { rack } if rack.id == new_ret_id
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::UpdateRackMeta { id, name: Some(n), .. } if *id == voice_id && n == "Lead Strip"
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Rack(id),
                param: OutParam::Gain,
            },
            value,
        } if *id == voice_id && (*value - 1.25).abs() < 1e-6
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Pan,
            },
            value,
        } if (*value + 0.1).abs() < 1e-6
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::MoveEffect {
            device,
            target_rack: RackRef::Rack(r_id),
            ..
        } if *device == comp_id && *r_id == new_ret_id
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::UpdateEffect {
            device,
            name: Some(n),
            bypassed: Some(true),
            kind: None,
        } if *device == comp_id && n == "Ret Comp"
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::AddEffect {
            rack: RackRef::Master,
            device,
            index: None | Some(0),
        } if device.id == lim_id
    )));

    let mut rebuilt = before.clone();
    rebuilt
        .apply_transaction_validated(&edits)
        .expect("diff_project_edits forward round-trip must succeed");
    assert_eq!(rebuilt.racks, after.racks);
    assert_eq!(rebuilt.master, after.master);

    // Reverse diff (removing new rack/effects & moving comp back) also round-trips cleanly!
    let reverse_edits = diff_project_edits(&after, &before);
    assert!(reverse_edits.iter().any(|e| matches!(
        e,
        Edit::RemoveEffect { device } if *device == lim_id
    )));
    assert!(reverse_edits.iter().any(|e| matches!(
        e,
        Edit::RemoveRack { id } if *id == new_ret_id
    )));
    rebuilt
        .apply_transaction_validated(&reverse_edits)
        .expect("diff_project_edits reverse round-trip must succeed");
    assert_eq!(rebuilt.racks, before.racks);
    assert_eq!(rebuilt.master, before.master);
}

#[test]
fn dangling_cable_is_rejected_at_zone_boundary_before_score_patch() {
    let mut project = Project::demo();
    let err = project.racks[0]
        .voice_patch_mut()
        .unwrap()
        .try_edit_zone_at(0, |z| {
            z.add_cable(PatchCable::new(999, 1, 999, InPort::In, 1.0))
        })
        .expect_err("RackZone::add_cable must reject dangling cable target before compilation");
    assert!(
        format!("{err:#}").contains("999"),
        "error should identify dangling cable target, got: {err:#}"
    );
}

#[test]
fn reorder_lane_moves_lane_validates_bounds_and_round_trips_diff() {
    let before = Project::demo();
    assert!(before.lanes.len() >= 3);
    let mut after = before.clone();
    let lane_ids: Vec<Id> = before.lanes.iter().map(|l| l.id).collect();
    let last_id = *lane_ids.last().unwrap();

    after
        .apply(Edit::ReorderLane {
            lane: last_id,
            target_index: 0,
        })
        .unwrap();
    assert_eq!(after.lanes[0].id, last_id);
    assert_eq!(after.lanes[1].id, lane_ids[0]);

    assert!(
        after
            .apply(Edit::ReorderLane {
                lane: last_id,
                target_index: after.lanes.len(),
            })
            .is_err(),
        "out-of-range target_index must fail"
    );
    assert!(
        after
            .apply(Edit::ReorderLane {
                lane: 999_999,
                target_index: 0,
            })
            .is_err(),
        "missing lane id must fail"
    );

    let edits = cadence_model::take::diff_project_edits(&before, &after);
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::ReorderLane {
            lane,
            target_index: 0,
        } if *lane == last_id
    )));
    let mut rebuilt = before.clone();
    rebuilt.apply_transaction_validated(&edits).unwrap();
    let rebuilt_ids: Vec<Id> = rebuilt.lanes.iter().map(|l| l.id).collect();
    let after_ids: Vec<Id> = after.lanes.iter().map(|l| l.id).collect();
    assert_eq!(rebuilt_ids, after_ids);
}

#[test]
fn node_body_summary_names_scalar_parameters() {
    let apply = |op: TransformOp, side: Vec<Id>| NodeBody::Apply {
        op,
        bypassed: false,
        main: 1,
        side,
    };
    let cases = [
        (
            apply(
                TransformOp::Chance {
                    probability: 0.3,
                    seed: 1,
                },
                Vec::new(),
            ),
            "Chance 30%",
        ),
        (
            apply(TransformOp::Swing { amount: 0.18 }, Vec::new()),
            "Swing 18%",
        ),
        (
            apply(TransformOp::Velocity { scale: 0.6 }, Vec::new()),
            "Velocity 60%",
        ),
        (
            apply(
                TransformOp::Control {
                    target: "cutoff".into(),
                },
                vec![2],
            ),
            "Control cutoff",
        ),
        (
            apply(TransformOp::TimeScale { num: 3, den: 1 }, Vec::new()),
            "Time scale ×3",
        ),
        (
            apply(TransformOp::TimeScale { num: 3, den: 2 }, Vec::new()),
            "Time scale ×3/2",
        ),
        (
            apply(TransformOp::Ratchet { count: 2 }, Vec::new()),
            "Ratchet ×2",
        ),
        (
            apply(TransformOp::Transpose { semitones: 12 }, Vec::new()),
            "Transpose +12 st",
        ),
        (
            apply(TransformOp::Transpose { semitones: -5 }, Vec::new()),
            "Transpose -5 st",
        ),
        (
            apply(TransformOp::Shift { steps: -2 }, Vec::new()),
            "Shift -2",
        ),
        (
            apply(TransformOp::Every { interval: 4 }, vec![2]),
            "Every 4",
        ),
        (
            apply(
                TransformOp::Arp {
                    mode: ArpMode::Up,
                    rate: 2,
                },
                Vec::new(),
            ),
            "Arp up ×2",
        ),
        (
            apply(
                TransformOp::RangeFold {
                    low_midi: 36,
                    high_midi: 48,
                },
                Vec::new(),
            ),
            "Range fold C2–C3",
        ),
        (
            NodeBody::Euclidean {
                pulses: 5,
                steps: 16,
                rotation: 0,
            },
            "Euclidean 5/16",
        ),
        (apply(TransformOp::Reverse, Vec::new()), "Reverse"),
        (apply(TransformOp::Stack, vec![2]), "Stack"),
        (
            NodeBody::Variation {
                base: 1,
                changes: vec![StepChange::rest(0), StepChange::rest(2)],
            },
            "Variation (2)",
        ),
    ];
    for (body, expected) in cases {
        assert_eq!(body.summary(), expected);
    }
}

#[test]
fn nudged_moves_the_primary_parameter_in_fine_and_coarse_steps() {
    let apply = |op: TransformOp| NodeBody::Apply {
        op,
        bypassed: false,
        main: 1,
        side: Vec::new(),
    };
    let chance = apply(TransformOp::Chance {
        probability: 0.3,
        seed: 7,
    });
    assert_eq!(
        chance.nudged(1, false),
        Some(apply(TransformOp::Chance {
            probability: 0.35,
            seed: 7,
        }))
    );
    assert_eq!(
        chance.nudged(-1, true),
        Some(apply(TransformOp::Chance {
            probability: 0.15,
            seed: 7,
        }))
    );
    assert_eq!(
        apply(TransformOp::Swing { amount: 0.18 }).nudged(1, false),
        Some(apply(TransformOp::Swing { amount: 0.19 }))
    );
    assert_eq!(
        apply(TransformOp::Velocity { scale: 1.0 }).nudged(1, true),
        Some(apply(TransformOp::Velocity { scale: 1.2 }))
    );
    assert_eq!(
        apply(TransformOp::Transpose { semitones: 0 }).nudged(1, true),
        Some(apply(TransformOp::Transpose { semitones: 12 }))
    );
    assert_eq!(
        apply(TransformOp::TimeScale { num: 2, den: 1 }).nudged(1, false),
        Some(apply(TransformOp::TimeScale { num: 3, den: 1 }))
    );
    assert_eq!(
        apply(TransformOp::Shift { steps: 0 }).nudged(-1, true),
        Some(apply(TransformOp::Shift { steps: -4 }))
    );
}

#[test]
fn nudged_parameters_stop_at_the_bounds_validation_enforces() {
    let apply = |op: TransformOp, side: Vec<Id>| NodeBody::Apply {
        op,
        bypassed: false,
        main: 1,
        side,
    };
    let held = |body: NodeBody, direction: i32| {
        let mut current = body;
        for _ in 0..200 {
            current = current
                .nudged(direction, true)
                .expect("body has a parameter");
        }
        current
    };
    assert_eq!(
        held(apply(TransformOp::Swing { amount: 0.2 }, Vec::new()), 1),
        apply(
            TransformOp::Swing {
                amount: *SWING_AMOUNT.end()
            },
            Vec::new()
        )
    );
    assert_eq!(
        held(apply(TransformOp::Velocity { scale: 0.5 }, Vec::new()), 1),
        apply(
            TransformOp::Velocity {
                scale: *VELOCITY_SCALE.end()
            },
            Vec::new()
        )
    );
    assert_eq!(
        held(
            apply(
                TransformOp::Chance {
                    probability: 0.5,
                    seed: 1
                },
                Vec::new()
            ),
            -1
        ),
        apply(
            TransformOp::Chance {
                probability: 0.0,
                seed: 1
            },
            Vec::new()
        )
    );
    assert_eq!(
        held(apply(TransformOp::Ratchet { count: 2 }, Vec::new()), 1),
        apply(
            TransformOp::Ratchet {
                count: *RATCHET_COUNT.end()
            },
            Vec::new()
        )
    );
    assert_eq!(
        held(apply(TransformOp::Every { interval: 4 }, vec![2]), -1),
        apply(
            TransformOp::Every {
                interval: *EVERY_INTERVAL.start()
            },
            vec![2]
        )
    );
    assert_eq!(
        held(
            apply(TransformOp::Transpose { semitones: 0 }, Vec::new()),
            1
        ),
        apply(
            TransformOp::Transpose {
                semitones: *TRANSPOSE_SEMITONES.end()
            },
            Vec::new()
        )
    );
    assert_eq!(
        held(
            NodeBody::Euclidean {
                pulses: 3,
                steps: 8,
                rotation: 0
            },
            1
        ),
        NodeBody::Euclidean {
            pulses: 8,
            steps: 8,
            rotation: 0
        }
    );
}

#[test]
fn bodies_without_a_scalar_parameter_do_not_nudge() {
    for body in [
        NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
        NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "cutoff".into(),
            },
            bypassed: false,
            main: 1,
            side: vec![2],
        },
        NodeBody::Rhythm { steps: vec![true] },
        NodeBody::Variation {
            base: 1,
            changes: Vec::new(),
        },
    ] {
        assert_eq!(body.nudged(1, false), None);
    }
}

#[test]
fn derives_from_follows_sources_to_any_depth_and_not_the_other_way() {
    let mut p = Project::empty();
    let notes = |id: Id, name: &str| {
        Node::named(
            id,
            name,
            NodeBody::Notes {
                length_steps: 1,
                events: vec![note_ev(0, 1, 1.0)],
            },
        )
    };
    p.nodes.push(notes(1, "Motif"));
    p.nodes.push(notes(2, "Other"));
    p.nodes.push(Node::named(
        3,
        "Fast",
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 2, den: 1 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        4,
        "Loose",
        NodeBody::Apply {
            op: TransformOp::Chance {
                probability: 0.5,
                seed: 1,
            },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    assert!(p.derives_from(3, 1));
    assert!(p.derives_from(4, 1), "two levels down");
    assert!(p.derives_from(4, 3));
    assert!(
        !p.derives_from(1, 4),
        "a source does not derive from its consumer"
    );
    assert!(!p.derives_from(4, 2));
    assert!(!p.derives_from(1, 1), "a node does not derive from itself");
}

#[test]
fn chain_lists_the_main_inputs_from_the_source_up_to_the_node() {
    let mut p = Project::empty();
    p.nodes.push(Node::named(
        1,
        "Motif",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![note_ev(0, 1, 1.0)],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "Gate",
        NodeBody::Rhythm {
            steps: vec![true, false],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "Masked",
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "Swung",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.2 },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::new(
        5,
        NodeBody::Variation {
            base: 4,
            changes: Vec::new(),
        },
    ));
    assert_eq!(p.chain(4), [1, 3, 4], "side inputs are not on the chain");
    assert_eq!(p.chain(5), [1, 3, 4, 5]);
    assert_eq!(p.chain(1), [1]);
    assert!(p.chain(99).is_empty());
}

#[test]
fn with_main_source_moves_only_the_main_input() {
    let mask = NodeBody::Apply {
        op: TransformOp::Mask,
        bypassed: false,
        main: 1,
        side: vec![2],
    };
    assert_eq!(mask.main_source(), Some(1));
    assert_eq!(
        mask.with_main_source(7),
        Some(NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: 7,
            side: vec![2],
        })
    );
    let stack = NodeBody::Apply {
        op: TransformOp::Stack,
        bypassed: false,
        main: 1,
        side: vec![2, 3],
    };
    assert_eq!(
        stack.with_main_source(7),
        Some(NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: 7,
            side: vec![2, 3],
        })
    );
    let variation = NodeBody::Variation {
        base: 1,
        changes: vec![StepChange::rest(0)],
    };
    assert_eq!(
        variation
            .with_main_source(7)
            .and_then(|body| body.main_source()),
        Some(7)
    );
    let literal = NodeBody::Rhythm { steps: vec![true] };
    assert_eq!(literal.main_source(), None);
    assert_eq!(literal.with_main_source(7), None);
}

#[test]
fn a_fixed_note_is_never_re_pitched_by_key_harmony_transposition_or_folding() {
    let mut p = Project::empty();
    let fixed = NoteEvent::midi(0, 36);
    let melodic = NoteEvent::degree(1, 1);
    p.nodes.push(Node::named(
        1,
        "Hits",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![fixed.clone(), melodic.clone()],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "Line",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 2,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 4.0,
            }],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "Followed",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "Up",
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 7 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        5,
        "Folded",
        NodeBody::Apply {
            op: TransformOp::RangeFold {
                low_midi: 72,
                high_midi: 84,
            },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    let heard = |p: &Project, node: Id, step: i64| {
        let events = crate::evaluate::evaluate_notes_at(p, node, step).unwrap();
        p.midi_of(events[0].event.pitch)
    };
    let melodic_before = heard(&p, 1, 1);
    for transform in [3, 4, 5] {
        assert_eq!(
            heard(&p, transform, 0),
            36,
            "node {transform} left the hit alone"
        );
        assert_ne!(
            heard(&p, transform, 1),
            melodic_before,
            "node {transform} moved the degree note"
        );
    }

    // Voice transpose moves degree notes and leaves fixed notes where they were written.
    let lane = Lane::new(9, "Kit", 1);
    let voice = VoiceSlots {
        transpose: Some(12),
        ..VoiceSlots::default()
    };
    let (mut hit, mut note) = (fixed.clone(), melodic.clone());
    p.apply_voice_for_placement(&p.definition_context(), &lane, None, &voice, &mut hit);
    p.apply_voice_for_placement(&p.definition_context(), &lane, None, &voice, &mut note);
    assert_eq!(hit.pitch, Pitch::Midi(36));
    assert_eq!(p.midi_of(note.pitch), melodic_before + 12);

    // Changing the key moves the melody and not the hit.
    p.root_midi += 2;
    assert_eq!(heard(&p, 1, 0), 36);
    assert_eq!(heard(&p, 1, 1), melodic_before + 2);
}

#[test]
fn placement_param_address_evaluates_live_macro_and_prunes_on_remove() {
    use cadence_model::macros::{MacroBinding, MacroControl};
    use cadence_model::params::ParamRef;
    use cadence_model::params::VoiceSlotParam;

    let mut p = Project::demo();
    let pl_id = p.lanes[0].placements[0].id;
    let addr = ParamRef::Placement {
        placement: pl_id,
        slot: VoiceSlotParam::Dynamics,
    };

    p.apply(Edit::SetParam {
        address: addr,
        value: 0.5,
    })
    .unwrap();
    assert!((p.read_param_native(addr).unwrap() - 0.5).abs() < 1e-6);

    p.macros.push(MacroControl {
        index: 0,
        name: "Clip Dyn".into(),
        value: 1.0,
        bindings: vec![MacroBinding {
            target: addr,
            min: 0.0,
            max: 1.0,
        }],
    });
    p.validate().unwrap();
    let resolved = p.resolve_param_native_at(addr, Some(0), &[]).unwrap();
    assert!((resolved - 2.0).abs() < 1e-6);

    p.apply(Edit::RemovePlacement { id: pl_id }).unwrap();
    assert!(p.macros[0].bindings.is_empty());
    p.validate().unwrap();
}

/// Two bars of a literal Notes node placed on one lane of a default synth.
fn one_lane_song(length_steps: u32, events: Vec<NoteEvent>) -> Project {
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(2).unwrap();
    p.racks.push(cadence_sound::mixer::Rack::voice(
        11,
        "Voice",
        RackPatch::default_synth(),
    ));
    p.nodes.push(Node::named(
        1,
        "Line",
        NodeBody::Notes {
            length_steps,
            events,
        },
    ));
    let mut lane = Lane::new(30, "Line", 11);
    lane.placements.push(Placement::new(31, 1, 0, 32));
    p.lanes.push(lane);
    p
}

fn sounding(score: &cadence_playback::score::ScoreWindow, step: u64) -> Vec<(f32, u8)> {
    score
        .step_events(step)
        .iter()
        .map(|event| (event.offset, event.midi))
        .collect()
}

#[test]
fn the_song_harmony_moves_degree_notes_where_they_enter_a_chain() {
    let mut p = one_lane_song(2, vec![note_ev(0, 1, 0.5), NoteEvent::midi(1, 36)]);
    p.nodes.push(Node::named(
        2,
        "Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 3.0,
                },
            ],
        },
    ));
    let plain = p.compile().unwrap();
    let tonic = p.midi_of(Pitch::degree(1));
    let fourth = p.midi_of(Pitch::degree(4));
    assert_eq!(sounding(&plain, 0), [(0.0, tonic)]);
    assert_eq!(sounding(&plain, 16), [(0.0, tonic)]);

    p.apply(Edit::SetHarmony { node: Some(2) }).unwrap();
    let followed = p.compile().unwrap();
    assert_eq!(
        sounding(&followed, 0),
        [(0.0, tonic)],
        "bar 1 is on the tonic"
    );
    assert_eq!(
        sounding(&followed, 16),
        [(0.0, fourth)],
        "bar 2 follows the harmony"
    );
    assert_eq!(
        sounding(&followed, 17),
        [(0.0, 36)],
        "a fixed note stays where it is"
    );
    assert_eq!(
        p.consumers(2).len(),
        1,
        "the song counts as a reader of its harmony"
    );

    // The node on its own is unchanged: the harmony is context, not part of the notes.
    assert_eq!(
        evaluate_notes_at(&p, 1, 16).unwrap()[0].event.pitch,
        Pitch::degree(1)
    );

    // A transform after the source sees harmonised notes: folding into one octave above
    // the fourth keeps the fourth and would have moved the tonic.
    p.nodes.push(Node::named(
        3,
        "Folded",
        NodeBody::Apply {
            op: TransformOp::RangeFold {
                low_midi: fourth,
                high_midi: fourth + 11,
            },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.lanes[0].placements[0].node = 3;
    assert_eq!(sounding(&p.compile().unwrap(), 16), [(0.0, fourth)]);
    assert_eq!(sounding(&p.compile().unwrap(), 0), [(0.0, tonic + 12)]);
    p.lanes[0].placements[0].node = 1;

    // A chain that follows a harmony of its own does not also take the song's.
    p.nodes.push(Node::named(
        4,
        "Own",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 1.0,
            }],
        },
    ));
    p.nodes.push(Node::named(
        5,
        "Follows own",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side: vec![4],
        },
    ));
    assert!(!p.inheritance(5).harmony && p.inheritance(1).harmony);
    p.lanes[0].placements[0].node = 5;
    let own = p.compile().unwrap();
    assert_eq!(sounding(&own, 16), [(0.0, p.midi_of(Pitch::degree(2)))]);
    p.lanes[0].placements[0].node = 1;

    // A placement exception is a written note too, and follows the harmony.
    p.lanes[0].placements[0]
        .exceptions
        .push(StepChange::events(18, vec![note_ev(18, 2, 0.5)]));
    assert_eq!(
        sounding(&p.compile().unwrap(), 18),
        [(0.0, p.midi_of(Pitch::degree(5)))]
    );

    // The harmony has to be a degree curve that exists.
    assert!(p.clone().apply(Edit::SetHarmony { node: Some(1) }).is_err());
    assert!(p
        .clone()
        .apply(Edit::SetHarmony { node: Some(99) })
        .is_err());
    assert!(p.clone().apply(Edit::RemoveNode { id: 2 }).is_err());
    p.apply(Edit::SetHarmony { node: None }).unwrap();
    assert_eq!(sounding(&p.compile().unwrap(), 16), [(0.0, tonic)]);
}

#[test]
fn the_song_feel_delays_odd_sixteenths_and_carries_late_hits_to_the_next_step() {
    let mut p = one_lane_song(1, vec![note_ev(0, 1, 0.2)]);
    let straight = p.compile().unwrap();
    assert!((0..8).all(|step| sounding(&straight, step).len() == 1));
    assert!((0..8).all(|step| sounding(&straight, step)[0].0 == 0.0));

    p.apply(Edit::SetFeel { amount: Some(0.25) }).unwrap();
    let swung = p.compile().unwrap();
    for step in 0..8_u64 {
        let offsets: Vec<f32> = sounding(&swung, step).iter().map(|e| e.0).collect();
        let expected = if step % 2 == 1 { 0.25 } else { 0.0 };
        assert_eq!(offsets.len(), 1, "step {step}");
        assert!(
            (offsets[0] - expected).abs() < 1e-4,
            "step {step}: {offsets:?}"
        );
    }

    // Four hits inside each step: the last one on an odd step is pushed past the end of
    // the step and sounds at the start of the next.
    p.nodes.push(Node::named(
        2,
        "Rolled",
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 4 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.lanes[0].placements[0].node = 2;
    p.apply(Edit::SetFeel { amount: Some(0.3) }).unwrap();
    let rolled = p.compile().unwrap();
    let offsets = |step: u64| -> Vec<f32> { sounding(&rolled, step).iter().map(|e| e.0).collect() };
    let close = |got: &[f32], want: &[f32]| {
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3)
    };
    assert!(close(&offsets(1), &[0.3, 0.55, 0.8]), "{:?}", offsets(1));
    assert!(
        close(&offsets(2), &[0.0, 0.05, 0.25, 0.5, 0.75]),
        "{:?}",
        offsets(2)
    );
    let total: usize = (0..32).map(|step| sounding(&rolled, step).len()).sum();
    assert_eq!(
        total,
        32 * 4 - 1,
        "only the hit pushed past the placement's end is lost"
    );

    // A chain with a swing of its own keeps it and does not also take the song's.
    p.nodes.push(Node::named(
        3,
        "Own swing",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.1 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    assert!(!p.inheritance(3).feel && p.inheritance(2).feel);
    p.lanes[0].placements[0].node = 3;
    let own = p.compile().unwrap();
    assert!((sounding(&own, 1)[0].0 - 0.1).abs() < 1e-4);

    assert!(p
        .clone()
        .apply(Edit::SetFeel { amount: Some(0.6) })
        .is_err());
    p.apply(Edit::SetFeel { amount: None }).unwrap();
}

#[test]
fn the_live_window_hears_the_same_harmony_and_feel_as_the_song() {
    let mut p = one_lane_song(1, vec![note_ev(0, 1, 0.2)]);
    p.nodes.push(Node::named(
        2,
        "Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 2.0,
                },
            ],
        },
    ));
    p.apply(Edit::SetHarmony { node: Some(2) }).unwrap();
    p.apply(Edit::SetFeel { amount: Some(0.2) }).unwrap();
    let song = p.compile().unwrap();
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = p
        .compile_live_window(
            &flags,
            0,
            2,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..32_u64 {
        assert_eq!(sounding(&live, step), sounding(&song, step), "step {step}");
    }

    // A launched node reads the harmony and the swing grid by time, like the arrangement.
    p.lanes[0].placements.clear();
    p.lanes[0].launch.push(Launchable::new(1));
    let launched = [Override {
        lane: 30,
        entry: Launchable::new(1),
        anchor: 0,
    }];
    let over = p
        .compile_live_window(
            &flags,
            0,
            2,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &launched,
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..32_u64 {
        assert_eq!(
            sounding(&over, step),
            sounding(&song, step),
            "launched, step {step}"
        );
    }
}

#[test]
fn song_context_sounds_the_same_as_the_transforms_it_replaces() {
    // A lane that follows the song harmony and feel plays what the same notes play with
    // `Follow` and `Swing` wired into its chain.
    let line = vec![
        note_ev(0, 1, 0.4),
        note_ev(1, 3, 0.4),
        note_ev(3, 5, 0.4),
        note_ev(4, 2, 0.4),
    ];
    let harmony = Node::named(
        2,
        "Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 8,
                    value: -2.0,
                },
                ValuePoint {
                    step: 16,
                    value: 3.0,
                },
            ],
        },
    );

    let mut by_context = one_lane_song(5, line.clone());
    by_context.nodes.push(harmony.clone());
    by_context.harmony = Some(2);
    by_context.feel = Some(0.18);
    by_context.validate().unwrap();

    let mut by_chain = one_lane_song(5, line);
    by_chain.nodes.push(harmony);
    by_chain.nodes.push(Node::named(
        3,
        "Followed",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    by_chain.nodes.push(Node::named(
        4,
        "Swung",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.18 },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    by_chain.lanes[0].placements[0].node = 4;
    by_chain.validate().unwrap();

    let (context, chain) = (by_context.compile().unwrap(), by_chain.compile().unwrap());
    for step in 0..32_u64 {
        assert_eq!(
            sounding(&context, step),
            sounding(&chain, step),
            "step {step}"
        );
    }
}

#[test]
fn a_section_sets_the_key_and_harmony_for_every_lane_inside_it() {
    let mut p = one_lane_song(2, vec![note_ev(0, 1, 0.4), note_ev(1, 3, 0.4)]);
    let curve = |id: Id, name: &str, points: &[(u32, f32)]| {
        Node::named(
            id,
            name,
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 16,
                mode: ValueMode::Hold,
                points: points
                    .iter()
                    .map(|&(step, value)| ValuePoint { step, value })
                    .collect(),
            },
        )
    };
    p.nodes.push(curve(2, "Song harmony", &[(0, 1.0)]));
    p.nodes
        .push(curve(3, "Chorus harmony", &[(0, 0.0), (8, 4.0)]));
    p.harmony = Some(2);
    let song_root = p.root_midi;
    let major = vec![0, 2, 4, 5, 7, 9, 11];

    // Bar 2 is a chorus a fourth up, in major, with a harmony of its own.
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.conductor.key = Some(Key::new(song_root + 5, major.clone()).unwrap());
    chorus.conductor.harmony = Some(3);
    p.apply(Edit::PutSection { section: chorus }).unwrap();
    let place = |id: Id, start_step: u32| Edit::PutInstance {
        instance: SectionInstance::new(id, 40, start_step),
    };
    p.apply(place(1, 16)).unwrap();

    let score = p.compile().unwrap();
    let in_song = |degree: i16| cadence_music::pitch::pitch_midi(song_root, &p.scale, degree, 0, 0);
    let in_chorus = |degree: i16| cadence_music::pitch::pitch_midi(song_root + 5, &major, degree, 0, 0);
    // Bar 1: the song key and the song harmony (+1 degree).
    assert_eq!(sounding(&score, 0), [(0.0, in_song(2))]);
    assert_eq!(sounding(&score, 1), [(0.0, in_song(4))]);
    // Bar 2: the chorus key, and the chorus harmony read from the chorus's own start.
    assert_eq!(sounding(&score, 16), [(0.0, in_chorus(1))]);
    assert_eq!(sounding(&score, 17), [(0.0, in_chorus(3))]);
    assert_eq!(
        sounding(&score, 24),
        [(0.0, in_chorus(5))],
        "its curve's step 8"
    );
    assert_eq!(p.key_at(0), (song_root, p.scale.as_slice()));
    assert_eq!(p.key_at(20), (song_root + 5, major.as_slice()));
    assert_eq!(p.harmony_at(20), Some((3, 4)));
    assert_eq!(p.harmony_at(4), Some((2, 4)));
    assert_eq!(p.consumers(3)[0].kind, "section");

    // A transposing transform works in the key the notes sound in.
    p.nodes.push(Node::named(
        4,
        "Up a third",
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 4 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.lanes[0].placements[0].node = 4;
    let transposed = p.compile().unwrap();
    assert_eq!(sounding(&transposed, 16), [(0.0, in_chorus(1) + 4)]);
    p.lanes[0].placements[0].node = 1;

    // The node on its own is still in the song key with no harmony.
    assert_eq!(
        p.midi_of(evaluate_notes_at(&p, 1, 16).unwrap()[0].event.pitch),
        in_song(1)
    );

    // Placed again, the chorus brings its key, and its harmony starts over there.
    p.bars = cadence_music::tempo::BarCount::new(4).unwrap();
    p.lanes[0].placements[0].length_steps = 64;
    p.apply(place(2, 48)).unwrap();
    assert_eq!(p.key_at(40).0, song_root, "between the two the song's key");
    assert_eq!(p.key_at(48).0, song_root + 5);
    assert_eq!(p.harmony_at(58), Some((3, 10)));
    assert_eq!(p.harmony_at(40), Some((2, 40)));
    let again = p.compile().unwrap();
    assert_eq!(sounding(&again, 48), sounding(&again, 16));
    assert_eq!(sounding(&again, 56), sounding(&again, 24));
    assert_eq!(
        p.form()
            .iter()
            .map(|(instance, section)| (instance.start_step, section.name.as_str()))
            .collect::<Vec<_>>(),
        [(16, "Chorus"), (48, "Chorus")]
    );
    assert_eq!(p.instances_of(40).len(), 2);

    // Instances do not lie over one another, and they fit the song.
    assert!(p.clone().apply(place(3, 24)).is_err());
    assert!(p.clone().apply(place(3, 56)).is_err());
    assert!(p
        .clone()
        .apply(Edit::PutInstance {
            instance: SectionInstance::new(3, 99, 0),
        })
        .is_err());

    // Removing a section removes every instance of it.
    let mut without = p.clone();
    without.apply(Edit::RemoveSection { id: 40 }).unwrap();
    assert!(without.instances.is_empty());
    let mut one_left = p.clone();
    one_left.apply(Edit::RemoveInstance { id: 1 }).unwrap();
    assert_eq!(one_left.key_at(20).0, song_root);
    assert_eq!(one_left.key_at(50).0, song_root + 5);

    // A section's context has to be valid.
    let mut bad = Section::new(42, "Bad", 16);
    bad.conductor.harmony = Some(1);
    assert!(p.clone().apply(Edit::PutSection { section: bad }).is_err());
    // Key rejects invalid root MIDI or malformed scale intervals at construction.
    assert!(Key::new(128, vec![0, 2, 4]).is_err());
    assert!(Key::new(60, Vec::new()).is_err());
    assert!(Key::new(60, (0..13).collect()).is_err());
    assert!(Key::new(60, vec![1, 3, 5]).is_err());
    assert!(Key::new(60, vec![0, 5, 3]).is_err());
    assert!(Key::new(60, vec![0, 2, 2]).is_err());
    assert!(Key::new(60, vec![0, 2, 12]).is_err());
    assert!(Key::new(60, vec![-1, 2, 4]).is_err());
}

#[test]
fn the_live_window_hears_section_context_like_the_song() {
    let mut p = one_lane_song(2, vec![note_ev(0, 1, 0.4), note_ev(1, 3, 0.4)]);
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.conductor.key = Some(Key::new(p.root_midi + 5, vec![0, 2, 4, 5, 7, 9, 11]).unwrap());
    p.apply(Edit::PutSection { section: chorus }).unwrap();
    p.apply(Edit::PutInstance {
        instance: SectionInstance::new(1, 40, 16),
    })
    .unwrap();
    let song = p.compile().unwrap();
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = p
        .compile_live_window(
            &flags,
            0,
            2,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..32_u64 {
        assert_eq!(sounding(&live, step), sounding(&song, step), "step {step}");
    }
    assert_ne!(sounding(&song, 0), sounding(&song, 16));
}

#[test]
fn pointer_counts_agree_with_consumers_for_every_node() {
    let mut p = Project::demo();
    p.harmony = p
        .nodes
        .iter()
        .find(|node| p.node_type(node.id).ok() == Some(NodeType::Values(ValueUnit::Degrees)))
        .map(|node| node.id);
    let counts = p.pointer_counts();
    for node in &p.nodes {
        assert_eq!(
            counts.get(&node.id).copied().unwrap_or(0),
            p.consumers(node.id).len(),
            "{}",
            node.display_name()
        );
    }
    assert!(counts.values().any(|&readers| readers > 1));
}

#[test]
fn node_notes_at_is_what_the_compiler_writes_for_the_step() {
    let mut p = one_lane_song(
        2,
        vec![
            note_ev(0, 1, 0.4),
            note_ev(1, 3, 0.4)
                .with_chord(vec![ChordTone {
                    pitch: Pitch::degree(5),
                    velocity: Velocity::new(0.6).unwrap(),
                    gate: NoteGate::new(0.3).unwrap(),
                }])
                .unwrap(),
        ],
    );
    p.nodes.push(Node::named(
        2,
        "Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 2.0,
                },
            ],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "Rolled",
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 4 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.lanes[0].placements[0].node = 3;
    p.lanes[0].voice = VoiceSlots {
        transpose: Some(12),
        dynamics: Some(0.5),
        feel: None,
    };
    p.harmony = Some(2);
    p.feel = Some(0.3);
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.conductor.key = Some(Key::new(p.root_midi + 5, vec![0, 2, 4, 5, 7, 9, 11]).unwrap());
    p.sections.push(chorus);
    p.instances.push(SectionInstance::new(1, 40, 16));
    p.validate().unwrap();

    let score = p.compile().unwrap();
    let lane = p.lanes[0].clone();
    let placement_voice = p.lanes[0].placements[0].voice;
    for step in 0..32_u64 {
        let mut expected: Vec<(f32, u8)> = Vec::new();
        for event in score.step_events(step) {
            expected.push((event.offset, event.midi));
            expected.extend(
                event
                    .chord_tones()
                    .iter()
                    .map(|tone| (event.offset, tone.midi)),
            );
        }
        let mut notes: Vec<(f32, u8)> = p
            .node_notes_at(
                &lane,
                3,
                &placement_voice,
                ContextMode::Follow,
                None,
                step,
                step as i64,
                step.checked_sub(1).map(|s| s as i64),
                &[],
            )
            .unwrap()
            .into_iter()
            .map(|note| (note.offset, note.midi))
            .collect();
        let by_time = |a: &(f32, u8), b: &(f32, u8)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        expected.sort_by(by_time);
        notes.sort_by(by_time);
        assert_eq!(notes, expected, "step {step}");
    }
}

/// The values compiled for the demo's driven rack output gain, one per step of the window.
fn demo_gain_curve(score: &cadence_playback::score::ScoreWindow) -> Vec<f32> {
    use cadence_sound::mixer::{CompiledMixerTarget, RackRef};
    score
        .mixer
        .automations
        .iter()
        .find(|a| {
            matches!(
                a.target,
                CompiledMixerTarget::OutGainScale {
                    rack: RackRef::Rack(4)
                }
            )
        })
        .expect("the demo drives rack 4's output gain")
        .points
        .iter()
        .map(|point| point.value)
        .collect()
}

#[test]
fn a_live_value_is_heard_in_place_of_the_curve_until_it_is_released() {
    use cadence_model::live::Performance;
    let p = Project::demo();
    let target = p.modulations[0].target;
    assert!(p.is_driven(target));

    let mut live = Performance::new(&p);
    let flags = LiveFlags::default();
    let driven = demo_gain_curve(&live.compile(&p, &flags, None).unwrap());
    assert!(
        driven.iter().any(|v| (v - driven[0]).abs() > 1e-3),
        "the curve moves"
    );

    // A live value is heard at once, on every step of the window.
    let sequence = live.sequence;
    live.set_live_value(target, Some(0.25), "ride".into());
    assert!(live.sequence > sequence, "the audio score is refreshed");
    assert_eq!(live.live_value(target), Some(0.25));
    let ridden = demo_gain_curve(&live.compile(&p, &flags, None).unwrap());
    assert!(ridden.iter().all(|v| (v - 0.25).abs() < 1e-6), "{ridden:?}");

    // Released, the curve is back unchanged.
    live.set_live_value(target, None, "release".into());
    assert_eq!(live.live_value(target), None);
    assert_eq!(
        demo_gain_curve(&live.compile(&p, &flags, None).unwrap()),
        driven
    );

    // Any valid address can hold a live value even after its modulation is cleared;
    // it is pruned only when the addressed entity itself disappears.
    live.set_live_value(target, Some(0.5), "ride".into());
    let mut undriven = p.clone();
    undriven.modulations.clear();
    live.update_heard_project(&undriven, &flags);
    assert_eq!(live.live_value(target), Some(0.5));

    let mut without_rack = undriven.clone();
    without_rack.ducks.clear();
    for r in &mut without_rack.racks {
        if r.out().output() == cadence_sound::mixer::RackRef::Rack(4) {
            r.set_output(cadence_sound::mixer::RackRef::Master).unwrap();
        }
    }
    without_rack.racks.retain(|r| r.id != 4);
    live.update_heard_project(&without_rack, &flags);
    assert_eq!(live.live_value(target), None);
}

#[test]
fn a_take_replays_live_values_on_the_steps_they_were_set_and_released() {
    use cadence_model::live::Performance;
    use cadence_model::take::{TakeChange, TakeJournal};
    let p = Project::demo();
    let target = p.modulations[0].target;
    let flags = LiveFlags::default();
    let driven = demo_gain_curve(&Performance::new(&p).compile(&p, &flags, None).unwrap());

    let mut journal =
        TakeJournal::open_with_sink(None, None, &p, &flags, &[], 0, None, Vec::new()).unwrap();
    let mut live = Performance::new(&p);
    live.next_step = 16;
    journal.record(&[live.set_live_value(target, Some(0.4), "ride".into())]);
    live.next_step = 32;
    journal.record(&[live.set_live_value(target, None, "release".into())]);
    let take = journal.seal(64).unwrap().unwrap();

    assert_eq!(
        take.events[0].change,
        TakeChange::LiveValue {
            target,
            value: Some(0.4)
        }
    );

    let scores = take.compile(0).unwrap();
    let replayed = demo_gain_curve(&scores[0].1);
    for step in 0..64 {
        let expected = if (16..32).contains(&step) {
            0.4
        } else {
            driven[step]
        };
        assert!(
            (replayed[step] - expected).abs() < 1e-6,
            "step {step}: {} vs {expected}",
            replayed[step]
        );
    }
}

/// A four-bar song whose one lane plays `Line` (degrees 1, 3) throughout, with a `Riff`
/// node (degrees 5, 6, 7) and a 16-step `Chorus` that plays the riff from its step 4 for
/// 8 steps, placed at steps 16 and 41.
fn song_with_a_chorus_that_plays_a_riff(phase: PhaseMode) -> Project {
    let mut p = one_lane_song(2, vec![note_ev(0, 1, 0.4), note_ev(1, 3, 0.4)]);
    p.bars = cadence_music::tempo::BarCount::new(4).unwrap();
    p.lanes[0].placements[0].length_steps = 64;
    p.nodes.push(Node::named(
        2,
        "Riff",
        NodeBody::Notes {
            length_steps: 3,
            events: vec![note_ev(0, 5, 0.4), note_ev(1, 6, 0.4), note_ev(2, 7, 0.4)],
        },
    ));
    let mut chorus = Section::new(40, "Chorus", 16);
    let mut riff_place = Placement::in_section(50, 2, 4, 8);
    riff_place.phase = phase;
    chorus.items.push(Item::Play {
        lane: 30,
        placement: riff_place,
    });
    p.sections.push(chorus);
    for (id, start_step) in [(1, 16), (2, 41)] {
        p.instances.push(SectionInstance::new(id, 40, start_step));
    }
    p.validate().unwrap();
    p
}

fn midi_at(p: &Project, score: &cadence_playback::score::ScoreWindow, step: u64) -> u8 {
    let events = sounding(score, step);
    assert_eq!(events.len(), 1, "one note at step {step}: {events:?}");
    let _ = p;
    events[0].1
}

#[test]
fn a_block_on_any_sheet_is_read_and_written_as_it_lies_on_the_song() {
    use super::{Block, BlockKind, Home};

    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    let before = p.compile().unwrap();

    // The song's own placement is its own home and reads one of the song's two clocks.
    let line = p.block(p.lanes[0].placements[0].id, None).unwrap();
    assert_eq!(line.home, Home::Song);
    assert_eq!(line.home.phases(), [PhaseMode::Song, PhaseMode::Restart]);
    assert!(p.put_block_clock(&line, PhaseMode::Section, 0).is_none());

    // The Chorus's riff lies in each instance; it is given in the one asked for, and in
    // the first when the instance asked for is not one of the Chorus's.
    let Block {
        lane,
        kind:
            BlockKind::Play {
                placement,
                phase,
                offset_steps,
            },
        home,
    } = p.block(50, Some(2)).unwrap()
    else {
        panic!("expected Play block");
    };
    assert_eq!(
        (lane, placement.start_step, placement.length_steps),
        (30, 45, 8)
    );
    assert!(matches!(home, Home::Section(at) if at.id == 2 && at.start_step == 41));
    assert_eq!((phase, offset_steps), (PhaseMode::Section, 0));
    assert_eq!(home.span(&p), (0, 64));
    assert_eq!(p.block(50, None).unwrap().start_step(), 20);
    assert_eq!(p.block(50, Some(999)).unwrap().start_step(), 20);

    // Written back unchanged from either instance, the section is what it was.
    for view in [1, 2] {
        let block = p.block(50, Some(view)).unwrap();
        let mut same = p.clone();
        same.apply(
            p.put_block(block.home, block.lane, block.as_play().unwrap().clone())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(same, p, "seen in instance {view}");
    }

    // Moved two steps later in the second instance, it moves in the section, stays on the
    // section's clock, and so plays what the node has two steps on.
    let mut moved = placement.clone();
    moved.start_step += 2;
    let mut later = p.clone();
    later
        .apply(p.put_block(home, lane, moved).unwrap())
        .unwrap();
    let item = later.sections[0].items[0].as_play().unwrap();
    assert_eq!(
        (item.start_step, item.phase, item.offset_steps),
        (6, PhaseMode::Section, 0)
    );
    let after = later.compile().unwrap();
    for instance_start in [16, 41] {
        for k in 0..6 {
            assert_eq!(
                midi_at(&later, &after, instance_start + 6 + k),
                midi_at(&p, &before, instance_start + 6 + k),
                "the riff keeps its place against the section"
            );
        }
    }

    // Its clock is set as written: restarting, the riff begins again where the block does.
    let block = later.block(50, Some(2)).unwrap();
    let mut restarts = later.clone();
    restarts
        .apply(
            later
                .put_block_clock(&block, PhaseMode::Restart, 0)
                .unwrap(),
        )
        .unwrap();
    assert_eq!(
        restarts.sections[0].items[0].as_play().unwrap().phase,
        PhaseMode::Restart
    );
    let score = restarts.compile().unwrap();
    assert_eq!(
        midi_at(&restarts, &score, 16 + 6),
        cadence_music::pitch::pitch_midi(p.root_midi, &p.scale, 5, 0, 0),
        "the block's first step plays the riff's first note"
    );

    // An item on the song's own clock stays on it when it is written back.
    let on_song = song_with_a_chorus_that_plays_a_riff(PhaseMode::Song);
    let block = on_song.block(50, Some(2)).unwrap();
    let mut same = on_song.clone();
    same.apply(
        on_song
            .put_block(block.home, block.lane, block.as_play().unwrap().clone())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(same, on_song);

    // A placement that is new to a section is written into it on the section's clock.
    let mut copy = p.block(50, Some(2)).unwrap().as_play().unwrap().clone();
    copy.id = 51;
    copy.start_step = 41;
    copy.length_steps = 4;
    let mut with_copy = p.clone();
    with_copy
        .apply(p.put_block(home, lane, copy).unwrap())
        .unwrap();
    with_copy.validate().unwrap();
    let added = with_copy.sections[0].items[1].as_play().unwrap();
    assert_eq!(
        (added.id, added.start_step, added.phase, added.offset_steps),
        (51, 0, PhaseMode::Section, 0)
    );

    // A local exception is written on the block wherever it lives.
    let mut excepted = p.clone();
    excepted
        .apply(Edit::SetException {
            placement: 50,
            step: 1,
            events: Some(vec![note_ev(1, 2, 0.4)]),
        })
        .unwrap();
    assert_eq!(
        excepted.sections[0].items[0]
            .as_play()
            .unwrap()
            .exceptions
            .len(),
        1
    );
    assert_eq!(
        excepted
            .block(50, None)
            .unwrap()
            .as_play()
            .unwrap()
            .exceptions
            .len(),
        1
    );
}

#[test]
fn a_section_plays_its_items_in_every_instance_over_the_song_beneath() {
    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    let score = p.compile().unwrap();
    let degree = |d: i16| cadence_music::pitch::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
    let line = |step: u64| degree(if step.is_multiple_of(2) { 1 } else { 3 });
    let riff = |time: u64| degree(5 + (time % 3) as i16);

    for instance_start in [16, 41] {
        // The riff plays where the item lies, counted from the instance's first step.
        for k in 0..8 {
            assert_eq!(
                midi_at(&p, &score, instance_start + 4 + k),
                riff(4 + k),
                "instance at {instance_start}, item step {k}"
            );
        }
        // Around the item, inside the instance, the song's line shows through on its own
        // clock, as it does outside every instance.
        for step in
            (instance_start..instance_start + 4).chain(instance_start + 12..instance_start + 16)
        {
            assert_eq!(midi_at(&p, &score, step), line(step), "song step {step}");
        }
    }
    assert_eq!(midi_at(&p, &score, 0), line(0));
    assert_eq!(midi_at(&p, &score, 35), line(35));
    assert_eq!(
        score.step_events(63).len(),
        1,
        "the song's placement runs to its end"
    );

    // Each event says which placement and node made it: the item's inside, the song's outside.
    let origin_at = |step: u32| {
        score
            .provenance
            .iter()
            .find(|origin| origin.song_step == step)
            .map(|origin| (origin.placement, origin.node))
    };
    assert_eq!(origin_at(20), Some((50, 2)));
    assert_eq!(origin_at(45), Some((50, 2)));
    assert_eq!(origin_at(17), Some((31, 1)));

    // The resolver says the same thing step by step.
    let sheets = p.sheets();
    assert_eq!(sheets.at(30, 19).unwrap().id(), 31);
    assert_eq!(sheets.at(30, 20).unwrap().id(), 50);
    assert_eq!(sheets.at(30, 20).unwrap().instance.map(|i| i.id), Some(1));
    assert_eq!(sheets.at(30, 27).unwrap().id(), 50);
    assert_eq!(sheets.at(30, 28).unwrap().id(), 31);
    assert_eq!(sheets.at(30, 45).unwrap().instance.map(|i| i.id), Some(2));
    assert!(sheets.at(30, 64).is_none());
    assert_eq!(
        sheets
            .lane(30)
            .iter()
            .map(|played| (played.from, played.until, played.id()))
            .collect::<Vec<_>>(),
        [
            (0, 20, 31),
            (20, 28, 50),
            (28, 45, 31),
            (45, 53, 50),
            (53, 64, 31)
        ]
    );
}

#[test]
fn an_item_reads_its_node_on_the_clock_its_phase_names() {
    let degree = |p: &Project, d: i16| cadence_music::pitch::pitch_midi(p.root_midi, &p.scale, d, 0, 0);

    // Restart: from the item's own first step, the same in every instance.
    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Restart);
    let score = p.compile().unwrap();
    for start in [20, 45] {
        for k in 0..8u64 {
            assert_eq!(
                midi_at(&p, &score, start + k),
                degree(&p, 5 + (k % 3) as i16)
            );
        }
    }

    // Song: on the song's clock, so the two instances land on different notes.
    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Song);
    let score = p.compile().unwrap();
    for start in [20u64, 45] {
        for k in 0..8u64 {
            assert_eq!(
                midi_at(&p, &score, start + k),
                degree(&p, 5 + ((start + k) % 3) as i16)
            );
        }
    }
    assert_ne!(midi_at(&p, &score, 20), midi_at(&p, &score, 45));
}

#[test]
fn the_live_window_plays_section_items_like_the_song() {
    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    let song = p.compile().unwrap();
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = p
        .compile_live_window(
            &flags,
            0,
            4,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..64 {
        assert_eq!(sounding(&live, step), sounding(&song, step), "step {step}");
    }
}

#[test]
fn a_placement_taken_into_a_section_sounds_there_as_it_did_on_the_song() {
    // The song's line under the first chorus, taken into the chorus as an item.
    let mut p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    p.sections[0].items.clear();
    p.instances.truncate(1);
    p.instances[0].start_step = 17;
    let before = p.compile().unwrap();

    let whole = p.lanes[0].placements[0].clone();
    let inside = whole.trimmed(17, 16);
    let mut taken = Item::from_placed(30, &inside, 17);
    taken.as_play_mut().unwrap().id = 60;
    assert_eq!(taken.start_step(), 0);
    assert_eq!(taken.placed(17).unwrap().length_steps, 16);
    p.sections[0].items.push(taken);
    p.lanes[0].placements = vec![whole.trimmed(0, 17), {
        let mut tail = whole.trimmed(33, 31);
        tail.id = 61;
        tail
    }];
    p.validate().unwrap();
    let after = p.compile().unwrap();
    for step in 0..64 {
        assert_eq!(
            sounding(&after, step),
            sounding(&before, step),
            "step {step}"
        );
    }

    // Placed again an odd number of steps later, the chorus plays what it played there.
    p.instances.push(SectionInstance::new(2, 40, 40));
    p.validate().unwrap();
    let again = p.compile().unwrap();
    for k in 0..16 {
        assert_eq!(
            sounding(&again, 40 + k),
            sounding(&before, 17 + k),
            "item step {k}"
        );
    }
}

#[test]
fn section_items_are_checked_and_follow_what_they_play_on() {
    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    let with = |change: &dyn Fn(&mut Item)| {
        let mut changed = p.clone();
        change(&mut changed.sections[0].items[0]);
        changed.validate()
    };
    assert!(
        with(&|item| item.as_play_mut().unwrap().length_steps = 13).is_ok(),
        "tails overhanging a section's nominal end validate cleanly"
    );
    assert!(
        with(&|item| item.as_play_mut().unwrap().start_step = -4).is_ok(),
        "pickups starting before a section's origin validate cleanly"
    );
    assert!(with(&|item| item.as_play_mut().unwrap().length_steps = 0).is_err());
    assert!(with(&|item| {
        if let Item::Play { lane, .. } = item {
            *lane = 99;
        }
    })
    .is_err());
    assert!(with(&|item| item.as_play_mut().unwrap().node = 99).is_err());
    assert!(
        with(&|item| item.as_play_mut().unwrap().id = 31).is_err(),
        "the song's placement has that ID"
    );

    // Two items of one section may not lie over each other on a lane.
    let mut overlapping = p.clone();
    let mut second = overlapping.sections[0].items[0].clone();
    let second_pl = second.as_play_mut().unwrap();
    second_pl.id = 51;
    second_pl.start_step = 8;
    second_pl.length_steps = 4;
    overlapping.sections[0].items.push(second);
    assert!(overlapping.validate().is_err());

    // The riff counts as used, and the lane as playing its instrument, through the item.
    assert_eq!(p.placements_playing(|node| node == 2), [50]);
    assert_eq!(p.placements_playing(|node| node == 1), [31]);
    assert!(p.node_in_use(2));
    assert!(p.lane_plays(&p.lanes[0], 11));
    assert!(p.max_id() >= 50);

    // Removing the item by its ID, or the lane it plays on, takes it out of the section.
    let mut removed = p.clone();
    removed.apply(Edit::RemovePlacement { id: 50 }).unwrap();
    assert!(removed.sections[0].items.is_empty());
    assert!(!removed.node_in_use(2));
    let mut laneless = p.clone();
    laneless.apply(Edit::RemoveLane { id: 30 }).unwrap();
    assert!(laneless.sections[0].items.is_empty());
}

#[test]
fn an_instance_override_plays_in_that_instance_only_over_its_section_and_the_song() {
    let mut p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    // A third node for the second chorus alone: one held degree.
    p.nodes.push(Node::named(
        3,
        "Answer",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![note_ev(0, 9, 0.4)],
        },
    ));
    // In the chorus at step 41: steps 6..10 of the instance, which lies over the middle
    // of the riff (4..12).
    p.instances[1].overrides.push(Item::Play {
        lane: 30,
        placement: Placement::in_section(70, 3, 6, 4),
    });
    p.validate().unwrap();
    let score = p.compile().unwrap();
    let degree = |d: i16| cadence_music::pitch::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
    let riff = |time: u64| degree(5 + (time % 3) as i16);

    // The first chorus is untouched.
    for k in 0..8 {
        assert_eq!(midi_at(&p, &score, 20 + k), riff(4 + k));
    }
    // The second plays its own answer in the middle, and the riff on either side of it,
    // still counted from the instance's first step.
    for k in 0..8u64 {
        let expected = if (2..6).contains(&k) {
            degree(9)
        } else {
            riff(4 + k)
        };
        assert_eq!(midi_at(&p, &score, 45 + k), expected, "item step {k}");
    }
    let sheets = p.sheets();
    assert_eq!(
        sheets
            .lane(30)
            .iter()
            .filter(|played| played.until > 41)
            .map(|played| (played.from, played.until, played.id(), played.sheet))
            .collect::<Vec<_>>(),
        [
            (28, 45, 31, Sheet::Song),
            (45, 47, 50, Sheet::Section),
            (47, 51, 70, Sheet::Instance),
            (51, 53, 50, Sheet::Section),
            (53, 64, 31, Sheet::Song)
        ]
    );
    assert_eq!(sheets.at(30, 22).unwrap().sheet, Sheet::Section);

    // The live window agrees.
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = p
        .compile_live_window(
            &flags,
            0,
            4,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..64 {
        assert_eq!(sounding(&live, step), sounding(&score, step), "step {step}");
    }

    // An override is checked like an item, is found by its ID, and goes with its lane,
    // its node and its instance.
    assert!(p.node_in_use(3));
    assert_eq!(p.placements_playing(|node| node == 3), [70]);
    let mut overhanging = p.clone();
    overhanging.instances[1].overrides[0]
        .as_play_mut()
        .unwrap()
        .start_step = 14;
    assert!(
        overhanging.validate().is_ok(),
        "overhang tails on instance overrides validate cleanly"
    );
    let mut clash = p.clone();
    clash.instances[1].overrides[0].as_play_mut().unwrap().id = 50;
    assert!(clash.validate().is_err(), "the riff's item has that ID");
    let mut removed = p.clone();
    removed.apply(Edit::RemovePlacement { id: 70 }).unwrap();
    assert!(removed.instances[1].overrides.is_empty());
    let mut laneless = p.clone();
    laneless.apply(Edit::RemoveLane { id: 30 }).unwrap();
    assert!(laneless.instances[1].overrides.is_empty());
    let mut unplaced = p.clone();
    unplaced.apply(Edit::RemoveInstance { id: 2 }).unwrap();
    assert!(!unplaced.node_in_use(3));
}

#[test]
fn phase_mode_parses_formats_and_validates_song_placement_rules() {
    use std::str::FromStr;

    for mode in [PhaseMode::Song, PhaseMode::Section, PhaseMode::Restart] {
        let label = mode.label();
        assert_eq!(PhaseMode::from_str(label).unwrap(), mode);
        assert_eq!(
            PhaseMode::from_str(&format!("  {}  ", label.to_uppercase())).unwrap(),
            mode
        );
    }
    assert!(PhaseMode::from_str("unknown").is_err());

    let p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    let mut neg_song = p.clone();
    neg_song.lanes[0].placements[0].start_step = -1;
    assert!(
        neg_song.validate().is_err(),
        "song lane placements must reject negative start_step"
    );

    let mut sec_on_song = p.clone();
    sec_on_song.lanes[0].placements[0].phase = PhaseMode::Section;
    assert!(
        sec_on_song.validate().is_err(),
        "song lane placements must reject PhaseMode::Section"
    );
}

#[test]
fn silence_items_validate_block_lower_sheets_and_emit_no_events() {
    let mut p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    // Replace the Chorus's Play item with a Silence item on steps 4..12 of Chorus
    // (song steps 20..28 in instance 1, 45..53 in instance 2).
    p.sections[0].items = vec![Item::Silence {
        id: 50,
        lane: 30,
        start_step: 4,
        length_steps: 8,
    }];
    p.validate().unwrap();

    let sheets = p.sheets();
    let spans: Vec<_> = sheets
        .lane(30)
        .iter()
        .map(|pl| (pl.from, pl.until, pl.id(), pl.sheet, pl.is_silence()))
        .collect();
    assert_eq!(
        spans,
        [
            (0, 20, 31, Sheet::Song, false),
            (20, 28, 50, Sheet::Section, true),
            (28, 45, 31, Sheet::Song, false),
            (45, 53, 50, Sheet::Section, true),
            (53, 64, 31, Sheet::Song, false),
        ]
    );
    let blk = p.block(50, None).unwrap();
    assert!(matches!(
        blk.kind,
        BlockKind::Silence {
            id: 50,
            length_steps: 8,
            ..
        }
    ));

    let score = p.compile().unwrap();
    for step in 0..64u64 {
        let silenced = (20..28).contains(&step) || (45..53).contains(&step);
        if silenced {
            assert!(
                sounding(&score, step).is_empty(),
                "section silence must suppress lower song sheet at step {step}"
            );
        } else {
            assert!(
                !sounding(&score, step).is_empty(),
                "song sheet must still sound outside silence at step {step}"
            );
        }
    }

    // Live window, playback projection, and arrangement projection all skip silence cleanly.
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = p
        .compile_live_window(
            &flags,
            0,
            4,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..64 {
        assert_eq!(sounding(&live, step), sounding(&score, step), "step {step}");
    }
    let playback = cadence_playback::playback::pattern_playback(
        &p,
        &flags,
        cadence_playback::playback::PlaybackRequest {
            node: 1,
            scope: cadence_playback::playback::PlaybackScope::Definition,
            preferred_placement: None,
            clock: cadence_playback::playback::PlaybackClock::Song { step: 22.0 },
        },
    )
    .unwrap();
    assert!(playback.markers.is_empty());

    let arr_view = cadence_playback::arrangement_view::arrangement_notes(
        &p,
        &score,
        &flags,
        cadence_playback::arrangement_view::ArrangementRequest {
            start_step: 0,
            step_count: 64,
            lane: None,
        },
    )
    .unwrap();
    assert!(arr_view
        .notes
        .iter()
        .all(|n| !(20..28).contains(&n.key.song_step) && !(45..53).contains(&n.key.song_step)));

    // Instance-sheet Silence blocks a Section-sheet Play in only that instance.
    let mut inst_silence = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    inst_silence.instances[1].overrides.push(Item::Silence {
        id: 70,
        lane: 30,
        start_step: 4,
        length_steps: 4,
    });
    inst_silence.validate().unwrap();
    let score2 = inst_silence.compile().unwrap();
    for step in 20..28u64 {
        assert!(
            !sounding(&score2, step).is_empty(),
            "first chorus unaffected at {step}"
        );
    }
    for step in 45..49u64 {
        assert!(
            sounding(&score2, step).is_empty(),
            "second chorus silenced at {step}"
        );
    }
    for step in 49..53u64 {
        assert!(
            !sounding(&score2, step).is_empty(),
            "rest of second chorus sounds at {step}"
        );
    }
    assert!(matches!(
        inst_silence.instances[1].overrides[0],
        Item::Silence { .. }
    ));

    // Validation catches zero length, duplicate ID, missing lane, and signed overlap.
    let mut bad_len = p.clone();
    bad_len.sections[0].items = vec![Item::Silence {
        id: 50,
        lane: 30,
        start_step: 0,
        length_steps: 0,
    }];
    assert!(bad_len.validate().is_err());

    let mut bad_id = p.clone();
    bad_id.sections[0].items = vec![Item::Silence {
        id: 31,
        lane: 30,
        start_step: 0,
        length_steps: 4,
    }];
    assert!(bad_id.validate().is_err());

    let mut bad_lane = p.clone();
    bad_lane.sections[0].items = vec![Item::Silence {
        id: 50,
        lane: 99,
        start_step: 0,
        length_steps: 4,
    }];
    assert!(bad_lane.validate().is_err());

    let mut overlap = p.clone();
    overlap.sections[0].items = vec![
        Item::Silence {
            id: 50,
            lane: 30,
            start_step: -4,
            length_steps: 6,
        },
        Item::Silence {
            id: 51,
            lane: 30,
            start_step: 1,
            length_steps: 4,
        },
    ];
    assert!(overlap.validate().is_err());
}

#[test]
fn pickups_and_tails_clip_at_song_edges_and_later_instance_wins_overlaps() {
    // Node 1 (4 steps): degrees 1, 2, 3, 4 — makes local_step / clock bugs immediately visible.
    let mut p = one_lane_song(
        4,
        (0..4u32)
            .map(|step| note_ev(step, step as i16 + 1, 0.4))
            .collect(),
    );
    p.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps
    p.lanes[0].placements.clear();
    // Node 2 (1 step): held degree 7 ("Tail").
    p.nodes.push(Node::named(
        2,
        "Tail",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![note_ev(0, 7, 0.4)],
        },
    ));
    // Node 3 (1 step): held degree 9 ("InstOv").
    p.nodes.push(Node::named(
        3,
        "InstOv",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![note_ev(0, 9, 0.4)],
        },
    ));

    let restart_item = |id: Id, node: Id, start_step: i32, length_steps: u32| {
        let mut pl = Placement::in_section(id, node, start_step, length_steps);
        pl.phase = PhaseMode::Restart;
        Item::Play {
            lane: 30,
            placement: pl,
        }
    };

    // Section A (length 16):
    // - Pickup at -2..4 (length 6) in Restart phase:
    //   - On instance 1 at step 0: spans -2..4, clipped to 0..4 with local_step 2..6.
    //   - On instance 2 at step 16: spans 14..20, colliding with instance 1's tail 12..22.
    // - Tail at 12..22 (length 10):
    //   - On instance 1 at step 0: spans 12..22 (overhangs nominal end 16 by 6).
    //   - On instance 2 at step 16: spans 28..38.
    // - Completely-before-song pickup at -8..-4 (length 4):
    //   - On instance 1 at step 0: spans -8..-4 (skipped cleanly).
    //   - On instance 2 at step 16: spans 8..12.
    let mut verse = Section::new(40, "Verse", 16);
    verse.items = vec![
        restart_item(50, 1, -2, 6),
        restart_item(51, 2, 12, 10),
        restart_item(52, 1, -8, 4),
    ];
    p.sections.push(verse);

    // Section B (length 16) at step 48 (nominal end == 64):
    // - Tail at 14..24 (song 62..72, clipped to 62..64).
    // - Completely past-end item at 24..28 (song 72..76, skipped cleanly).
    let mut outro = Section::new(41, "Outro", 16);
    outro.items = vec![restart_item(53, 2, 14, 10), restart_item(54, 1, 24, 4)];
    p.sections.push(outro);

    p.instances = vec![
        SectionInstance::new(1, 40, 0),
        SectionInstance::new(2, 40, 16),
        SectionInstance::new(3, 41, 48),
    ];
    p.validate().unwrap();

    let degree = |d: i16| cadence_music::pitch::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
    let sheets = p.sheets();
    let lane_spans: Vec<_> = sheets
        .lane(30)
        .iter()
        .map(|pl| (pl.from, pl.until, pl.id(), pl.instance.map(|i| i.id)))
        .collect();
    assert_eq!(
        lane_spans,
        [
            // Clipped pickup of inst 1 (-2..4 -> 0..4); -8..-4 skipped cleanly
            (0, 4, 50, Some(1)),
            // Inst 2's -8..-4 pickup at 8..12
            (8, 12, 52, Some(2)),
            // Inst 1's tail 12..22 yields 14..20 to Inst 2's pickup (later instance wins)
            (12, 14, 51, Some(1)),
            (14, 20, 50, Some(2)),
            (20, 22, 51, Some(1)),
            // Inst 2's tail 28..38
            (28, 38, 51, Some(2)),
            // Inst 3's tail clipped to 62..64; 72..76 skipped cleanly
            (62, 64, 53, Some(3)),
        ]
    );

    let score = p.compile().unwrap();
    // At song step 0..4, clipped pickup (-2..4) has local_step = song_step - (-2) = 2, 3, 4, 5 -> degrees 3, 4, 1, 2.
    for step in 0..4u64 {
        let expected = degree(((step + 2) % 4) as i16 + 1);
        assert_eq!(
            midi_at(&p, &score, step),
            expected,
            "clipped pickup step {step}"
        );
    }
    // At 12..14, inst 1's tail sounds (degree 7); at 14..20, inst 2's pickup wins (Walk 1,2,3,4,1,2);
    // at 20..22, inst 1's tail resumes (degree 7).
    assert_eq!(midi_at(&p, &score, 12), degree(7));
    assert_eq!(midi_at(&p, &score, 14), degree(1));
    assert_eq!(midi_at(&p, &score, 15), degree(2));
    assert_eq!(midi_at(&p, &score, 20), degree(7));

    // Later instance's Section pickup beats an earlier instance's Instance override across
    // cross-instance overlap, while an Instance override on the same instance wins over its Section item.
    let mut with_inst_override = p.clone();
    with_inst_override.instances[0]
        .overrides
        .push(restart_item(60, 3, 12, 4));
    with_inst_override.validate().unwrap();
    let score_ov = with_inst_override.compile().unwrap();
    // Steps 12..14 fall strictly inside inst 1, so inst 1's Instance override beats its Section tail.
    assert_eq!(midi_at(&with_inst_override, &score_ov, 12), degree(9));
    assert_eq!(midi_at(&with_inst_override, &score_ov, 13), degree(9));
    // Steps 14..16 overlap inst 2's -2s pickup, so the later instance wins cleanly.
    assert_eq!(midi_at(&with_inst_override, &score_ov, 14), degree(1));
    assert_eq!(midi_at(&with_inst_override, &score_ov, 15), degree(2));
    assert_eq!(midi_at(&with_inst_override, &score_ov, 16), degree(3));

    // Live window agrees across all 64 steps including pickups, clips, and overrides.
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = with_inst_override
        .compile_live_window(
            &flags,
            0,
            4,
            &[LiveSegment {
                from: 0,
                song: &with_inst_override,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..64 {
        assert_eq!(
            sounding(&live, step),
            sounding(&score_ov, step),
            "step {step}"
        );
    }
}

#[test]
fn pickup_and_tail_harmony_clamps_negative_section_clock_without_underflow() {
    let mut p = one_lane_song(1, vec![note_ev(0, 1, 0.4)]);
    p.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps
    p.root_midi = 60; // C major
    p.lanes[0].placements.clear();

    // Second voice rack & lane playing on the Song sheet across the whole song.
    p.racks.push(cadence_sound::mixer::Rack::voice(
        13,
        "Pad",
        RackPatch::default_synth(),
    ));
    let mut pad_lane = Lane::new(32, "Pad", 13);
    pad_lane.placements.push(Placement::new(33, 1, 0, 64));
    p.lanes.push(pad_lane);

    // Node 2: section harmony (period 16): step 0..8 -> +2 deg, step 8..16 -> +5 deg.
    p.nodes.push(Node::named(
        2,
        "SecHarm",
        NodeBody::Values {
            period: 16,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 2.0,
                },
                ValuePoint {
                    step: 8,
                    value: 5.0,
                },
            ],
        },
    ));
    // Node 3: song harmony (period 16): 0 deg everywhere.
    p.nodes.push(Node::named(
        3,
        "SongHarm",
        NodeBody::Values {
            period: 16,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    ));
    p.harmony = Some(3);

    // Chorus at step 16..32 in D minor (root 62) with SecHarm (+2 on 0..8, +5 on 8..16).
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.conductor.key = Some(Key::new(62, p.scale.clone()).unwrap());
    chorus.conductor.harmony = Some(2);
    chorus.items = vec![
        // Pickup: song steps 12..20 (ContextMode::Own by default in_section)
        Item::Play {
            lane: 30,
            placement: Placement::in_section(50, 1, -4, 8),
        },
        // Tail: song steps 28..36 (ContextMode::Own by default in_section)
        Item::Play {
            lane: 30,
            placement: Placement::in_section(51, 1, 12, 8),
        },
    ];
    p.sections.push(chorus);
    p.instances.push(SectionInstance::new(1, 40, 16));
    p.validate().unwrap();

    let song_deg = |d: i16| cadence_music::pitch::pitch_midi(60, &p.scale, d, 0, 0);
    let chorus_deg = |d: i16| cadence_music::pitch::pitch_midi(62, &p.scale, d, 0, 0);
    let score = p.compile().unwrap();
    let midi_for = |rack_idx: u8, step: u64| -> u8 {
        score
            .step_events(step)
            .iter()
            .find(|e| e.rack_idx == rack_idx)
            .map(|e| e.midi)
            .unwrap()
    };

    // Pickup steps 12..16: Lead is owned by Chorus, so it uses Chorus's key (62) and
    // clamps section harmony clock (step - 16).max(0) == 0 -> degree 1 + 2 = 3 (NOT 1 + 5 from wrap).
    for step in 12..16u64 {
        assert_eq!(
            midi_for(0, step),
            chorus_deg(3),
            "pickup must clamp section harmony to step 0 at song step {step}"
        );
        // Meanwhile Pad on Song sheet at 12..16 is outside Chorus, so it hears Song key/harmony.
        assert_eq!(midi_for(1, step), song_deg(1), "song sheet pad at {step}");
    }
    // Inside Chorus 16..20: +2 deg -> degree 3.
    for step in 16..20u64 {
        assert_eq!(midi_for(0, step), chorus_deg(3));
        assert_eq!(midi_for(1, step), chorus_deg(3));
    }
    // Tail steps 28..32 (inside Chorus second half): +5 deg -> degree 6; 32..36 (overhang past 32):
    // Lead stays in Chorus context (step 32..36 -> section clock 16..20 -> periodic +2 deg -> degree 3),
    // while Song-sheet Pad returns to Song context (root 60, degree 1).
    for step in 28..32u64 {
        assert_eq!(midi_for(0, step), chorus_deg(6));
    }
    for step in 32..36u64 {
        assert_eq!(midi_for(0, step), chorus_deg(3), "tail harmony at {step}");
        assert_eq!(midi_for(1, step), song_deg(1), "song pad resumes at {step}");
    }

    // Live window agrees step-for-step with offline compile.
    let flags = LiveFlags::default();
    let timeline = cadence_playback::timeline::Segment::new(0, 0, None, EndRule::Loop);
    let live = p
        .compile_live_window(
            &flags,
            0,
            4,
            &[LiveSegment {
                from: 0,
                song: &p,
                flags: &flags,
                active: &[],
                timeline: Some(timeline),
                audition: None,
                live_values: &[],
            }],
        )
        .unwrap();
    for step in 0..64 {
        assert_eq!(sounding(&live, step), sounding(&score, step), "step {step}");
    }
}

#[test]
fn negative_section_offsets_wrap_via_euclidean_modulo() {
    // 5-step Notes node: degrees 1, 2, 3, 4, 5.
    let mut p = one_lane_song(
        5,
        (0..5u32)
            .map(|step| note_ev(step, step as i16 + 1, 0.4))
            .collect(),
    );
    p.bars = cadence_music::tempo::BarCount::new(2).unwrap(); // 32 steps
    p.lanes[0].placements.clear();

    // Derived NotesFromValues: 4-step Rhythm (all active) + 3-step Values (offsets 1, 3, 5 -> degrees 2, 4, 6).
    p.nodes.push(Node::named(
        2,
        "Rhy",
        NodeBody::Rhythm {
            steps: vec![true; 4],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "Vals",
        NodeBody::Values {
            period: 3,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 1.0,
                },
                ValuePoint {
                    step: 1,
                    value: 3.0,
                },
                ValuePoint {
                    step: 2,
                    value: 5.0,
                },
            ],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "Comb",
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::new(0.4).unwrap(),
            },
            bypassed: false,
            main: 3,
            side: vec![2],
        },
    ));
    p.lanes.push(Lane::new(31, "B", 11));

    // Section at step 16 with pickup start_step = -3 and negative offset_steps = -2
    // -> section clock at song step `s` is `(s - 16) + (-2) = s - 18`.
    // For s = 13..20, clock = -5, -4, -3, -2, -1, 0, 1.
    let mut sec = Section::new(40, "Sec", 16);
    let mut pl_a = Placement::in_section(50, 1, -3, 7);
    pl_a.offset_steps = -2;
    let mut pl_b = Placement::in_section(51, 4, -3, 7);
    pl_b.offset_steps = -2;
    sec.items = vec![
        Item::Play {
            lane: 30,
            placement: pl_a,
        },
        Item::Play {
            lane: 31,
            placement: pl_b,
        },
    ];
    p.sections.push(sec);
    p.instances.push(SectionInstance::new(1, 40, 16));
    p.validate().unwrap();
    let score = p.compile().unwrap();
    let deg = |d: i16| cadence_music::pitch::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
    let vals = [2i16, 4, 6];

    for song_step in 13..20i64 {
        let clock = (song_step - 16) - 2;
        let expected_five = deg(clock.rem_euclid(5) as i16 + 1);
        let expected_comb = deg(vals[clock.rem_euclid(3) as usize]);
        let events: Vec<u8> = score
            .step_events(song_step as u64)
            .iter()
            .map(|e| e.midi)
            .collect();
        assert_eq!(
            events,
            vec![expected_five, expected_comb],
            "negative clock {clock} at song step {song_step}"
        );
    }
}

#[test]
fn extract_rhythm_and_contour_work_for_literal_derived_and_empty_notes() {
    let mut p = Project::empty();
    p.root_midi = 60; // C minor
    p.nodes.push(Node::named(
        1,
        "Lead",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.9).unwrap())
                    .with_gate(NoteGate::new(1.5).unwrap()),
                NoteEvent::midi(2, 67)
                    .with_velocity(Velocity::new(0.65).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()), // G4 = degree 5 -> offset 4
                NoteEvent::degree(3, 3)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap()), // offset 2
            ],
        },
    ));
    p.nodes.push(Node::named(
        5,
        "Lift",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 2.0,
            }],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "Lifted",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side: vec![5],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "Rests",
        NodeBody::Notes {
            length_steps: 4,
            events: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        4,
        "Pulse",
        NodeBody::Rhythm { steps: vec![true] },
    ));
    p.validate().unwrap();

    // Literal Notes -> Rhythm preserves exact active/rest steps.
    let rhy = p.extract_rhythm(1, 10, Some("LeadRhy".into())).unwrap();
    let NodeBody::Rhythm { steps } = &rhy.body else {
        panic!("expected Rhythm");
    };
    assert_eq!(steps, &[true, false, true, true]);

    // Literal Notes -> Contour preserves step positions and 0-based degree offsets (including MIDI->degree).
    let contour = p
        .extract_contour(1, 11, Some("LeadContour".into()))
        .unwrap();
    let NodeBody::Values {
        period,
        unit,
        mode,
        points,
    } = &contour.body
    else {
        panic!("expected Values");
    };
    assert_eq!(*period, 4);
    assert_eq!(*unit, ValueUnit::Degrees);
    assert_eq!(*mode, ValueMode::Hold);
    assert_eq!(
        points
            .iter()
            .map(|pt| (pt.step, pt.value.round() as i32))
            .collect::<Vec<_>>(),
        [(0, 0), (2, 4), (3, 2)]
    );

    // Derived Notes (Follow +2): degree 1 -> offset 2, fixed MIDI G4 stays offset 4,
    // degree 3 -> offset 4 (collapsed with step 2 as consecutive identical hold value).
    let derived_contour = p
        .extract_contour(2, 12, Some("DerivedContour".into()))
        .unwrap();
    let NodeBody::Values { points, .. } = &derived_contour.body else {
        panic!("expected Values");
    };
    assert_eq!(
        points
            .iter()
            .map(|pt| (pt.step, pt.value.round() as i32))
            .collect::<Vec<_>>(),
        [(0, 2), (2, 4)]
    );

    // All-rests node extracts a valid Rhythm and a valid single-anchor Values contour,
    // and recombining LeadRhy + LeadContour via NotesFromValues validates and round-trips pitches.
    let rest_rhy = p.extract_rhythm(3, 13, Some("RestRhy".into())).unwrap();
    let rest_contour = p
        .extract_contour(3, 14, Some("RestContour".into()))
        .unwrap();
    p.nodes.push(rhy);
    p.nodes.push(contour);
    p.nodes.push(Node::named(
        15,
        "Rebuilt",
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::DEFAULT,
            },
            bypassed: false,
            main: 11,
            side: vec![10],
        },
    ));
    p.nodes.push(rest_rhy);
    p.nodes.push(rest_contour);
    p.validate().unwrap();

    // Non-Notes nodes are rejected cleanly.
    assert!(p.extract_rhythm(4, 20, Some("Bad".into())).is_err());
    assert!(p.extract_contour(4, 21, Some("Bad".into())).is_err());
}

fn test_voice_rack(id: Id, name: &str, voice: RackPatch) -> cadence_sound::mixer::Rack {
    cadence_sound::mixer::Rack::voice(id, name, voice)
}

#[test]
fn unnamed_zero_pointer_gc_fixed_point_and_inline_detection() {
    use cadence_model::macros::{MacroBinding, MacroControl};
    use cadence_dsp::filter::FilterPatch;

    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(4).unwrap();
    let mut lead_rack = test_voice_rack(1, "Lead", RackPatch::default_synth());
    let fp = FilterPatch {
        env_node_id: Some(19),
        ..Default::default()
    };
    lead_rack.chain.push(EffectDevice {
        id: 200,
        name: "Rhythmic Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(fp),
    });
    p.racks.push(lead_rack);

    // Named root (id 1) and unnamed root (id 2).
    p.nodes.push(Node::named(
        1,
        "NamedRoot",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 1, 1.0)],
        },
    ));
    p.nodes.push(Node::new(
        2,
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 2, 1.0)],
        },
    ));
    // Unnamed multi-hop chain: 2 -> 3 -> 4 (all unnamed, 1 pointer each).
    p.nodes.push(Node::new(
        3,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 5 },
            bypassed: false,
            main: 2,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::new(
        4,
        NodeBody::Apply {
            op: TransformOp::Velocity { scale: 0.8 },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        },
    ));
    // Unnamed transform (5) on top of named root (1).
    p.nodes.push(Node::new(
        5,
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.12 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    // Shared unnamed node (6) pointed to by two placements.
    p.nodes.push(Node::new(
        6,
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 3, 1.0)],
        },
    ));
    // Unnamed nodes kept alive strictly by non-placement pointers:
    // 7: lane.launch, 8: song harmony, 9: section harmony, 14: instance harmony,
    // 15: modulation curve, 16: timing.launch Boundary::Cycle, 17: section item,
    // 18: instance override, 19: Filter env_node_id.
    p.nodes.push(Node::new(
        7,
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 4, 1.0)],
        },
    ));
    for (id, unit, val) in [
        (8, ValueUnit::Degrees, 0.0),
        (9, ValueUnit::Degrees, 2.0),
        (14, ValueUnit::Degrees, 4.0),
        (15, ValueUnit::Normalized, 0.5),
    ] {
        p.nodes.push(Node::new(
            id,
            NodeBody::Values {
                period: 4,
                unit,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: val,
                }],
            },
        ));
    }
    p.nodes.push(Node::new(
        16,
        NodeBody::Rhythm {
            steps: vec![true, false, false, false],
        },
    ));
    p.nodes.push(Node::new(
        17,
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 5, 1.0)],
        },
    ));
    p.nodes.push(Node::new(
        18,
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 6, 1.0)],
        },
    ));
    p.nodes.push(Node::new(
        19,
        NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    ));

    let mut lane = Lane::new(1, "Lead", 1);
    lane.placements.push(Placement::new(10, 4, 0, 16));
    lane.placements.push(Placement::new(11, 5, 16, 16));
    lane.placements.push(Placement::new(12, 6, 32, 16));
    lane.placements.push(Placement::new(13, 6, 48, 16));
    lane.launch.push(Launchable::new(7));
    p.lanes.push(lane);

    p.harmony = Some(8);
    p.timing.launch = Boundary::Cycle { node: 16 };
    p.modulations.push(Modulation {
        id: 300,
        name: "Cutoff".into(),
        target: ParamRef::Rack {
            rack: 1,
            param: RackParam::Cutoff,
        },
        node: 15,
    });

    let swing_addr = ParamRef::Node {
        node: 5,
        param: NodeParam::SwingAmount,
    };
    let mut sec = Section::new(400, "Verse", 32);
    sec.conductor.harmony = Some(9);
    sec.values.push((swing_addr, 0.2));
    sec.items.push(Item::Play {
        lane: 1,
        placement: Placement::in_section(401, 17, 0, 16),
    });
    p.sections.push(sec);

    let mut inst = SectionInstance::new(410, 400, 0);
    inst.conductor.harmony = Some(14);
    inst.values.push((swing_addr, 0.25));
    inst.overrides.push(Item::Play {
        lane: 1,
        placement: Placement::in_section(411, 18, 16, 16),
    });
    p.instances.push(inst);

    let mut mac = MacroControl::new(0, "Groove");
    mac.bindings.push(MacroBinding::new(swing_addr, 0.0, 1.0));
    mac.bindings.push(MacroBinding::new(
        ParamRef::Rack {
            rack: 1,
            param: RackParam::Resonance,
        },
        0.0,
        1.0,
    ));
    p.macros.push(mac);
    p.validate().unwrap();

    // Inline detection: unnamed 1-pointer nodes are inline; named or 2+-pointer nodes are not.
    assert!(!p.is_inline_node(1), "named node is never inline");
    assert!(p.is_inline_node(2));
    assert!(p.is_inline_node(3));
    assert!(p.is_inline_node(4));
    assert!(p.is_inline_node(5));
    assert!(
        !p.is_inline_node(6),
        "unnamed node with 2 pointers is shared, not inline"
    );

    // Removing placement 10 triggers fixed-point GC across the whole unnamed chain 4 -> 3 -> 2.
    p.apply_transaction(&[Edit::RemovePlacement { id: 10 }])
        .unwrap();
    assert!(p.node(4).is_none());
    assert!(p.node(3).is_none());
    assert!(p.node(2).is_none());
    for alive in [1, 5, 6, 7, 8, 9, 14, 15, 16, 17, 18, 19] {
        assert!(p.node(alive).is_some(), "node {alive} must remain alive");
    }

    // Removing placement 11 collects unnamed transform 5, prunes section/instance values and
    // macro bindings targeting node 5, and preserves named 0-pointer root 1.
    p.apply_transaction(&[Edit::RemovePlacement { id: 11 }])
        .unwrap();
    assert!(p.node(5).is_none());
    assert!(
        p.node(1).is_some(),
        "named 0-pointer node must not be collected"
    );
    assert_eq!(p.pointer_counts().get(&1).copied().unwrap_or(0), 0);
    assert!(!p.is_inline_node(1));
    assert!(p.sections[0].values.is_empty());
    assert!(p.instances[0].values.is_empty());
    assert_eq!(p.macros[0].bindings.len(), 1);
    assert_eq!(
        p.macros[0].bindings[0].target,
        ParamRef::Rack {
            rack: 1,
            param: RackParam::Resonance
        }
    );

    // Removing one placement of shared unnamed node 6 drops it to 1 pointer -> becomes inline.
    p.apply_transaction(&[Edit::RemovePlacement { id: 12 }])
        .unwrap();
    assert!(p.node(6).is_some());
    assert!(p.is_inline_node(6));

    // Removing its last placement collects node 6 cleanly.
    p.apply_transaction(&[Edit::RemovePlacement { id: 13 }])
        .unwrap();
    assert!(p.node(6).is_none());

    // Unnaming a 0-pointer named node allows fixed-point GC to collect it.
    p.apply_transaction(&[Edit::RenameNode { id: 1, name: None }])
        .unwrap();
    assert!(p.node(1).is_none());
}

#[test]
fn variation_and_placement_exceptions_share_unified_step_change() {
    use cadence_music::event::StepCondition;

    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
    p.root_midi = 60;
    p.scale = vec![0, 2, 4, 5, 7, 9, 11]; // C major
    p.racks
        .push(test_voice_rack(1, "Lead", RackPatch::default_synth()));
    p.nodes.push(Node::named(
        1,
        "Base",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                note_ev(0, 1, 1.0), // C4 = 60
                note_ev(1, 2, 1.0), // D4 = 62
                note_ev(2, 3, 1.0), // E4 = 64
                note_ev(3, 4, 1.0), // F4 = 65
            ],
        },
    ));
    p.nodes.push(Node::named(
        99,
        "Pulse",
        NodeBody::Rhythm {
            steps: vec![true, false],
        },
    ));

    // Create a Variation referencing base node 1 with initially empty changes.
    p.apply_transaction(&[Edit::PutNode {
        node: Node::named(
            2,
            "Var",
            NodeBody::Variation {
                base: 1,
                changes: Vec::new(),
            },
        ),
    }])
    .unwrap();

    // Override step 1 with a conditional multi-event chord (every 2nd pass) and silence step 2.
    let chord_ev = NoteEvent::degree(1, 5)
        .with_velocity(Velocity::new(0.9).unwrap())
        .with_gate(NoteGate::new(1.0).unwrap())
        .with_condition(StepCondition::new(2, 2).unwrap())
        .with_chord(vec![ChordTone {
            pitch: Pitch::degree(7),
            velocity: Velocity::new(0.7).unwrap(),
            gate: NoteGate::new(1.0).unwrap(),
        }])
        .unwrap();
    let passing_ev = NoteEvent::degree(1, 6)
        .with_offset(0.5)
        .unwrap()
        .with_velocity(Velocity::new(0.6).unwrap())
        .with_gate(NoteGate::new(0.5).unwrap())
        .with_condition(StepCondition::new(2, 2).unwrap());
    p.apply_transaction(&[
        Edit::SetVariationStep {
            node: 2,
            step: 1,
            events: Some(vec![chord_ev.clone(), passing_ev.clone()]),
        },
        Edit::SetVariationStep {
            node: 2,
            step: 2,
            events: Some(Vec::new()),
        },
    ])
    .unwrap();

    // Pass 1 (steps 0..4) vs Pass 2 (steps 4..8):
    // step 0 & 4 inherit base; step 1 conditional silent on pass 1, multi-event chord on pass 2;
    // step 2 & 6 explicitly silenced; step 3 & 7 inherit base.
    let pass = p.preview_notes(2, 0, 8).unwrap();
    assert_eq!(pass[0].len(), 1);
    assert_eq!(pass[0][0].pitch, Pitch::degree(1));
    assert!(pass[1].is_empty(), "turn 1 of 2 must be silent");
    assert!(pass[2].is_empty(), "explicit rest overrides base step 2");
    assert_eq!(pass[3][0].pitch, Pitch::degree(4));
    assert_eq!(pass[4][0].pitch, Pitch::degree(1));
    assert_eq!(pass[5].len(), 2, "turn 2 of 2 emits both sub-step events");
    assert_eq!(pass[5][0].pitch, Pitch::degree(5));
    assert_eq!(pass[5][0].chord().len(), 1);
    assert_eq!(pass[5][1].pitch, Pitch::degree(6));
    assert!((pass[5][1].offset() - 0.5).abs() < 1e-6);
    assert!(pass[6].is_empty());
    assert_eq!(pass[7][0].pitch, Pitch::degree(4));

    // Editing untouched step 0 on the base flows live through the Variation.
    p.apply_transaction(&[Edit::SetNote {
        node: 1,
        step: 0,
        events: vec![note_ev(0, 8, 1.0)],
    }])
    .unwrap();
    assert_eq!(
        p.preview_notes(2, 0, 1).unwrap()[0][0].pitch,
        Pitch::degree(8)
    );

    // SetVariationStep: override step 3 -> silence step 3 -> clear back to base.
    p.apply_transaction(&[Edit::SetVariationStep {
        node: 2,
        step: 3,
        events: Some(vec![note_ev(3, 9, 1.0)]),
    }])
    .unwrap();
    assert_eq!(
        p.preview_notes(2, 3, 1).unwrap()[0][0].pitch,
        Pitch::degree(9)
    );
    p.apply_transaction(&[Edit::SetVariationStep {
        node: 2,
        step: 3,
        events: Some(Vec::new()),
    }])
    .unwrap();
    assert!(p.preview_notes(2, 3, 1).unwrap()[0].is_empty());
    p.apply_transaction(&[Edit::SetVariationStep {
        node: 2,
        step: 3,
        events: None,
    }])
    .unwrap();
    assert_eq!(
        p.preview_notes(2, 3, 1).unwrap()[0][0].pitch,
        Pitch::degree(4)
    );

    // Out-of-range step & non-Variation target are rejected.
    assert!(p
        .apply_transaction(&[Edit::SetVariationStep {
            node: 2,
            step: 4,
            events: Some(Vec::new()),
        }])
        .is_err());
    assert!(p
        .apply_transaction(&[Edit::SetVariationStep {
            node: 1,
            step: 0,
            events: Some(Vec::new()),
        }])
        .is_err());

    // Direct validation rejects duplicate steps, out-of-range steps, and non-Notes base.
    let mut dup = p.clone();
    dup.nodes.push(Node::named(
        20,
        "DupVar",
        NodeBody::Variation {
            base: 1,
            changes: vec![StepChange::rest(1), StepChange::rest(1)],
        },
    ));
    assert!(dup.validate().is_err());

    let mut oob = p.clone();
    oob.nodes.push(Node::named(
        21,
        "OobVar",
        NodeBody::Variation {
            base: 1,
            changes: vec![StepChange::rest(4)],
        },
    ));
    assert!(oob.validate().is_err());

    let mut bad_base = p.clone();
    bad_base.nodes.push(Node::named(
        22,
        "BadBase",
        NodeBody::Variation {
            base: 99,
            changes: Vec::new(),
        },
    ));
    assert!(bad_base.validate().is_err());

    // Placement.exceptions uses the same StepChange representation, scoped to one local step:
    // silence step 0 (bar 1 only) and replace Variation's rest at step 2 (bar 1 only).
    let mut lane = Lane::new(1, "Lead", 1);
    let mut place = Placement::new(10, 2, 0, 8);
    place.exceptions.push(StepChange::rest(0));
    place.exceptions.push(StepChange {
        step: 2,
        events: vec![
            NoteEvent::midi(2, 72).with_velocity(Velocity::new(0.85).unwrap()),
            NoteEvent::midi(2, 76)
                .with_offset(0.5)
                .unwrap()
                .with_velocity(Velocity::new(0.65).unwrap()),
        ],
    });
    lane.placements.push(place);
    p.lanes.push(lane);

    let score = p.compile().unwrap();
    assert!(
        score.step_events(0).is_empty(),
        "placement exception silences step 0 only"
    );
    assert_eq!(
        score.step_events(4).len(),
        1,
        "pass 2 step 4 still plays Variation/base"
    );
    let step2: Vec<(u8, f32)> = score
        .step_events(2)
        .iter()
        .map(|e| (e.midi, e.offset))
        .collect();
    assert_eq!(step2, vec![(72, 0.0), (76, 0.5)]);
    assert!(
        score.step_events(6).is_empty(),
        "pass 2 step 6 still honors Variation's explicit rest"
    );
}

#[test]
fn transform_velocity_and_bypass_enforce_can_bypass_and_inheritance() {
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
    p.root_midi = 60;
    p.scale = vec![0, 2, 4, 5, 7, 9, 11];
    p.feel = Some(0.2);
    p.racks
        .push(test_voice_rack(1, "Synth", RackPatch::default_synth()));

    // Base notes with chord tone, rhythm, and degree/normalized curves for testing every op.
    p.nodes.push(Node::named(
        1,
        "Notes",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap())
                    .with_chord(vec![ChordTone {
                        pitch: Pitch::degree(3),
                        velocity: Velocity::new(0.6).unwrap(),
                        gate: NoteGate::new(1.0).unwrap(),
                    }])
                    .unwrap(),
                NoteEvent::degree(1, 2)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap()),
            ],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "NotesAlt",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 5, 1.0)],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "DegCurve",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 2.0,
            }],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "NormCurve",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Normalized,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    p.nodes.push(Node::named(
        5,
        "Rhythm",
        NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    ));
    p.nodes.push(Node::named(
        6,
        "SongHarmony",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 4.0, // +4 degrees = G4 (67) from degree 1
            }],
        },
    ));
    p.harmony = Some(6);

    // 1. TransformOp::Velocity scales primary + chord velocities, clamps to 1.0, responds to
    //    ParamRef::Node { Velocity }, and bypasses cleanly.
    p.nodes.push(Node::named(
        10,
        "VelScale",
        NodeBody::Apply {
            op: TransformOp::Velocity { scale: 0.5 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    let mut lane = Lane::new(1, "Synth", 1);
    lane.placements.push(Placement::new(100, 10, 0, 4));
    p.lanes.push(lane);
    p.validate().unwrap();

    let s_half = p.compile().unwrap();
    let ev_half = &s_half.step_events(0)[0];
    assert_eq!(ev_half.chord_len, 1);
    assert!((ev_half.velocity - 0.4).abs() < 1e-4);
    assert!((ev_half.chord[0].velocity - 0.3).abs() < 1e-4);

    // Driven via live value (scale 1.5 -> 0.8 * 1.5 = 1.2 clamped to 1.0, 0.6 * 1.5 = 0.9).
    let vel_addr = ParamRef::Node {
        node: 10,
        param: NodeParam::Velocity,
    };
    let s_boost = p
        .compile_with_live(
            &LiveFlags::default(),
            &[(vel_addr, NodeParam::Velocity.normalize(1.5))],
        )
        .unwrap();
    let ev_boost = &s_boost.step_events(0)[0];
    assert!((ev_boost.velocity - 1.0).abs() < 1e-4);
    assert!((ev_boost.chord[0].velocity - 0.9).abs() < 1e-4);

    // Bypassing Velocity passes original 0.8 / 0.6 through unchanged.
    p.apply_transaction(&[Edit::SetNodeBypass {
        node: 10,
        bypassed: true,
    }])
    .unwrap();
    let s_byp = p.compile().unwrap();
    let ev_byp = &s_byp.step_events(0)[0];
    assert!((ev_byp.velocity - 0.8).abs() < 1e-4);
    assert!((ev_byp.chord[0].velocity - 0.6).abs() < 1e-4);

    // 2. Bypassed Follow restores inherited song harmony; active Follow suppresses it.
    p.nodes.push(Node::named(
        11,
        "FollowHarm",
        NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: 1,
            side: vec![3], // +2 degrees
        },
    ));
    p.lanes[0].placements[0].node = 11;
    assert!(!p.inheritance(11).harmony);
    let score_follow_on = p.compile().unwrap();
    assert_eq!(
        score_follow_on.step_events(0)[0].midi,
        64,
        "active Follow adds +2 degrees (E4), suppressing Song harmony (+4)"
    );
    p.apply_transaction(&[Edit::SetNodeBypass {
        node: 11,
        bypassed: true,
    }])
    .unwrap();
    assert!(p.inheritance(11).harmony);
    let score_follow_off = p.compile().unwrap();
    assert_eq!(
        score_follow_off.step_events(0)[0].midi,
        67,
        "bypassed Follow restores inherited Song harmony (+4 degrees -> G4)"
    );

    // 3. Bypassed Swing restores inherited Song feel; active Swing suppresses it.
    p.nodes.push(Node::named(
        12,
        "OwnSwing",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.05 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.lanes[0].placements[0].node = 12;
    assert!(!p.inheritance(12).feel);
    let score_swing_on = p.compile().unwrap();
    assert!((score_swing_on.step_events(1)[0].offset - 0.05).abs() < 1e-4);
    p.apply_transaction(&[Edit::SetNodeBypass {
        node: 12,
        bypassed: true,
    }])
    .unwrap();
    assert!(p.inheritance(12).feel);
    let score_swing_off = p.compile().unwrap();
    assert!(
        (score_swing_off.step_events(1)[0].offset - 0.2).abs() < 1e-4,
        "bypassed Swing restores inherited Song feel (0.2)"
    );

    // 4. Bypassed Control emits zero locks and zero warnings (even for an invalid target).
    p.nodes.push(Node::named(
        13,
        "BadCtrl",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "nonexistent_param".into(),
            },
            bypassed: false,
            main: 1,
            side: vec![4],
        },
    ));
    p.lanes[0].placements[0].node = 13;
    assert!(!p.check_control_warnings().is_empty());
    p.apply_transaction(&[Edit::SetNodeBypass {
        node: 13,
        bypassed: true,
    }])
    .unwrap();
    assert!(p.check_control_warnings().is_empty());
    assert!(p.compile().unwrap().locks.is_empty());

    // 5. Exhaustive can_bypass() verification across all 13 bypassable and 5 non-bypassable ops.
    let bypassable_ops: Vec<(TransformOp, Id, Vec<Id>)> = vec![
        (TransformOp::Follow, 1, vec![3]),
        (TransformOp::Mask, 1, vec![5]),
        (TransformOp::Transpose { semitones: 7 }, 1, vec![]),
        (TransformOp::Velocity { scale: 0.5 }, 1, vec![]),
        (TransformOp::Shape, 1, vec![4]),
        (
            TransformOp::Control {
                target: "cutoff".into(),
            },
            1,
            vec![4],
        ),
        (TransformOp::Swing { amount: 0.15 }, 1, vec![]),
        (TransformOp::Ratchet { count: 3 }, 1, vec![]),
        (TransformOp::Shift { steps: 1 }, 1, vec![]),
        (TransformOp::Reverse, 1, vec![]),
        (
            TransformOp::Chance {
                probability: 0.5,
                seed: 1,
            },
            1,
            vec![],
        ),
        (
            TransformOp::Arp {
                mode: ArpMode::Up,
                rate: 2,
            },
            1,
            vec![],
        ),
        (
            TransformOp::RangeFold {
                low_midi: 48,
                high_midi: 72,
            },
            1,
            vec![],
        ),
    ];
    let baseline = p.evaluate_node(1, 0).unwrap();
    for (idx, (op, main, side)) in bypassable_ops.into_iter().enumerate() {
        assert!(op.can_bypass(), "{} must be bypassable", op.label());
        let nid = 200 + idx as u64;
        p.apply_transaction(&[
            Edit::PutNode {
                node: Node::named(
                    nid,
                    format!("Byp{idx}"),
                    NodeBody::Apply {
                        op,
                        bypassed: false,
                        main,
                        side,
                    },
                ),
            },
            Edit::SetNodeBypass {
                node: nid,
                bypassed: true,
            },
        ])
        .unwrap();
        assert_eq!(p.evaluate_node(nid, 0).unwrap(), baseline);
    }

    let non_bypassable_ops: Vec<(TransformOp, Id, Vec<Id>)> = vec![
        (
            TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::new(1.0).unwrap(),
            },
            3,
            vec![5],
        ),
        (TransformOp::TimeScale { num: 2, den: 1 }, 1, vec![]),
        (TransformOp::Every { interval: 2 }, 1, vec![2]),
        (TransformOp::Concat, 1, vec![2]),
        (TransformOp::Stack, 1, vec![2]),
    ];
    for (idx, (op, main, side)) in non_bypassable_ops.into_iter().enumerate() {
        assert!(!op.can_bypass(), "{} must NOT be bypassable", op.label());
        let nid = 300 + idx as u64;
        p.apply_transaction(&[Edit::PutNode {
            node: Node::named(
                nid,
                format!("NoByp{idx}"),
                NodeBody::Apply {
                    op: op.clone(),
                    bypassed: false,
                    main,
                    side: side.clone(),
                },
            ),
        }])
        .unwrap();
        assert!(p
            .apply_transaction(&[Edit::SetNodeBypass {
                node: nid,
                bypassed: true,
            }])
            .is_err());
        let mut invalid = p.clone();
        invalid.node_mut(nid).unwrap().body = NodeBody::Apply {
            op,
            bypassed: true,
            main,
            side,
        };
        assert!(
            invalid.validate().is_err(),
            "validate() must reject bypassed non-bypassable transform"
        );
    }

    // Source nodes and Variation reject SetNodeBypass.
    p.apply_transaction(&[Edit::ForkNode {
        source: 1,
        id: 400,
        name: Some("Var".into()),
    }])
    .unwrap();
    for nid in [1, 3, 5, 400] {
        assert!(p
            .apply_transaction(&[Edit::SetNodeBypass {
                node: nid,
                bypassed: true,
            }])
            .is_err());
    }
}

#[test]
fn control_four_tier_resolution_and_check_control_warnings() {
    use cadence_sound::rack::{FilterModule, OutModule, SamplerModule, VcoModule};
    use cadence_dsp::filter::FilterMode;

    // Synthetic 2-zone rack exercising all 4 resolution tiers, ambiguity, and non-automatable skip.
    let make_zone = |id: u16, extra_filter_name: &str, include_unique_extras: bool| {
        let mut modules = vec![
            RackModule::new(1, "Osc A", ModuleKind::Vco(VcoModule::default())),
            RackModule::new(
                2,
                "Filter A",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 4_000.0,
                    resonance: 0.2,
                    drive: 0.1,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(
                3,
                extra_filter_name,
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 6_000.0,
                    resonance: 0.3,
                    drive: 0.2,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(4, "Out", ModuleKind::Out(OutModule::default())),
        ];
        if include_unique_extras {
            modules.push(RackModule::new(
                5,
                "LoFi",
                ModuleKind::LoFi(LoFiModule::default()),
            ));
            modules.push(RackModule::new(
                6,
                "Samp",
                ModuleKind::Sampler(SamplerModule::default()),
            ));
        }
        RackZone::from_spec(cadence_sound::rack::RackZoneSpec {
            id,
            name: format!("Zone {id}"),
            modules,
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 4, InPort::In, 1.0),
            ],
            ..cadence_sound::rack::RackZoneSpec::default()
        })
        .unwrap()
    };

    let rack = RackPatch::from_spec(cadence_sound::rack::RackPatchSpec {
        zones: vec![
            make_zone(1, "Filter B", true),
            make_zone(2, "Filter C", false),
        ],
        panel_pins: vec![
            // Tier 1 pin named "Cutoff" beats Tier 2 RackParam::Cutoff and Tier 3 ambiguous filters.
            PanelPin::module(1, 3, ModuleParam::Cutoff, "Cutoff"),
            // Non-automatable (Structural) pin must be skipped by Tier 1 resolution.
            PanelPin::module(1, 6, ModuleParam::LoopMode, "LoopPin"),
        ],
        ..cadence_sound::rack::RackPatchSpec::default()
    })
    .unwrap();
    rack.validate().unwrap();

    // Tier 1: curated panel pin wins (case-insensitive).
    assert_eq!(
        resolve_control_for_rack("cutoff", &rack),
        Ok(InstrumentParam::Module {
            zone: 1,
            module: 3,
            param: ModuleParam::Cutoff,
        })
    );
    assert_eq!(
        resolve_control_for_rack("CUTOFF", &rack),
        Ok(InstrumentParam::Module {
            zone: 1,
            module: 3,
            param: ModuleParam::Cutoff,
        })
    );
    // Non-automatable pin is ignored (falls through to NotFound).
    assert_eq!(
        resolve_control_for_rack("LoopPin", &rack),
        Err(ControlResolveError::NotFound)
    );

    // Tier 2: unpinned RackParam resolves to Rack level even when modules also have resonance/pan.
    assert_eq!(
        resolve_control_for_rack("resonance", &rack),
        Ok(InstrumentParam::Rack {
            param: RackParam::Resonance,
        })
    );
    assert_eq!(
        resolve_control_for_rack("gain", &rack),
        Ok(InstrumentParam::Rack {
            param: RackParam::Gain,
        })
    );

    // Tier 3: unique automatable ModuleParam across the whole rack resolves cleanly.
    assert_eq!(
        resolve_control_for_rack("bits", &rack),
        Ok(InstrumentParam::Module {
            zone: 1,
            module: 5,
            param: ModuleParam::Bits,
        })
    );
    // Tier 3 ambiguous: multiple filters share automatable `drive` across both zones.
    match resolve_control_for_rack("drive", &rack) {
        Err(ControlResolveError::Ambiguous(matches)) => {
            assert_eq!(matches.len(), 4);
            assert!(matches.iter().any(|m| m.contains("z1.Filter A.drive")));
            assert!(matches.iter().any(|m| m.contains("z2.Filter C.drive")));
        }
        other => panic!("expected Ambiguous for drive, got {other:?}"),
    }

    // Tier 4: `ModuleName.param` resolves unique module name even when pin owns bare name.
    assert_eq!(
        resolve_control_for_rack("Filter B.cutoff", &rack),
        Ok(InstrumentParam::Module {
            zone: 1,
            module: 3,
            param: ModuleParam::Cutoff,
        })
    );
    assert_eq!(
        resolve_control_for_rack("Filter C.drive", &rack),
        Ok(InstrumentParam::Module {
            zone: 2,
            module: 3,
            param: ModuleParam::Drive,
        })
    );
    // Tier 4 ambiguous when two zones share the same module name ("Osc A"):
    match resolve_control_for_rack("Osc A.detune", &rack) {
        Err(ControlResolveError::Ambiguous(matches)) => {
            assert_eq!(matches.len(), 2);
            assert!(matches.iter().any(|m| m.contains("z1.Osc A.")));
            assert!(matches.iter().any(|m| m.contains("z2.Osc A.")));
        }
        other => panic!("expected Ambiguous for Osc A.detune, got {other:?}"),
    }
    // Tier 4 zone-qualified `zN.ModuleName.param` disambiguates cleanly:
    assert_eq!(
        resolve_control_for_rack("z2.Osc A.detune", &rack),
        Ok(InstrumentParam::Module {
            zone: 2,
            module: 1,
            param: ModuleParam::UnisonDetune,
        })
    );
    // Non-automatable (Structural) module param and unknown/empty names return NotFound.
    assert_eq!(
        resolve_control_for_rack("Samp.loop", &rack),
        Err(ControlResolveError::NotFound)
    );
    assert_eq!(
        resolve_control_for_rack("no_such_target", &rack),
        Err(ControlResolveError::NotFound)
    );
    assert_eq!(
        resolve_control_for_rack("   ", &rack),
        Err(ControlResolveError::NotFound)
    );

    // Now test Project::check_control_warnings() + compile() cap & fault tolerance.
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
    p.racks.push(test_voice_rack(1, "Synth", rack));
    p.nodes.push(Node::named(
        1,
        "Note",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note_ev(0, 1, 1.0)],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "Curve",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Normalized,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.75,
            }],
        },
    ));

    // Chain: Note -> unresolved -> ambiguous -> duplicate ("cutoff" + "Filter B.cutoff") ->
    // plus 17 distinct valid targets (> MAX_NOTE_CONTROLS = 16) to verify warning + lock cap.
    let targets = [
        "missing_param",
        "drive",              // ambiguous
        "cutoff",             // valid #1 -> z1.Filter B.cutoff
        "Filter B.cutoff",    // duplicate of #1!
        "resonance",          // valid #2
        "gain",               // valid #3
        "pan",                // valid #4
        "tune",               // valid #5
        "bits",               // valid #6
        "Filter B.res",       // valid #7
        "Filter B.drive",     // valid #8
        "Filter B.mix",       // valid #9
        "Filter C.cutoff",    // valid #10
        "Filter C.res",       // valid #11
        "Filter C.drive",     // valid #12
        "Filter C.mix",       // valid #13
        "z1.Filter A.cutoff", // valid #14
        "z1.Filter A.drive",  // valid #15
        "z2.Filter A.cutoff", // valid #16
        "z2.Osc A.detune",    // valid #17 -> exceeds MAX_NOTE_CONTROLS (16)!
    ];
    let mut head = 1;
    for (idx, target) in targets.iter().enumerate() {
        let nid = 10 + idx as u64;
        p.nodes.push(Node::named(
            nid,
            format!("Ctrl{idx}"),
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: (*target).into(),
                },
                bypassed: false,
                main: head,
                side: vec![2],
            },
        ));
        head = nid;
    }
    let mut lane = Lane::new(1, "Synth", 1);
    lane.placements.push(Placement::new(100, head, 0, 4));
    p.lanes.push(lane);
    p.validate().unwrap();

    let warnings = p.check_control_warnings();
    assert!(
        warnings
            .iter()
            .any(|w| matches!(w.kind, ControlWarningKind::Unresolved)
                && w.message.contains("does not match")),
        "expected unresolved warning, got: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| matches!(w.kind, ControlWarningKind::Ambiguous { .. })
                && w.message.contains("ambiguous")),
        "expected ambiguous warning, got: {warnings:?}"
    );
    assert!(
        warnings.iter().any(
            |w| matches!(w.kind, ControlWarningKind::DuplicateTarget { .. })
                && w.message.contains("same target")
        ),
        "expected duplicate-target warning, got: {warnings:?}"
    );
    assert!(
        warnings.iter().any(
            |w| matches!(w.kind, ControlWarningKind::ExceedsMaxControls { .. })
                && w.message.contains("exceeds maximum")
        ),
        "expected over-limit warning, got: {warnings:?}"
    );

    // Explicit non-pinned cable resolution: bare `cN` reports Ambiguous across multi-zone racks,
    // qualified `zN.cN` resolves unambiguously, and bare `cN` resolves directly on single-zone racks.
    let multi_zone_rack = p.racks[0].voice_patch().unwrap();
    let first_cable_id = multi_zone_rack.zones()[0].cables()[0].id;
    assert_eq!(
        cadence_sound::control::resolve_control_for_rack(&format!("c{first_cable_id}"), multi_zone_rack),
        Err(cadence_sound::control::ControlResolveError::Ambiguous(vec![
            format!("z{}.c{first_cable_id}", multi_zone_rack.zones()[0].id()),
            format!("z{}.c{first_cable_id}", multi_zone_rack.zones()[1].id()),
        ]))
    );
    assert_eq!(
        cadence_sound::control::resolve_control_for_rack(
            &format!("z{}.c{first_cable_id}", multi_zone_rack.zones()[0].id()),
            multi_zone_rack
        ),
        Ok(InstrumentParam::Cable {
            zone: multi_zone_rack.zones()[0].id(),
            cable: first_cable_id
        })
    );
    let single_zone_rack = RackPatch::default_synth();
    let single_cable_id = single_zone_rack.zones()[0].cables()[0].id;
    assert_eq!(
        cadence_sound::control::resolve_control_for_rack(&format!("c{single_cable_id}"), &single_zone_rack),
        Ok(InstrumentParam::Cable {
            zone: single_zone_rack.zones()[0].id(),
            cable: single_cable_id
        })
    );

    // Core `%`-displayed Rack/Module/Effect ratio params accept bare percents (`40`, `40%`, `0.4`).
    assert!((RackParam::Resonance.parse_value_native("40").unwrap() - 0.40).abs() < 1e-6);
    assert!((RackParam::Resonance.parse_value_native("40%").unwrap() - 0.40).abs() < 1e-6);
    assert!((RackParam::Resonance.parse_value_native("0.4").unwrap() - 0.40).abs() < 1e-6);
    assert!(
        (cadence_sound::rack::ModuleParam::Sustain
            .parse_value_native("65")
            .unwrap()
            - 0.65)
            .abs()
            < 1e-6
    );
    assert!(
        (cadence_sound::mixer::EffectParam::Mix
            .parse_value("35", &cadence_sound::filter_patterns::FilterGrooveCatalog::empty())
            .unwrap()
            - 0.35)
            .abs()
            < 1e-6
    );

    // A hit with an extra unique destination must never reach playback partly applied.
    let live = |song: &Project| {
        let flags = LiveFlags::default();
        song.compile_live_steps_with_audition(
            &flags,
            0,
            4,
            &[LiveSegment {
                from: 0,
                song,
                flags: &flags,
                active: &[],
                timeline: Some(cadence_playback::timeline::Segment::new(0, 0, None, song.end)),
                audition: None,
                live_values: &[],
            }],
            None,
        )
    };
    for result in [p.compile(), live(&p)] {
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains(&format!("maximum of {MAX_NOTE_CONTROLS} per-note controls")),
            "{error}"
        );
        assert!(error.contains("z2.Osc A.detune"), "{error}");
    }

    // Reusing an existing target at capacity keeps the downstream value. Unresolved
    // and ambiguous names do not consume slots.
    p.nodes.push(Node::named(
        3,
        "Final cutoff",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Normalized,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.25,
            }],
        },
    ));
    let NodeBody::Apply { op, side, .. } = &mut p.node_mut(head).unwrap().body else {
        panic!("expected the last control stage");
    };
    *op = TransformOp::Control {
        target: "cutoff".into(),
    };
    side[0] = 3;
    let target = resolve_control_for_rack("cutoff", p.racks[0].voice_patch().unwrap()).unwrap();
    for score in [p.compile().unwrap(), live(&p).unwrap()] {
        let ev = &score.step_events(0)[0];
        assert_eq!(usize::from(ev.lock_len), MAX_NOTE_CONTROLS);
        let resolved = score.event_locks(ev);
        assert_eq!(
            resolved.iter().filter(|lock| lock.target == target).count(),
            1
        );
        assert_eq!(
            resolved
                .iter()
                .find(|lock| lock.target == target)
                .unwrap()
                .value,
            0.25
        );
    }
}

#[test]
fn conductor_vs_voice_context_modes_pickup_clamping_and_instance_removal() {
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(24).unwrap(); // 384 steps: Verse [0..128], Chorus #1 [128..256], Chorus #2 [256..384]
    p.bpm = cadence_music::tempo::Bpm::new(124.0).unwrap();
    p.root_midi = 62; // D minor
    p.scale = vec![0, 2, 3, 5, 7, 8, 10];
    p.feel = Some(0.18);

    p.racks
        .push(test_voice_rack(1, "Synth", RackPatch::default_synth()));

    // Song harmony: step 0 = +0, step 16 = +2.
    p.nodes.push(Node::named(
        1,
        "SongHarm",
        NodeBody::Values {
            period: 32,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 2.0,
                },
            ],
        },
    ));
    p.harmony = Some(1);

    // Chorus harmony: step 0 = +4, step 16 = +7 (proves negative pickup clamps to 0 -> +4, not wrapping to +7!).
    p.nodes.push(Node::named(
        2,
        "ChorusHarm",
        NodeBody::Values {
            period: 32,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 4.0,
                },
                ValuePoint {
                    step: 16,
                    value: 7.0,
                },
            ],
        },
    ));

    // Absolute-MIDI kick pattern (steps 0 and 1, so odd step 1 observes feel).
    p.nodes.push(Node::named(
        3,
        "Beat",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![
                NoteEvent::midi(0, 36).with_velocity(Velocity::new(0.9).unwrap()),
                NoteEvent::midi(1, 38).with_velocity(Velocity::new(0.8).unwrap()),
            ],
        },
    ));
    // Degree-1 notes on every step (even + odd) for testing key, harmony, transpose, dynamics, feel.
    p.nodes.push(Node::named(
        4,
        "PulseDeg1",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![
                NoteEvent::degree(0, 1).with_velocity(Velocity::new(0.8).unwrap()),
                NoteEvent::degree(1, 1).with_velocity(Velocity::new(0.8).unwrap()),
            ],
        },
    ));
    // Active Swing node (opts out of BOTH conductor feel and lane/placement voice feel).
    p.nodes.push(Node::named(
        5,
        "ExplicitSwing",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.04 },
            bypassed: false,
            main: 4,
            side: Vec::new(),
        },
    ));

    // Lanes:
    // 1: Kick with local voice feel override 0.18 + transpose +5 (absolute MIDI ignores transpose!).
    let mut kick = Lane::new(1, "Kick", 1);
    kick.voice.feel = Some(0.18);
    kick.voice.transpose = Some(5);
    kick.placements.push(Placement::new(10, 3, 0, 256));
    p.lanes.push(kick);

    // 2: Arp with lane dynamics 0.8 & transpose +12, placement dynamics 0.5 & transpose +7
    //    (combined: dynamics 0.4, transpose +19), Follow across Verse (bar 7) -> Chorus (bar 10).
    let mut arp = Lane::new(2, "Arp", 1);
    arp.voice.dynamics = Some(0.8);
    arp.voice.transpose = Some(12);
    let mut arp_place = Placement::new(11, 4, 96, 96); // steps 96..192 (bars 7..12)
    arp_place.voice.dynamics = Some(0.5);
    arp_place.voice.transpose = Some(7);
    arp.placements.push(arp_place);
    p.lanes.push(arp);

    // 3: Lead (plays Chorus pickup with negative start_step = -8, song steps 120..136).
    p.lanes.push(Lane::new(3, "Lead", 1));

    // 4: Anchored Song placement using ContextMode::Instance(101) during Verse (steps 32..36).
    let mut anchored = Lane::new(4, "Anchored", 1);
    let mut anc_place = Placement::new(12, 4, 32, 4);
    anc_place.context = ContextMode::Instance(101);
    anchored.placements.push(anc_place);
    p.lanes.push(anchored);

    // 5: Voice feel precedence lane (`placement > lane > conductor`, bypassed by active Swing).
    let mut feel_lane = Lane::new(5, "FeelTest", 1);
    feel_lane.voice.feel = Some(0.25);
    let mut fl_place = Placement::new(13, 4, 16, 4); // steps 16..20
    fl_place.voice.feel = Some(0.31);
    feel_lane.placements.push(fl_place);
    let mut sw_place = Placement::new(14, 5, 20, 4); // active Swing node 5
    sw_place.voice.feel = Some(0.31);
    feel_lane.placements.push(sw_place);
    p.lanes.push(feel_lane);

    // Sections: Verse (empty conductor) and Chorus (F major, 128 BPM, straight feel, own harmony).
    let verse = Section::new(50, "Verse", 128);
    let mut chorus = Section::new(51, "Chorus", 128);
    chorus.conductor = ConductorSlots {
        key: Some(Key::new(65, vec![0, 2, 4, 5, 7, 9, 11]).unwrap()), // F major
        harmony: Some(2),
        tempo: Some(128.0),
        feel: Some(0.0),
        time_signature: None,
    };
    // Chorus pickup: starts 8 steps before Chorus origin (Default ContextMode::Own).
    chorus.items.push(Item::Play {
        lane: 3,
        placement: Placement::in_section(20, 4, -8, 16),
    });
    p.sections.push(verse);
    p.sections.push(chorus);

    // Instances: Verse [0..128], Chorus #1 [128..256], Chorus #2 [256..384] overriding key + tempo.
    let inst_verse = SectionInstance::new(100, 50, 0);
    let inst_chorus1 = SectionInstance::new(101, 51, 128);
    let mut inst_chorus2 = SectionInstance::new(102, 51, 256);
    inst_chorus2.conductor.key = Some(Key::new(67, vec![0, 2, 4, 5, 7, 9, 11]).unwrap()); // G major beats Chorus section's F major!
    inst_chorus2.conductor.tempo = Some(132.0);
    p.instances.push(inst_verse);
    p.instances.push(inst_chorus1);
    p.instances.push(inst_chorus2);
    p.validate().unwrap();

    let score = p.compile().unwrap();
    let lane_ev = |step: u64, lane_id: Id| {
        score
            .step_events(step)
            .iter()
            .find(|e| e.lane_id == Some(lane_id))
            .unwrap_or_else(|| panic!("missing event for lane {lane_id} at step {step}"))
    };

    // Tempo follows Conductor by time: Verse=124, Chorus #1=128, Chorus #2=132.
    assert!((score.bpm_at(0) - 124.0).abs() < 1e-6);
    assert!(
        (score.bpm_at(120) - 124.0).abs() < 1e-6,
        "pickup never anchors tempo"
    );
    assert!((score.bpm_at(128) - 128.0).abs() < 1e-6);
    assert!((score.bpm_at(256) - 132.0).abs() < 1e-6);

    // Kick: absolute MIDI notes ignore transpose/key/harmony AND lane voice.feel keeps 18% swing in straight Chorus!
    let kick_chorus_odd = lane_ev(145, 1); // bar 10 odd step inside straight Chorus
    assert_eq!(kick_chorus_odd.midi, 38);
    assert!((kick_chorus_odd.offset - 0.18).abs() < 1e-4);

    // Arp: Follow transitions from D minor + song harmony + 18% swing (bar 7, step 97)
    // to F major + Chorus harmony + straight feel (bar 10, step 145), keeping voice transpose (+19) & dynamics (0.4).
    let arp_bar7 = lane_ev(97, 2); // 97 % 32 == 1 -> SongHarm = 0 -> degree 1 in D min (62) + 19 = 81
    assert_eq!(arp_bar7.midi, 62 + 19);
    assert!((arp_bar7.velocity - 0.8 * 0.4).abs() < 1e-4);
    assert!((arp_bar7.offset - 0.18).abs() < 1e-4);

    let arp_bar10 = lane_ev(145, 2); // 145 - 128 = 17 -> ChorusHarm(17) = +7 -> deg 8 in F maj (77) + 19 = 96
    assert_eq!(arp_bar10.midi, 65 + 12 + 19);
    assert!((arp_bar10.velocity - 0.8 * 0.4).abs() < 1e-4);
    assert!(arp_bar10.offset.abs() < 1e-4);

    // Lead pickup (ContextMode::Own) at step 121 (7 steps before Chorus #1 start 128):
    // F major, Chorus harmony CLAMPED to step 0 (+4 -> degree 5 in F major = C5 = 72), straight feel (0.0)!
    let lead_pickup_own = lane_ev(121, 3);
    assert_eq!(lead_pickup_own.midi, 72);
    assert!(lead_pickup_own.offset.abs() < 1e-4);

    // Lead in Chorus #2 pickup (step 249, before instance 102 at 256):
    // Instance #102 overrides key to G major (67), harmony still from Chorus clamped to 0 (+4 -> D5 = 74)!
    let lead_chorus2_pickup = lane_ev(249, 3);
    assert_eq!(lead_chorus2_pickup.midi, 74);

    // Song-sheet Anchored placement (ContextMode::Instance(101)) at step 33 (during Verse):
    // Uses Chorus #1 key (F major), Chorus harmony clamped to 0 (+4 -> C5 = 72), Chorus straight feel (0.0),
    // while tempo at step 33 remains Verse's 124 BPM!
    let anc_odd = lane_ev(33, 4);
    assert_eq!(anc_odd.midi, 72);
    assert!(anc_odd.offset.abs() < 1e-4);
    assert!((score.bpm_at(33) - 124.0).abs() < 1e-6);

    // Voice feel precedence: placement (0.31) beats lane (0.25) beats conductor (0.18),
    // while active Swing (0.04) opts out of ALL inherited feel (conductor + lane + placement).
    assert!((lane_ev(17, 5).offset - 0.31).abs() < 1e-4);
    assert!((lane_ev(21, 5).offset - 0.04).abs() < 1e-4);

    // Flipping Lead pickup to ContextMode::Follow: at step 121 it reads Verse/Song D minor,
    // SongHarm(121 % 32 = 25 -> +2 -> degree 3 in D minor = F4 = 65), and Song 18% swing!
    let mut follow_pickup = p.clone();
    follow_pickup.sections[1].items[0]
        .as_play_mut()
        .unwrap()
        .context = ContextMode::Follow;
    let score_follow = follow_pickup.compile().unwrap();
    let lead_pickup_follow = score_follow
        .step_events(121)
        .iter()
        .find(|e| e.lane_id == Some(3))
        .unwrap();
    assert_eq!(lead_pickup_follow.midi, 65);
    assert!((lead_pickup_follow.offset - 0.18).abs() < 1e-4);

    // RemoveInstance resets ContextMode::Instance(101) to ContextMode::Follow.
    let mut rm_inst = p.clone();
    rm_inst
        .apply_transaction(&[Edit::RemoveInstance { id: 101 }])
        .unwrap();
    assert_eq!(
        rm_inst.lane(4).unwrap().placements[0].context,
        ContextMode::Follow
    );

    // RemoveSection also resets ContextMode::Instance(101) to ContextMode::Follow.
    let mut rm_sec = p.clone();
    rm_sec
        .apply_transaction(&[Edit::RemoveSection { id: 51 }])
        .unwrap();
    assert_eq!(
        rm_sec.lane(4).unwrap().placements[0].context,
        ContextMode::Follow
    );

    // Validation rejects dangling ContextMode::Instance references.
    let mut bad = p.clone();
    bad.lane_mut(4).unwrap().placements[0].context = ContextMode::Instance(9999);
    assert!(bad.validate().is_err());
}

#[test]
fn unified_param_precedence_section_values_score_live_values_and_step_bpm() {
    use cadence_model::live::Performance;
    use cadence_model::macros::{MacroBinding, MacroControl};
    use cadence_model::take::{Take, TakeChange, TakeEvent, TakeHeader, TAKE_VERSION};
    use cadence_playback::timeline::Segment;

    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps: Inst A [0..32], Inst B [32..64] (both of Section 50)
    p.bpm = cadence_music::tempo::Bpm::DEFAULT;
    p.root_midi = 60;
    p.scale = vec![0, 2, 4, 5, 7, 9, 11];
    p.racks
        .push(test_voice_rack(1, "Synth", RackPatch::default_synth()));
    p.racks[0]
        .voice_patch_mut()
        .unwrap()
        .set_cutoff_hz(2_000.0)
        .unwrap(); // written constant for Sound precedence test

    p.nodes.push(Node::named(
        1,
        "Notes",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![
                NoteEvent::degree(0, 1).with_velocity(Velocity::new(0.5).unwrap()),
                NoteEvent::degree(1, 1).with_velocity(Velocity::new(0.5).unwrap()),
            ],
        },
    ));
    p.nodes.push(Node::named(
        2,
        "Swung",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.05 }, // written constant for Score precedence test
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        3,
        "ModCurve",
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Normalized,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.8,
            }],
        },
    ));

    let mut lane = Lane::new(1, "Synth", 1);
    lane.placements.push(Placement::new(10, 2, 0, 64));
    p.lanes.push(lane);

    // Section 50 placed twice: Inst 100 at [0..16], Inst 101 at [16..32]; steps [32..64] outside section.
    p.sections.push(Section::new(50, "PartA", 16));
    p.instances.push(SectionInstance::new(100, 50, 0));
    p.instances.push(SectionInstance::new(101, 50, 16));

    let sound_addr = ParamRef::Rack {
        rack: 1,
        param: RackParam::Cutoff,
    };
    let score_addr = ParamRef::Node {
        node: 2,
        param: NodeParam::SwingAmount,
    };

    // Build all 6 precedence layers on BOTH sound_addr and score_addr:
    // 6. Written constant (cutoff 2000 Hz; swing 0.05)
    // 5. Macro fan-out (macro value = 1.0 -> norm 0.40 for cutoff, norm 0.20 / swing 0.09 for score)
    let mut mac = MacroControl::new(0, "All");
    mac.value = 1.0;
    mac.bindings.push(MacroBinding::new(sound_addr, 0.0, 0.40));
    mac.bindings.push(MacroBinding::new(score_addr, 0.0, 0.20)); // 0.20 * 0.45 = 0.09
    p.macros.push(mac);
    p.validate().unwrap();

    // 4. Section.values via Edit::SetSectionValue (cutoff 6000 Hz, swing 0.18)
    // 3. SectionInstance.values on Inst 100 via Edit::SetInstanceValue (cutoff 10000 Hz, swing 0.27)
    p.apply_transaction(&[
        Edit::SetSectionValue {
            section: 50,
            address: sound_addr,
            value: Some(6_000.0),
        },
        Edit::SetSectionValue {
            section: 50,
            address: score_addr,
            value: Some(0.18),
        },
        Edit::SetInstanceValue {
            instance: 100,
            address: sound_addr,
            value: Some(10_000.0),
        },
        Edit::SetInstanceValue {
            instance: 100,
            address: score_addr,
            value: Some(0.27),
        },
    ])
    .unwrap();

    // Out-of-bounds native value and unknown section/instance are rejected cleanly.
    assert!(p
        .apply_transaction(&[Edit::SetSectionValue {
            section: 50,
            address: score_addr,
            value: Some(0.99), // > SWING_AMOUNT max 0.45
        }])
        .is_err());
    assert!(p
        .apply_transaction(&[Edit::SetInstanceValue {
            instance: 9999,
            address: score_addr,
            value: Some(0.1),
        }])
        .is_err());

    // 2. Direct modulation (curve value = 0.8 -> swing 0.8 * 0.45 = 0.36)
    p.apply_transaction(&[
        Edit::PutModulation {
            modulation: Modulation {
                id: 200,
                name: "CutMod".into(),
                target: sound_addr,
                node: 3,
            },
        },
        Edit::PutModulation {
            modulation: Modulation {
                id: 201,
                name: "SwingMod".into(),
                target: score_addr,
                node: 3,
            },
        },
    ])
    .unwrap();

    // 1. Live value (norm 0.95 -> swing 0.95 * 0.45 = 0.4275) beats everything!
    let live_vals = [(sound_addr, 0.95_f32), (score_addr, 0.95_f32)];
    assert!((p.resolve_param_at(sound_addr, Some(1), &live_vals).unwrap() - 0.95).abs() < 1e-4);
    assert!(
        (p.resolve_param_native_at(score_addr, Some(1), &live_vals)
            .unwrap()
            - 0.4275)
            .abs()
            < 1e-4
    );
    let score_live = p
        .compile_with_live(&LiveFlags::default(), &live_vals)
        .unwrap();
    assert!((score_live.step_events(1)[0].offset - 0.4275).abs() < 1e-3);
    let cut_lane = score_live
        .mod_lanes
        .iter()
        .find(|l| {
            l.target
                == InstrumentParam::Rack {
                    param: RackParam::Cutoff,
                }
        })
        .expect("cutoff mod lane");
    assert!((cut_lane.values[1] - 0.95).abs() < 1e-4);

    // Peel off layer 1 (live) -> layer 2 (direct modulation = 0.8 -> swing 0.36) wins everywhere.
    assert!((p.resolve_param_at(sound_addr, Some(1), &[]).unwrap() - 0.8).abs() < 1e-4);
    assert!((p.resolve_param_native_at(score_addr, Some(1), &[]).unwrap() - 0.36).abs() < 1e-4);
    let score_mod = p.compile().unwrap();
    assert!((score_mod.step_events(1)[0].offset - 0.36).abs() < 1e-3);

    // Peel off layer 2 (modulations) -> Inst 100 (step 1) reads Instance value (10000 Hz / 0.27),
    // Inst 101 (step 17) reads Section value (6000 Hz / 0.18), outside section (step 33) reads Macro (0.40 / 0.09)!
    p.apply_transaction(&[
        Edit::RemoveModulation { id: 200 },
        Edit::RemoveModulation { id: 201 },
    ])
    .unwrap();
    assert!((p.resolve_param_native_at(sound_addr, Some(1), &[]).unwrap() - 10_000.0).abs() < 1.0);
    assert!(
        (p.resolve_param_native_at(sound_addr, Some(17), &[])
            .unwrap()
            - 6_000.0)
            .abs()
            < 1.0
    );
    assert!((p.resolve_param_at(sound_addr, Some(33), &[]).unwrap() - 0.40).abs() < 1e-4);
    let score_sec = p.compile().unwrap();
    assert!((score_sec.step_events(1)[0].offset - 0.27).abs() < 1e-3);
    assert!((score_sec.step_events(17)[0].offset - 0.18).abs() < 1e-3);
    assert!((score_sec.step_events(33)[0].offset - 0.09).abs() < 1e-3);

    // Peel off layers 3, 4, 5 (clear instance/section values + remove macro) -> written constants win!
    p.apply_transaction(&[
        Edit::SetInstanceValue {
            instance: 100,
            address: sound_addr,
            value: None,
        },
        Edit::SetInstanceValue {
            instance: 100,
            address: score_addr,
            value: None,
        },
        Edit::SetSectionValue {
            section: 50,
            address: sound_addr,
            value: None,
        },
        Edit::SetSectionValue {
            section: 50,
            address: score_addr,
            value: None,
        },
    ])
    .unwrap();
    p.macros.clear();
    assert!((p.resolve_param_native_at(sound_addr, Some(1), &[]).unwrap() - 2_000.0).abs() < 1.0);
    assert!((p.resolve_param_native_at(score_addr, Some(1), &[]).unwrap() - 0.05).abs() < 1e-4);
    let score_const = p.compile().unwrap();
    assert!((score_const.step_events(1)[0].offset - 0.05).abs() < 1e-3);
    // Uniform tempo => step_bpm is empty and bpm_at falls back to score.bpm.
    assert!(score_const.step_bpm.is_empty());
    assert!((score_const.bpm_at(0) - 120.0).abs() < 1e-6);

    // Live values on all 4 Score address kinds (Node, Lane, Song, Section) + ScoreWindow.step_bpm
    // verified via compile_with_live, Performance::compile, and Take::compile replay.
    let mut p2 = Project::empty();
    p2.bars = cadence_music::tempo::BarCount::new(2).unwrap(); // 32 steps
    p2.bpm = cadence_music::tempo::Bpm::DEFAULT;
    p2.root_midi = 60;
    p2.scale = vec![0, 2, 4, 5, 7, 9, 11];
    p2.racks
        .push(test_voice_rack(1, "Synth", RackPatch::default_synth()));
    p2.nodes.push(Node::named(
        1,
        "Notes",
        NodeBody::Notes {
            length_steps: 2,
            events: vec![
                NoteEvent::degree(0, 1).with_velocity(Velocity::new(0.5).unwrap()),
                NoteEvent::degree(1, 1).with_velocity(Velocity::new(0.5).unwrap()),
            ],
        },
    ));
    p2.nodes.push(Node::named(
        2,
        "Trans",
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 0 },
            bypassed: false,
            main: 1,
            side: Vec::new(),
        },
    ));
    let mut lane2 = Lane::new(1, "Synth", 1);
    lane2.placements.push(Placement::new(10, 2, 0, 32));
    p2.lanes.push(lane2);
    let mut sec_b = Section::new(50, "Fast", 16);
    sec_b.conductor.tempo = Some(130.0);
    p2.sections.push(sec_b);
    p2.instances.push(SectionInstance::new(100, 50, 16)); // [16..32]
    p2.validate().unwrap();

    // Section tempo populates step_bpm per step.
    let s_tempo = p2.compile().unwrap();
    assert!(!s_tempo.step_bpm.is_empty());
    assert!((s_tempo.bpm_at(0) - 120.0).abs() < 1e-6);
    assert!((s_tempo.bpm_at(16) - 130.0).abs() < 1e-6);

    let node_trans = ParamRef::Node {
        node: 2,
        param: NodeParam::Transpose,
    };
    let lane_dyn = ParamRef::Lane {
        lane: 1,
        slot: VoiceSlotParam::Dynamics,
    };
    let song_feel = ParamRef::Song {
        slot: ConductorSlotParam::Feel,
    };
    let sec_tempo = ParamRef::Section {
        section: 50,
        slot: ConductorSlotParam::Tempo,
    };
    let score_live_set = vec![
        (node_trans, NodeParam::Transpose.normalize(12.0)),
        (lane_dyn, VoiceSlotParam::Dynamics.normalize(1.5)), // 0.5 * 1.5 = 0.75
        (song_feel, ConductorSlotParam::Feel.normalize(0.22)),
        (sec_tempo, ConductorSlotParam::Tempo.normalize(150.0)),
    ];

    let s_all_live = p2
        .compile_with_live(&LiveFlags::default(), &score_live_set)
        .unwrap();
    let ev1 = &s_all_live.step_events(1)[0];
    assert_eq!(ev1.midi, 72, "Node live transpose +12 shifts C4 -> C5");
    assert!(
        (ev1.velocity - 0.75).abs() < 1e-3,
        "Lane live dynamics scales velocity"
    );
    assert!(
        (ev1.offset - 0.22).abs() < 1e-3,
        "Song live feel swings odd step"
    );
    assert!((s_all_live.bpm_at(0) - 120.0).abs() < 1e-3);
    assert!(
        (s_all_live.bpm_at(16) - 150.0).abs() < 0.1,
        "Section live tempo overrides step_bpm inside section"
    );

    // Same score live values through Performance::set_live_value + compile and Take::compile!
    let mut perf = Performance::new(&p2);
    for &(addr, val) in &score_live_set {
        perf.set_live_value(addr, Some(val), "live".into());
    }
    let live_win = perf.compile(&p2, &LiveFlags::default(), None).unwrap();
    let live_ev1 = &live_win.step_events(1)[0];
    assert_eq!(live_ev1.midi, 72);
    assert!((live_ev1.velocity - 0.75).abs() < 1e-3);
    assert!((live_ev1.offset - 0.22).abs() < 1e-3);
    assert!((live_win.bpm_at(16) - 150.0).abs() < 0.1);

    let take = Take {
        header: TakeHeader {
            take: TAKE_VERSION,
            title: "Score live replay".into(),
            start_step: 0,
            active: Vec::new(),
            project: Box::new(p2.clone()),
            flags: LiveFlags::default(),
            segment: Some(Segment::new(0, 0, None, p2.end)),
            filter_grooves: Vec::new(),
        },
        events: score_live_set
            .iter()
            .map(|&(target, value)| TakeEvent {
                at: 0,
                label: "live".into(),
                change: TakeChange::LiveValue {
                    target,
                    value: Some(value),
                },
            })
            .collect(),
        end_step: 32,
    };
    let take_windows = take.compile(0).unwrap();
    let take_win = &take_windows[0].1;
    let take_ev1 = &take_win.step_events(1)[0];
    assert_eq!(take_ev1.midi, 72);
    assert!((take_ev1.velocity - 0.75).abs() < 1e-3);
    assert!((take_ev1.offset - 0.22).abs() < 1e-3);
    assert!((take_win.bpm_at(16) - 150.0).abs() < 0.1);
}

#[test]
fn compatibility_classification_mixed_macros_section_values_and_tempo_overrides() {
    use cadence_model::macros::{MacroBinding, MacroControl};
    use cadence_sound::mixer::{Duck, RackRef};

    let mut base = Project::demo();
    let rack_id = base.voice_racks().next().unwrap().id;
    let lane_id = base.lanes[0].id;
    let sec_id = base.sections[0].id;

    let sound_addr = ParamRef::Rack {
        rack: rack_id,
        param: RackParam::Cutoff,
    };
    let score_addr = ParamRef::Lane {
        lane: lane_id,
        slot: VoiceSlotParam::Dynamics,
    };
    let song_tempo_addr = ParamRef::Song {
        slot: ConductorSlotParam::Tempo,
    };
    let sec_feel_addr = ParamRef::Section {
        section: sec_id,
        slot: ConductorSlotParam::Feel,
    };

    // address_class distinguishes Sound, Score, Sound-only Macro, Score-only Macro, and Mixed Macro.
    assert_eq!(base.address_class(sound_addr), AddressClass::Sound);
    assert_eq!(base.address_class(score_addr), AddressClass::Score);
    assert_eq!(base.address_class(song_tempo_addr), AddressClass::Score);
    assert_eq!(base.address_class(sec_feel_addr), AddressClass::Score);

    let mut m_sound = MacroControl::new(0, "SoundOnly");
    m_sound
        .bindings
        .push(MacroBinding::new(sound_addr, 0.0, 1.0));
    let mut m_score = MacroControl::new(1, "ScoreOnly");
    m_score
        .bindings
        .push(MacroBinding::new(score_addr, 0.0, 1.0));
    let mut m_mixed = MacroControl::new(2, "Mixed");
    m_mixed
        .bindings
        .push(MacroBinding::new(sound_addr, 0.0, 1.0));
    m_mixed
        .bindings
        .push(MacroBinding::new(score_addr, 0.0, 1.0));
    base.macros = vec![m_sound, m_score, m_mixed];

    assert_eq!(
        base.address_class(ParamRef::Macro { index: 0 }),
        AddressClass::Sound
    );
    assert_eq!(
        base.address_class(ParamRef::Macro { index: 1 }),
        AddressClass::Score
    );
    assert_eq!(
        base.address_class(ParamRef::Macro { index: 2 }),
        AddressClass::Score
    );

    // Moving a mixed macro (both Sound and Score bindings) is neither timeline-compatible
    // (sound must update immediately) nor sound-patch-compatible (score must recompile).
    let mut moved_mixed = base.clone();
    moved_mixed.macros[2].value = 0.65;
    assert!(!base.timeline_compatible(&moved_mixed));
    assert!(!base.sound_patch_compatible(&moved_mixed));

    // Section.values and SectionInstance.values edits are timeline-compatible (land on boundary),
    // NOT sound-patch-compatible.
    let mut with_sec_val = base.clone();
    with_sec_val.sections[0].values.push((sound_addr, 3_500.0));
    assert!(base.timeline_compatible(&with_sec_val));
    assert!(!base.sound_patch_compatible(&with_sec_val));

    // Duck.source_lane changes are neither timeline-compatible nor sound-patch-compatible.
    let mut with_duck = base.clone();
    with_duck.ducks.push(
        Duck::new(
            with_duck.max_id() + 1,
            "KickDuck",
            lane_id,
            RackRef::Rack(base.racks[0].id),
            0.5,
            80.0,
        )
        .unwrap(),
    );
    assert!(!base.timeline_compatible(&with_duck));
    assert!(!base.sound_patch_compatible(&with_duck));

    // BPM edit with Section.values tempo override, tempo Modulation, or tempo-bound Macro
    // is NOT sound-patch-compatible (because step_bpm must be recomputed).
    let mut sec_val_tempo = base.clone();
    sec_val_tempo.sections[0]
        .values
        .push((song_tempo_addr, 142.0));
    let mut sec_val_tempo_bpm = sec_val_tempo.clone();
    sec_val_tempo_bpm.bpm = cadence_music::tempo::Bpm::new(130.0).unwrap();
    assert!(!sec_val_tempo.sound_patch_compatible(&sec_val_tempo_bpm));

    let mut mod_tempo = base.clone();
    mod_tempo.modulations.push(Modulation {
        id: mod_tempo.max_id() + 1,
        name: "TempoMod".into(),
        target: song_tempo_addr,
        node: 7,
    });
    let mut mod_tempo_bpm = mod_tempo.clone();
    mod_tempo_bpm.bpm = cadence_music::tempo::Bpm::new(130.0).unwrap();
    assert!(!mod_tempo.sound_patch_compatible(&mod_tempo_bpm));

    let mut macro_tempo = base.clone();
    macro_tempo.macros[1]
        .bindings
        .push(MacroBinding::new(song_tempo_addr, 0.2, 0.8));
    let mut macro_tempo_bpm = macro_tempo.clone();
    macro_tempo_bpm.bpm = cadence_music::tempo::Bpm::new(130.0).unwrap();
    assert!(!macro_tempo.sound_patch_compatible(&macro_tempo_bpm));

    // Sound-only edit (rack cutoff + sound-only macro + uniform BPM) IS sound-patch-compatible
    // and patch_score_sound preserves compiled events identically while applying sound updates.
    let compiled_base = base.compile().unwrap();
    let mut sound_only = base.clone();
    sound_only.racks[0]
        .voice_patch_mut()
        .unwrap()
        .set_gain_db(-4.5)
        .unwrap();
    sound_only.macros[0].value = 0.8;
    sound_only.bpm = cadence_music::tempo::Bpm::new(128.0).unwrap();
    assert!(!base.timeline_compatible(&sound_only));
    assert!(base.sound_patch_compatible(&sound_only));
    let patched = sound_only
        .patch_score_sound(&compiled_base, &LiveFlags::default())
        .unwrap();
    assert_eq!(patched.events, compiled_base.events);
    assert!((patched.bpm - 128.0).abs() < 1e-6);
    assert!((patched.racks[0].rack.voice_patch().unwrap().gain_db() - (-4.5)).abs() < 1e-6);
}

#[test]
fn conductor_slot_precedence_resolves_section_before_song_overrides() {
    use cadence_model::macros::{MacroBinding, MacroControl};

    let mut project = Project::empty();
    project.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps
    project.bpm = cadence_music::tempo::Bpm::DEFAULT;
    project.feel = Some(0.18);

    project
        .racks
        .push(test_voice_rack(2, "Lead Inst", RackPatch::default_synth()));
    project.lanes.push(Lane::new(3, "Lead", 2));

    // Normalized constant value curves for direct modulations.
    let mod_curve_song = 10;
    project.nodes.push(Node::named(
        mod_curve_song,
        "SongModCurve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ConductorSlotParam::Tempo.normalize(100.0),
            }],
        },
    ));
    let mod_curve_sec = 11;
    project.nodes.push(Node::named(
        mod_curve_sec,
        "SecModCurve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ConductorSlotParam::Tempo.normalize(160.0),
            }],
        },
    ));

    // Section 20 ("Verse", steps 0..16): inherits tempo and feel from Song.
    let verse_id = 20;
    project.sections.push(Section::new(verse_id, "Verse", 16));
    project
        .instances
        .push(SectionInstance::new(30, verse_id, 0));

    // Section 21 ("Chorus", steps 16..32): explicit tempo (128 BPM) and straight feel (0.0).
    let chorus_id = 21;
    let mut chorus = Section::new(chorus_id, "Chorus", 16);
    chorus.conductor.tempo = Some(128.0);
    chorus.conductor.feel = Some(0.0);
    project.sections.push(chorus);
    project
        .instances
        .push(SectionInstance::new(31, chorus_id, 16));

    // Second instance of Chorus (steps 32..48): overrides tempo to 134 BPM and feel to 0.08.
    let mut chorus_inst2 = SectionInstance::new(32, chorus_id, 32);
    chorus_inst2.conductor.tempo = Some(134.0);
    chorus_inst2.conductor.feel = Some(0.08);
    project.instances.push(chorus_inst2);

    let song_tempo = ParamRef::Song {
        slot: ConductorSlotParam::Tempo,
    };
    let song_feel = ParamRef::Song {
        slot: ConductorSlotParam::Feel,
    };
    let chorus_tempo = ParamRef::Section {
        section: chorus_id,
        slot: ConductorSlotParam::Tempo,
    };
    let chorus_feel = ParamRef::Section {
        section: chorus_id,
        slot: ConductorSlotParam::Feel,
    };

    // Song-level Macro targeting Song { Tempo } (140 BPM) and Song { Feel } (0.30).
    let mut song_macro = MacroControl::new(0, "SongDrive");
    song_macro.value = 1.0;
    song_macro.bindings.push(MacroBinding::new(
        song_tempo,
        ConductorSlotParam::Tempo.normalize(110.0),
        ConductorSlotParam::Tempo.normalize(140.0),
    ));
    song_macro.bindings.push(MacroBinding::new(
        song_feel,
        0.0,
        ConductorSlotParam::Feel.normalize(0.30),
    ));
    project.macros.push(song_macro);
    project.validate().unwrap();

    let lane = &project.lanes[0];
    let voice = VoiceSlots::default();
    let inherits = Inheritance {
        harmony: true,
        feel: true,
    };

    // 1. Inheriting section (Verse, step 0) and bare song (step 48) follow the Song Macro,
    //    while Chorus (step 16) and Chorus instance 2 (step 32) keep their explicit written
    //    tempo and feel!
    assert!((project.tempo_at(0, &[]) - 140.0).abs() < 0.05);
    assert!((project.tempo_at(48, &[]) - 140.0).abs() < 0.05);
    assert!(
        (project.tempo_at(16, &[]) - 128.0).abs() < 1e-6,
        "Chorus explicit written tempo must beat Song Macro"
    );
    assert!(
        (project.tempo_at(32, &[]) - 134.0).abs() < 1e-6,
        "Chorus instance explicit written tempo must beat Section written & Song Macro"
    );

    assert!(
        (project.feel_for(0, project.conductor_at(0), lane, &voice, inherits, &[]) - 0.30).abs()
            < 1e-3
    );
    assert!(
        (project.feel_for(48, project.conductor_at(48), lane, &voice, inherits, &[]) - 0.30).abs()
            < 1e-3
    );
    assert!(
        project
            .feel_for(16, project.conductor_at(16), lane, &voice, inherits, &[])
            .abs()
            < 1e-6,
        "Chorus explicit written straight feel (0.0) must beat Song Macro"
    );
    assert!(
        (project.feel_for(32, project.conductor_at(32), lane, &voice, inherits, &[]) - 0.08).abs()
            < 1e-6,
        "Chorus instance explicit written feel must beat Section written & Song Macro"
    );
    // A Song-sheet placement explicitly pinned to `ContextMode::Own` (`ConductorAnchor::Song`)
    // must stay anchored to Song's own conductor even over Chorus's straight feel override.
    assert!(
        (project.feel_for(
            16,
            project.conductor_owner(16, ContextMode::Own, None),
            lane,
            &voice,
            inherits,
            &[],
        ) - 0.30)
            .abs()
            < 1e-3,
        "Song-sheet ContextMode::Own must anchor to Song conductor rather than following Chorus"
    );

    // 2. Song-level DirectMod and Song LiveValue affect inheriting Verse (step 0) but NEVER
    //    clobber Chorus's explicit written tempo/feel (step 16).
    let mut with_song_mod = project.clone();
    with_song_mod.modulations.push(Modulation {
        id: 40,
        name: "SongTempoMod".into(),
        target: song_tempo,
        node: mod_curve_song,
    });
    assert!((with_song_mod.tempo_at(0, &[]) - 100.0).abs() < 0.05);
    assert!((with_song_mod.tempo_at(16, &[]) - 128.0).abs() < 1e-6);

    let song_live = [
        (song_tempo, ConductorSlotParam::Tempo.normalize(150.0)),
        (song_feel, ConductorSlotParam::Feel.normalize(0.40)),
    ];
    assert!((with_song_mod.tempo_at(0, &song_live) - 150.0).abs() < 0.05);
    assert!((with_song_mod.tempo_at(16, &song_live) - 128.0).abs() < 1e-6);
    assert!(
        (with_song_mod.feel_for(
            0,
            with_song_mod.conductor_at(0),
            lane,
            &voice,
            inherits,
            &song_live
        ) - 0.40)
            .abs()
            < 1e-3
    );
    assert!(
        with_song_mod
            .feel_for(
                16,
                with_song_mod.conductor_at(16),
                lane,
                &voice,
                inherits,
                &song_live
            )
            .abs()
            < 1e-6
    );

    // 3. Section-level dynamic chain resolves strictly in order:
    //    LiveValue(Section) > DirectMod(Section) > SectionValue(Section) > Macro(Section) > written.
    let mut sec_dyn = project.clone();
    let mut sec_macro = MacroControl::new(1, "ChorusDrive");
    sec_macro.value = 1.0;
    sec_macro.bindings.push(MacroBinding::new(
        chorus_tempo,
        ConductorSlotParam::Tempo.normalize(120.0),
        ConductorSlotParam::Tempo.normalize(145.0),
    ));
    sec_macro.bindings.push(MacroBinding::new(
        chorus_feel,
        0.0,
        ConductorSlotParam::Feel.normalize(0.12),
    ));
    sec_dyn.macros.push(sec_macro);
    assert!((sec_dyn.tempo_at(16, &[]) - 145.0).abs() < 0.05);
    assert!(
        (sec_dyn.feel_for(16, sec_dyn.conductor_at(16), lane, &voice, inherits, &[]) - 0.12).abs()
            < 1e-3
    );

    // SectionValue beats Section Macro.
    sec_dyn.sections[1].values.push((chorus_tempo, 152.0));
    assert!((sec_dyn.tempo_at(16, &[]) - 152.0).abs() < 1e-4);

    // DirectMod on Section beats SectionValue.
    sec_dyn.modulations.push(Modulation {
        id: 41,
        name: "ChorusTempoMod".into(),
        target: chorus_tempo,
        node: mod_curve_sec,
    });
    assert!((sec_dyn.tempo_at(16, &[]) - 160.0).abs() < 0.05);

    // LiveValue on Section beats DirectMod on Section.
    let sec_live = [(chorus_tempo, ConductorSlotParam::Tempo.normalize(172.0))];
    assert!((sec_dyn.tempo_at(16, &sec_live) - 172.0).abs() < 0.05);
}

#[test]
fn eval_value_points_handles_non_finite_time_and_unsorted_points() {
    let points = vec![
        ValuePoint {
            step: 8,
            value: 0.8,
        },
        ValuePoint {
            step: 2,
            value: 0.2,
        },
        ValuePoint {
            step: 20,
            value: 0.9,
        },
    ];
    for t in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(eval_value_points(16, ValueMode::Ramp, &points, t), None);
        assert_eq!(eval_value_points(16, ValueMode::Hold, &points, t), None);
    }
    for t in [0.0, 5.0, 15.5, -3.5] {
        let ramp = eval_value_points(16, ValueMode::Ramp, &points, t).unwrap();
        let hold = eval_value_points(16, ValueMode::Hold, &points, t).unwrap();
        assert!(ramp.is_finite(), "ramp at {t} must be finite");
        assert!(hold.is_finite(), "hold at {t} must be finite");
    }
}

#[test]
fn patch_score_sound_updates_section_pinned_params_and_tracks_structural_compatibility() {
    let mut base = Project::demo();
    base.sections.clear();
    base.instances.clear();
    let rack_id = base.voice_racks().next().unwrap().id;
    let cutoff = ParamRef::Rack {
        rack: rack_id,
        param: RackParam::Cutoff,
    };
    base.sections.push(Section {
        id: 200,
        name: "B".into(),
        length_steps: 16,
        conductor: ConductorSlots::default(),
        items: Vec::new(),
        values: vec![(cutoff, 800.0)],
        node_overrides: Vec::new(),
    });
    base.instances.push(SectionInstance {
        id: 201,
        section: 200,
        start_step: 16,
        conductor: ConductorSlots::default(),
        overrides: Vec::new(),
        values: Vec::new(),
        node_overrides: Vec::new(),
    });
    let compiled = base.compile().unwrap();
    // Base edit on a section-pinned param must update step 0..16 in the recomputed ModLane.
    let mut edited = base.clone();
    edited.racks[0]
        .voice_patch_mut()
        .unwrap()
        .set_cutoff_hz(2_400.0)
        .unwrap();
    assert!(base.sound_patch_compatible(&edited));
    let patched = edited
        .patch_score_sound(&compiled, &LiveFlags::default())
        .unwrap();
    let fresh = edited.compile().unwrap();
    assert_eq!(patched.mod_lanes, fresh.mod_lanes);

    // Renaming a zone or editing a cable invalidates sound_patch_compatible.
    let mut renamed_zone = base.clone();
    renamed_zone.racks[0]
        .voice_patch_mut()
        .unwrap()
        .try_edit_zone_at(0, |z| z.set_name("Renamed"))
        .unwrap();
    assert!(!base.sound_patch_compatible(&renamed_zone));

    let mut rewired = base.clone();
    rewired.racks[0]
        .voice_patch_mut()
        .unwrap()
        .try_edit_zone_at(0, |z| {
            let mut c = z.cables()[0];
            z.remove_cable(c.id)?;
            c.id += 50;
            z.add_cable(c)
        })
        .unwrap();
    assert!(!base.sound_patch_compatible(&rewired));

    // Changing a Modulation's node or a FilterPatch's env_node_id invalidates timeline_compatible.
    let mut mod_a = Project::demo();
    mod_a.nodes.push(Node::named(
        900,
        "CurveA",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.2,
            }],
        },
    ));
    mod_a.nodes.push(Node::named(
        901,
        "CurveB",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.8,
            }],
        },
    ));
    mod_a.modulations.push(Modulation {
        id: 902,
        name: "CutMod".into(),
        target: cutoff,
        node: 900,
    });
    let mut mod_b = mod_a.clone();
    mod_b.modulations[0].node = 901;
    assert!(!mod_a.timeline_compatible(&mod_b));

    let mut flt_a = Project::demo();
    flt_a.nodes.push(Node::named(
        910,
        "TrigA",
        NodeBody::Rhythm {
            steps: vec![true, false, false, false],
        },
    ));
    flt_a.nodes.push(Node::named(
        911,
        "TrigB",
        NodeBody::Rhythm {
            steps: vec![false, true, false, false],
        },
    ));
    let mut dev = EffectDevice::filter(920);
    if let EffectKind::Filter(ref mut patch) = dev.kind {
        patch.env_node_id = Some(910);
    }
    flt_a.master.chain.push(dev);
    let mut flt_b = flt_a.clone();
    if let EffectKind::Filter(ref mut patch) = flt_b.master.chain.last_mut().unwrap().kind {
        patch.env_node_id = Some(911);
    }
    assert!(!flt_a.timeline_compatible(&flt_b));
}

#[test]
fn swing_and_ratchet_at_step_zero_never_wrap_and_use_previous_step_harmony() {
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
    p.racks
        .push(test_voice_rack(1, "Lead", RackPatch::default_synth()));
    // Event ONLY on step 15 (last step of 16-step bar), NEVER on step 0.
    p.nodes.push(Node::named(
        10,
        "LateHit",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![note_ev(15, 1, 0.5)],
        },
    ));
    p.nodes.push(Node::named(
        11,
        "Swung",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.45 },
            bypassed: false,
            main: 10,
            side: Vec::new(),
        },
    ));
    p.nodes.push(Node::named(
        12,
        "Ratcheted",
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 2 },
            bypassed: false,
            main: 10,
            side: Vec::new(),
        },
    ));
    p.lanes.push(Lane {
        id: 20,
        name: "SwungLane".into(),
        rack: 1,
        voice: VoiceSlots::default(),
        placements: vec![Placement::new(30, 11, 0, 16)],
        launch: Vec::new(),
    });
    let score = p.compile().unwrap();
    // Step 0 must NOT pull step 15 across the start boundary!
    assert!(score.step_events(0).is_empty());

    p.lanes[0].placements[0].node = 12;
    let ratchet_score = p.compile().unwrap();
    assert!(ratchet_score.step_events(0).is_empty());
}

#[test]
fn mutate_prunes_references_across_removals_resizes_values_and_rejects_zero_ids() {
    let mut p = Project::demo();
    let rack_id = p.racks[0].id;
    let ret_id = p.max_id() + 1;
    let mut ret = cadence_sound::mixer::Rack::return_rack(ret_id, "Verb");
    let eff_id = ret_id + 1;
    ret.chain.push(EffectDevice::reverb(eff_id));
    p.racks.push(ret);
    p.racks[0]
        .add_send(cadence_sound::mixer::RackSend::new(ret_id, 0.5).unwrap())
        .unwrap();
    p.ducks.push(
        cadence_sound::mixer::Duck::new(
            eff_id + 1,
            "DuckRet",
            p.lanes[0].id,
            cadence_sound::mixer::RackRef::Rack(ret_id),
            0.5,
            120.0,
        )
        .unwrap(),
    );
    let send_addr = ParamRef::Send {
        rack: cadence_sound::mixer::RackRef::Rack(rack_id),
        target: ret_id,
    };
    let eff_addr = ParamRef::Effect {
        device: eff_id,
        param: cadence_sound::mixer::EffectParam::Mix,
    };
    let mut mac = MacroControl::new(0, "M1");
    mac.bindings.push(MacroBinding::new(send_addr, 0.0, 1.0));
    mac.bindings.push(MacroBinding::new(eff_addr, 0.0, 1.0));
    p.macros.push(mac);
    p.validate().unwrap();

    // Removing the return rack prunes sends, ducks, effect refs, and macro bindings cleanly.
    p.apply(Edit::RemoveRack { id: ret_id }).unwrap();
    assert!(p.racks[0].out().sends().is_empty());
    assert!(!p
        .ducks
        .iter()
        .any(|d| d.target() == cadence_sound::mixer::RackRef::Rack(ret_id)));
    assert!(p.macros[0].bindings.is_empty());

    // ResizeNode works on SeededValues and preserves step-0 point when truncating Values.
    let sv_id = p.max_id() + 1;
    p.apply(Edit::PutNode {
        node: Node::named(
            sv_id,
            "SeedCurve",
            NodeBody::SeededValues {
                unit: ValueUnit::Normalized,
                period: 16,
                seed: 7,
                min: 0.0,
                max: 1.0,
            },
        ),
    })
    .unwrap();
    p.apply(Edit::ResizeNode {
        node: sv_id,
        length: 8,
    })
    .unwrap();
    assert!(matches!(
        p.node(sv_id).unwrap().body,
        NodeBody::SeededValues { period: 8, .. }
    ));

    let v_id = p.max_id() + 1;
    p.apply(Edit::PutNode {
        node: Node::named(
            v_id,
            "LatePoints",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 10,
                    value: 0.65,
                }],
            },
        ),
    })
    .unwrap();
    p.apply(Edit::ResizeNode {
        node: v_id,
        length: 4,
    })
    .unwrap();
    let NodeBody::Values {
        period, ref points, ..
    } = p.node(v_id).unwrap().body
    else {
        panic!("expected Values");
    };
    assert_eq!(period, 4);
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].step, 0);

    // Zero IDs are rejected by Project::validate().
    let mut bad_zero = Project::demo();
    bad_zero.nodes[0].id = 0;
    assert!(bad_zero.validate().is_err());

    let mut bad_rack = Project::demo();
    bad_rack.racks[0].id = 0;
    assert!(bad_rack.validate().is_err());
}

#[test]
fn is_inline_node_sample_placement_step_and_adjacent_event_substep_invariants() {
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
    p.racks
        .push(test_voice_rack(1, "Lead", RackPatch::default_synth()));
    // Unnamed node with 1 pointer is inline; 0 or 2 pointers is not.
    p.nodes.push(Node::new(
        10,
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                note_ev(0, 1, 0.4),
                note_ev(0, 3, 0.4).with_offset(0.5).unwrap(),
                note_ev(1, 5, 0.4),
            ],
        },
    ));
    assert!(p.is_inline_node(10));
    p.lanes.push(Lane {
        id: 20,
        name: "L".into(),
        rack: 1,
        voice: VoiceSlots {
            feel: Some(0.25),
            ..VoiceSlots::default()
        },
        placements: vec![Placement::new(30, 10, 0, 16)],
        launch: Vec::new(),
    });
    assert!(p.is_inline_node(10));
    // Once a second consumer points to node 10, it is no longer inline.
    p.lanes[0].placements.push(Placement::new(31, 10, 16, 16));
    assert!(!p.is_inline_node(10));
    p.lanes[0].placements.pop();
    assert!(p.is_inline_node(10));

    // resolve_placement matches compiled step events (including swing offset on odd steps).
    let flags = LiveFlags::default();
    let score = p.compile().unwrap();
    let sampled_odd = p.resolve_placement(30, 1).unwrap();
    let compiled_odd = score.step_events(1);
    assert_eq!(sampled_odd.events.len(), compiled_odd.len());
    assert!((sampled_odd.events[0].offset() - compiled_odd[0].offset).abs() < 1e-4);

    // adjacent_event forward from (step 0, sub_step = None, tone = Some(0)) visits sub_step 1 at step 0!
    let cursor = cadence_playback::arrangement_view::EventCursor {
        lane: 20,
        song_step: 0,
        sub_step: None,
        tone: Some(0),
    };
    let next = cadence_playback::arrangement_view::adjacent_event(&p, &score, &flags, cursor, true)
        .unwrap()
        .expect("second sub-step occurrence at step 0");
    assert_eq!(next.key.song_step, 0);
    assert_eq!(next.key.sub_step, 1);

    // Live Override with timeline == None or past EndRule::Continue still preserves song_step and compiles cleanly.
    p.end = EndRule::Continue;
    let ov = Override {
        lane: 20,
        entry: Launchable::new(10),
        anchor: 0,
    };
    let seg_none = LiveSegment {
        from: 0,
        song: &p,
        flags: &flags,
        active: &[ov],
        timeline: None,
        audition: None,
        live_values: &[],
    };
    let live_score = p.compile_live(&flags, 0, &[seg_none]).unwrap();
    assert!(!live_score.events.is_empty());
}

#[test]
fn resolve_param_at_composes_fader_trim_and_multiplicative_out_gain_scale() {
    use cadence_sound::mixer::{OutParam, Rack, RackRef};
    use cadence_sound::rack::ModuleParam;
    use cadence_model::params::ParamRef;
    use cadence_sound::mixer::ValueMode;

    assert_eq!(
        ModuleParam::SampleStart.normalize_with_frames(100.0, 0),
        None
    );
    assert_eq!(
        ModuleParam::SampleStart.normalize_with_frames(250.0, 1_000),
        Some(0.25)
    );

    let mut p = Project::empty();
    let r = Rack::voice(1, "Synth", RackPatch::default_synth())
        .with_out_gain(0.5)
        .unwrap();
    p.racks.push(r);
    p.nodes.push(Node::named(
        10,
        "Shape",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 1.0,
                },
                ValuePoint {
                    step: 8,
                    value: 0.5,
                },
            ],
        },
    ));
    let gain_addr = ParamRef::Out {
        rack: RackRef::Rack(1),
        param: OutParam::Gain,
    };
    p.modulations.push(Modulation {
        id: 1,
        name: "GainShape".into(),
        target: gain_addr,
        node: 10,
    });

    // At step 0, scale = 1.0 multiplies fader 0.5 -> effective 0.5 (never +6 dB 2.0!).
    let nat_0 = p.resolve_param_native_at(gain_addr, Some(0), &[]).unwrap();
    assert!((nat_0 - 0.5).abs() < 1e-5, "got {nat_0}");
    let norm_0 = p.resolve_param_at(gain_addr, Some(0), &[]).unwrap();
    assert!((norm_0 - OutParam::Gain.normalize(0.5)).abs() < 1e-5);

    // At step 8, scale = 0.5 multiplies fader 0.5 -> effective 0.25.
    let nat_8 = p.resolve_param_native_at(gain_addr, Some(8), &[]).unwrap();
    assert!((nat_8 - 0.25).abs() < 1e-5, "got {nat_8}");

    // Live value rides multiplicative scale (`0.8 * 0.5 = 0.4`).
    let nat_live = p
        .resolve_param_native_at(gain_addr, Some(8), &[(gain_addr, 0.8)])
        .unwrap();
    assert!((nat_live - 0.4).abs() < 1e-5, "got {nat_live}");
}

#[test]
fn values_shift_honors_dynamic_shift_steps_and_swing_carryover_respects_context_mode() {
    use cadence_model::material::{
        ContextMode, Item, Key, Lane, Modulation, Node, NodeBody, Placement, Section,
        SectionInstance, TransformOp, ValuePoint, ValueUnit,
    };
    use cadence_sound::mixer::{LiveFlags, OutParam, Rack, RackRef};
    use cadence_music::event::NoteEvent;
    use cadence_model::params::NodeParam;
    use cadence_model::params::ParamRef;
    use cadence_sound::mixer::ValueMode;
    use cadence_sound::rack::RackPatch;

    // 1. Dynamic `NodeParam::ShiftSteps` override shifts `Values` nodes.
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap();
    p.racks
        .push(Rack::voice(1, "Lead", RackPatch::default_synth()));
    // Curve: 0.2 at steps 0..4, 0.9 at steps 4..8.
    p.nodes.push(Node::named(
        10,
        "BaseCurve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 8,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 4,
                    value: 0.9,
                },
            ],
        },
    ));
    p.nodes.push(Node::named(
        11,
        "ShiftedCurve",
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 0 },
            bypassed: false,
            main: 10,
            side: Vec::new(),
        },
    ));
    let pan_addr = ParamRef::Out {
        rack: RackRef::Rack(1),
        param: OutParam::Pan,
    };
    p.modulations.push(Modulation {
        id: 1,
        name: "PanShift".into(),
        target: pan_addr,
        node: 11,
    });
    let shift_addr = ParamRef::Node {
        node: 11,
        param: NodeParam::ShiftSteps,
    };

    // Unshifted at step 4 -> 0.9.
    let unshifted = p.resolve_param_at(pan_addr, Some(4), &[]).unwrap();
    assert!((unshifted - 0.9).abs() < 1e-5, "got {unshifted}");

    // Live override shifting by +4 steps delays the 0.9 segment so step 4 reads step 0 (0.2).
    let shift_plus_4_norm = p.normalize_param_native(shift_addr, 4.0).unwrap();
    let shifted_live = p
        .resolve_param_at(pan_addr, Some(4), &[(shift_addr, shift_plus_4_norm)])
        .unwrap();
    assert!(
        (shifted_live - 0.2).abs() < 1e-5,
        "dynamic ShiftSteps live override must shift Values node: got {shifted_live}"
    );

    // 2. `Swing` carry-over across a section pickup boundary (`step 15 -> step 16`) honors
    //    `ContextMode::Own` vs `ContextMode::Follow` on `prev_ctx`.
    let mut sp = Project::empty();
    sp.bars = cadence_music::tempo::BarCount::new(2).unwrap();
    sp.root_midi = 60; // Song root = C4 (60)
    sp.racks
        .push(Rack::voice(1, "Keys", RackPatch::default_synth()));
    sp.lanes.push(Lane::new(1, "Keys", 1));
    // Odd step 15 with sub-step offset 0.8 + Swing 0.35 = 1.15 carries over into step 16.
    sp.nodes.push(Node::named(
        22,
        "PickupOdd",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(15, 1).with_offset(0.8).unwrap()],
        },
    ));
    sp.nodes.push(Node::named(
        23,
        "SwungPickup",
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.35 },
            bypassed: false,
            main: 22,
            side: Vec::new(),
        },
    ));
    // Section 1 starts at step 16 (`16..32`) with conductor `root_midi = 67` (G4)
    // and a 1-step pickup item (`start_step: -1, length_steps: 5` -> song steps `15..20`).
    let mut sec = Section::new(1, "Chorus", 16);
    sec.conductor.key = Some(Key::new(67, sp.scale.clone()).unwrap());
    let mut pickup_pl = Placement::new(1, 23, -1, 5);
    pickup_pl.context = ContextMode::Own;
    sec.items.push(Item::Play {
        lane: 1,
        placement: pickup_pl,
    });
    sp.sections.push(sec);
    sp.instances.push(SectionInstance::new(1, 1, 16));

    // Under `ContextMode::Own`, the pickup step 15 belongs to Chorus (`root_midi = 67`),
    // so when swing pushes it into step 16 its `prev_ctx` resolves degree 1 as G4 (67).
    let score_own = sp.compile_with_flags(&LiveFlags::default()).unwrap();
    let (s16, e16) = score_own.step_ranges[16];
    assert_eq!(
        e16 - s16,
        1,
        "swung pickup step 15 must carry over into step 16"
    );
    assert_eq!(score_own.events[s16 as usize].midi, 67);

    // Under `ContextMode::Follow`, pickup step 15 precedes Chorus and reads Song root C4 (60).
    if let Item::Play { placement, .. } = &mut sp.sections[0].items[0] {
        placement.context = ContextMode::Follow;
    }
    let score_follow = sp.compile_with_flags(&LiveFlags::default()).unwrap();
    let (s16_f, e16_f) = score_follow.step_ranges[16];
    assert_eq!(e16_f - s16_f, 1);
    assert_eq!(score_follow.events[s16_f as usize].midi, 60);
}

#[test]
fn put_lane_dropping_placement_prunes_dangling_placement_refs() {
    let mut p = Project::demo();
    let lane = p.lanes[0].clone();
    let pl_id = lane.placements[0].id;
    let val_node_id = 9001;
    let mod_id = 9002;
    let target = ParamRef::Placement {
        placement: pl_id,
        slot: VoiceSlotParam::Dynamics,
    };
    p.apply_transaction(&[
        Edit::PutNode {
            node: Node::named(
                val_node_id,
                "PlDyn",
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 16,
                    mode: ValueMode::Hold,
                    points: vec![ValuePoint {
                        step: 0,
                        value: 0.75,
                    }],
                },
            ),
        },
        Edit::PutModulation {
            modulation: Modulation {
                id: mod_id,
                name: "PlMod".into(),
                target,
                node: val_node_id,
            },
        },
    ])
    .unwrap();
    assert!(p.modulations.iter().any(|m| m.target == target));

    let mut stripped_lane = lane;
    stripped_lane.placements.retain(|pl| pl.id != pl_id);
    p.apply_transaction(&[Edit::PutLane {
        lane: stripped_lane,
    }])
    .unwrap();
    assert!(
        !p.modulations.iter().any(|m| m.target == target),
        "PutLane dropping a placement must prune dangling ParamRef::Placement references"
    );
}

// From the model's sheet tests: it compiles, so it is the compiler's to check.
#[test]
fn mid_span_occluded_placement_does_not_carry_over_feel_from_occluded_prior_step() {
    let mut p = Project::empty();
    p.bars = cadence_music::tempo::BarCount::new(1).unwrap(); // 16 steps
    p.feel = Some(0.45); // heavy swing carries late odd-step notes into the next even step
    p.racks
        .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
    p.nodes.push(Node::named(
        1,
        "LateHit",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                // Odd step 1 with offset 0.70 + 0.45 swing = 1.15 -> carries into step 2!
                NoteEvent::degree(1, 1).with_offset(0.70).unwrap(),
            ],
        },
    ));
    let mut lane = Lane::new(20, "Lead", 10);
    lane.placements.push(Placement::new(100, 1, 0, 16));
    p.lanes.push(lane);

    // Silence step 1 specifically so placement 100 is visible on [0..1) and [2..16).
    let mut sec = Section::new(30, "S", 16);
    sec.items.push(Item::Silence {
        id: 500,
        lane: 20,
        start_step: 1,
        length_steps: 1,
    });
    p.sections.push(sec);
    p.instances.push(SectionInstance::new(40, 30, 0));
    p.validate().unwrap();

    let compiled = p.compile().unwrap();
    let compiled_at_2 = compiled.step_events(2);
    let resolved_at_2 = p.resolve_placement(100, 2).unwrap();
    assert!(
        compiled_at_2.is_empty(),
        "compiled step 2 must have no feel carry-over from occluded step 1"
    );
    assert!(
        resolved_at_2.events.is_empty(),
        "resolve_placement(step 2) must match compile() and omit feel carry-over from occluded step 1"
    );
}

#[test]
fn per_hit_lock_count_is_bounded_even_when_the_score_table_is_larger() {
    let mut score = cadence_model::material::Project::demo().compile().unwrap();
    let lock = ParamLock {
        target: InstrumentParam::Rack {
            param: cadence_sound::rack::RackParam::Gain,
        },
        value: 0.5,
    };
    let first = score.locks.len();
    score.locks.extend(std::iter::repeat_n(lock, MAX_NOTE_CONTROLS + 1));
    score.events[0].lock_start = first as u32;
    score.events[0].lock_len = MAX_NOTE_CONTROLS as u16;
    score.validate().unwrap();
    score.events[0].lock_len += 1;
    let error = score.validate().unwrap_err().to_string();
    assert!(error.contains("per-note controls"), "{error}");
}

#[test]
fn step_slot_stops_past_end_and_validate_rejects_corrupt_indices_and_nan() {
    let mut score = cadence_model::material::Project::demo().compile().unwrap();
    let len = score.arrangement_steps() as u64;

    score.end_rule = EndRule::Stop;
    assert_eq!(score.step_slot(len - 1), Some((len - 1) as usize));
    assert_eq!(score.step_slot(len), None);
    assert_eq!(score.step_slot(len + 16), None);

    score.end_rule = EndRule::Continue;
    assert_eq!(score.step_slot(len), None);

    // OOB step_ranges rejected.
    let mut bad_range = score.clone();
    bad_range.step_ranges[0] = (0, bad_range.events.len() as u32 + 5);
    assert!(bad_range.validate().is_err());

    // OOB rack_idx rejected.
    let mut bad_rack = score.clone();
    bad_rack.events[0].rack_idx = 250;
    assert!(bad_rack.validate().is_err());

    // OOB chord_len rejected.
    let mut bad_chord = score.clone();
    bad_chord.events[0].chord_len = (MAX_CHORD_TONES + 1) as u8;
    assert!(bad_chord.validate().is_err());

    // OOB lock range rejected.
    let mut bad_lock = score.clone();
    bad_lock.events[0].lock_start = u32::MAX;
    bad_lock.events[0].lock_len = 2;
    assert!(bad_lock.validate().is_err());

    // Empty / NaN ModLane rejected, and ModLane::evaluate(NaN) stays finite.
    let lane = ModLane {
        rack_idx: 0,
        target: InstrumentParam::Rack {
            param: cadence_sound::rack::RackParam::Cutoff,
        },
        mode: ValueMode::Ramp,
        values: vec![0.25, 0.75],
    };
    assert!(lane.evaluate(f64::NAN).is_finite());
    let mut bad_lane = score.clone();
    bad_lane.mod_lanes.push(ModLane {
        values: vec![f32::NAN],
        ..lane.clone()
    });
    assert!(bad_lane.validate().is_err());
}
