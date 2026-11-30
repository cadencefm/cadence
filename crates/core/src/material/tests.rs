use super::*;
use crate::evaluate::evaluate_notes_at;
use crate::mixer::{EffectDevice, EffectKind};
use crate::music::{self, ChordTone, EndRule, Step};
use crate::params::{InstrumentParam, ValueMode};
use crate::rack::{
    InPort, LoFiModule, ModuleKind, ModuleParam, PanelPin, PatchCable, RackModule, RackPatch,
    RackZone, ZoneParam,
};

fn note_step(degree: i16, gate: f32) -> Step {
    Step {
        active: true,
        pitch: crate::music::Pitch::degree(degree),
        velocity: 0.8,
        gate,
        ..Step::default()
    }
}

#[test]
fn evaluate_memoized_temporal_dag_keys_by_id_and_time() {
    let mut p = Project::empty();
    // Source rhythm: [true, false, false, false] (active ONLY on step 0 mod 4)
    p.patterns.push(Pattern {
        id: 1,
        name: "Pulse".into(),
        kind: PatternKind::Rhythm {
            steps: vec![true, false, false, false],
        },
    });
    // Shifted by +1 -> active ONLY on step 1 mod 4
    p.patterns.push(Pattern {
        id: 2,
        name: "ShiftedPulse".into(),
        kind: PatternKind::Shift {
            source: 1,
            steps: 1,
        },
    });
    // Stack of Pulse (active @ 0) and ShiftedPulse (active @ 1) sharing source 1 in one DAG!
    p.patterns.push(Pattern {
        id: 3,
        name: "Combined".into(),
        kind: PatternKind::Stack { parts: vec![1, 2] },
    });
    // Notes pattern + Mask sharing shifted source
    p.patterns.push(Pattern {
        id: 4,
        name: "Notes".into(),
        kind: PatternKind::Notes {
            steps: vec![
                note_step(1, 0.5),
                Step::default(),
                note_step(3, 0.5),
                Step::default(),
            ],
        },
    });
    p.patterns.push(Pattern {
        id: 5,
        name: "ShiftedNotes".into(),
        kind: PatternKind::Shift {
            source: 4,
            steps: 2,
        },
    });
    // Mask: ShiftedNotes (active at 0 & 2, degree 3 at 0) masked by source 4 (active at 0 & 2)!
    p.patterns.push(Pattern {
        id: 6,
        name: "MaskedShared".into(),
        kind: PatternKind::Mask {
            notes: 5,
            rhythm: 4,
        },
    });

    assert_eq!(
        p.evaluate_pattern(3, 0).unwrap(),
        PatternValue::Rhythm(true)
    );
    assert_eq!(
        p.evaluate_pattern(3, 1).unwrap(),
        PatternValue::Rhythm(true),
        "Shift(source, 1) must NOT see memoized (source, 1)=false from sibling branch"
    );
    assert_eq!(
        p.evaluate_pattern(3, 2).unwrap(),
        PatternValue::Rhythm(false)
    );

    let masked0 = p.evaluate_pattern(6, 0).unwrap();
    let PatternValue::Notes(s0) = masked0 else {
        panic!("expected Notes");
    };
    assert!(s0.active);
    assert_eq!(
        s0.pitch,
        crate::music::Pitch::degree(3),
        "ShiftedNotes at t=0 reads source(t=-2)=deg 3 while Mask rhythm reads source(t=0)=deg 1"
    );
}

#[test]
fn timescale_on_rhythm_uses_onset_interval_for_double_and_half_time() {
    let mut p = Project::empty();
    p.patterns.push(Pattern {
        id: 1,
        name: "OffHit".into(),
        kind: PatternKind::Rhythm {
            steps: vec![false, true],
        },
    });
    p.patterns.push(Pattern {
        id: 2,
        name: "FastOff".into(),
        kind: PatternKind::TimeScale {
            source: 1,
            num: 2,
            den: 1,
        },
    });
    // Double-time [false, true]: interval [0, 2) contains source step 1 (true) -> NOT skipped!
    assert_eq!(
        p.evaluate_pattern(2, 0).unwrap(),
        PatternValue::Rhythm(true)
    );
    assert_eq!(
        p.evaluate_pattern(2, 1).unwrap(),
        PatternValue::Rhythm(true)
    );

    // Half-time [true, false]: only fires at even steps 0, 4, 8 (NOT double-triggered at 1!).
    p.patterns.push(Pattern {
        id: 3,
        name: "OnHit".into(),
        kind: PatternKind::Rhythm {
            steps: vec![true, false],
        },
    });
    p.patterns.push(Pattern {
        id: 4,
        name: "SlowOn".into(),
        kind: PatternKind::TimeScale {
            source: 3,
            num: 1,
            den: 2,
        },
    });
    let slow_hits: Vec<bool> = (0..8)
        .map(|t| p.evaluate_pattern(4, t).unwrap().active())
        .collect();
    assert_eq!(
        slow_hits,
        vec![true, false, false, false, true, false, false, false]
    );

    // NotesFromValues over double-time Rhythm emits both 32nd-note sub-step hits.
    p.patterns.push(Pattern {
        id: 5,
        name: "AllTrue".into(),
        kind: PatternKind::Rhythm { steps: vec![true] },
    });
    p.patterns.push(Pattern {
        id: 6,
        name: "DoubleTrue".into(),
        kind: PatternKind::TimeScale {
            source: 5,
            num: 2,
            den: 1,
        },
    });
    p.patterns.push(Pattern {
        id: 7,
        name: "DegVal".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    });
    p.patterns.push(Pattern {
        id: 8,
        name: "DoubleNFV".into(),
        kind: PatternKind::NotesFromValues {
            values: 7,
            rhythm: 6,
            degree_offset: 0,
            velocity: 0.8,
            gate: 0.5,
        },
    });
    let evs = evaluate_notes_at(&p, 8, 0).unwrap();
    assert_eq!(evs.len(), 2);
    assert!(evs[0].offset.abs() < 1e-4);
    assert!((evs[1].offset - 0.5).abs() < 1e-4);
}

#[test]
fn swing_and_ratchet_carry_overflowing_substeps_across_step_boundaries() {
    let mut p = Project::empty();
    // Mini: step 0 = rest, step 1 = 4 notes at offsets 0.0, 0.25, 0.5, 0.75
    p.patterns.push(Pattern {
        id: 1,
        name: "SubMini".into(),
        kind: PatternKind::Mini {
            code: "~ [1 2 3 4]".into(),
            steps: 2,
        },
    });
    p.patterns.push(Pattern {
        id: 2,
        name: "SwungSub".into(),
        kind: PatternKind::Swing {
            source: 1,
            amount: 0.35,
        },
    });
    // Step 1 (odd): 0.0->0.35, 0.25->0.60, 0.50->0.85 stay in step 1; 0.75->1.10 carries to step 2!
    let s1 = evaluate_notes_at(&p, 2, 1).unwrap();
    assert_eq!(s1.len(), 3);
    assert!((s1[0].offset - 0.35).abs() < 1e-4);
    assert!((s1[1].offset - 0.60).abs() < 1e-4);
    assert!((s1[2].offset - 0.85).abs() < 1e-4);
    let s2 = evaluate_notes_at(&p, 2, 2).unwrap();
    assert_eq!(s2.len(), 1);
    assert_eq!(s2[0].step.pitch, crate::music::Pitch::degree(4));
    assert!(
        (s2[0].offset - 0.10).abs() < 1e-4,
        "overflowing Swing hit must carry into step 2 at 0.10, got {}",
        s2[0].offset
    );

    // Ratchet(count=4) over Swing(amount=0.40) on odd step 1 -> offsets 1.40, 1.65, 1.90, 2.15!
    p.patterns.push(Pattern {
        id: 3,
        name: "TwoNotes".into(),
        kind: PatternKind::Notes {
            steps: vec![Step::default(), note_step(5, 1.0)],
        },
    });
    p.patterns.push(Pattern {
        id: 4,
        name: "Swing40".into(),
        kind: PatternKind::Swing {
            source: 3,
            amount: 0.40,
        },
    });
    p.patterns.push(Pattern {
        id: 5,
        name: "RatchetOverSwing".into(),
        kind: PatternKind::Ratchet {
            source: 4,
            count: 4,
        },
    });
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
    p.patterns.push(Pattern {
        id: 1,
        name: "Ramp".into(),
        kind: PatternKind::Values {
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
    });
    p.patterns.push(Pattern {
        id: 2,
        name: "RevRamp".into(),
        kind: PatternKind::Reverse { source: 1 },
    });
    p.patterns.push(Pattern {
        id: 3,
        name: "RevRevRamp".into(),
        kind: PatternKind::Reverse { source: 2 },
    });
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

    // 2. Values(Hold): step-held reflection keeps sub-steps inside their reversed step
    p.patterns.push(Pattern {
        id: 4,
        name: "Hold".into(),
        kind: PatternKind::Values {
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
    });
    p.patterns.push(Pattern {
        id: 5,
        name: "RevHold".into(),
        kind: PatternKind::Reverse { source: 4 },
    });
    assert!((p.value_at(5, 0.0).unwrap() - 0.4).abs() < 1e-5);
    assert!((p.value_at(5, 0.5).unwrap() - 0.4).abs() < 1e-5);
    assert!((p.value_at(5, 3.5).unwrap() - 0.1).abs() < 1e-5);

    // 3. Notes with sub-step triplets: TimeScale(3/2, [1, 2, 3]) has period 2
    p.patterns.push(Pattern {
        id: 6,
        name: "TriSrc".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(1, 0.5), note_step(2, 0.5), note_step(3, 0.5)],
        },
    });
    p.patterns.push(Pattern {
        id: 7,
        name: "Triplets".into(),
        kind: PatternKind::TimeScale {
            source: 6,
            num: 3,
            den: 2,
        },
    });
    p.patterns.push(Pattern {
        id: 8,
        name: "RevTriplets".into(),
        kind: PatternKind::Reverse { source: 7 },
    });
    p.patterns.push(Pattern {
        id: 9,
        name: "RevRevTriplets".into(),
        kind: PatternKind::Reverse { source: 8 },
    });
    let mut rev_times: Vec<(f32, crate::music::Pitch)> = Vec::new();
    for t in 0..2 {
        for ev in evaluate_notes_at(&p, 8, t).unwrap() {
            rev_times.push((t as f32 + ev.offset, ev.step.pitch));
        }
    }
    assert_eq!(rev_times.len(), 3);
    // Exact uniform 2/3-step spacing preserved under Reverse!
    assert!((rev_times[1].0 - rev_times[0].0 - 2.0 / 3.0).abs() < 1e-3);
    assert!((rev_times[2].0 - rev_times[1].0 - 2.0 / 3.0).abs() < 1e-3);
    // Involution: Reverse(Reverse(Triplets)) == Triplets!
    for t in 0..2 {
        let orig = evaluate_notes_at(&p, 7, t).unwrap();
        let round = evaluate_notes_at(&p, 9, t).unwrap();
        assert_eq!(orig.len(), round.len());
        for (a, b) in orig.iter().zip(&round) {
            assert_eq!(a.step.pitch, b.step.pitch);
            assert!((a.offset - b.offset).abs() < 1e-3);
        }
    }
}

#[test]
fn validated_extreme_degree_compositions_compile_cleanly() {
    let mut p = Project::demo();
    let high_notes = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: high_notes,
        name: "HighNotes".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(music::MAX_DEGREE, 0.5)],
        },
    });
    let deg_plus = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: deg_plus,
        name: "Plus63".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 63.0,
            }],
        },
    });
    let added = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: added,
        name: "ExtremeAdd".into(),
        kind: PatternKind::AddDegrees {
            notes: high_notes,
            values: deg_plus,
        },
    });
    let nfv = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: nfv,
        name: "ExtremeNFV".into(),
        kind: PatternKind::NotesFromValues {
            values: deg_plus,
            rhythm: 3,
            degree_offset: 63,
            velocity: 0.8,
            gate: 0.5,
        },
    });
    p.parts[0].pattern = added;
    p.parts[2].pattern = nfv;
    p.validate().unwrap();
    let score = p.compile().unwrap();
    assert!(!score.events.is_empty());
}

#[test]
fn arp_held_chord_survives_intervening_short_note() {
    let mut p = Project::empty();
    let mut chord = note_step(1, 4.0);
    chord.chord = vec![
        ChordTone {
            pitch: crate::music::Pitch::Degree {
                degree: 3,
                accidental: 0,
            },
            velocity: 0.8,
            gate: 4.0,
        },
        ChordTone {
            pitch: crate::music::Pitch::Degree {
                degree: 5,
                accidental: 0,
            },
            velocity: 0.8,
            gate: 4.0,
        },
    ];
    // Step 0: 3-note chord held for 4 steps; Step 1: short passing note (gate=0.5); Step 2: rest.
    p.patterns.push(Pattern {
        id: 1,
        name: "ChordPlusGrace".into(),
        kind: PatternKind::Notes {
            steps: vec![chord, note_step(2, 0.5), Step::default(), Step::default()],
        },
    });
    p.patterns.push(Pattern {
        id: 2,
        name: "ArpOverChord".into(),
        kind: PatternKind::Arp {
            source: 1,
            mode: ArpMode::Up,
            rate: 1,
        },
    });
    // At step 2, the short note at step 1 has ended, but step 0's chord (gate=4.0) is STILL held!
    let s2 = evaluate_notes_at(&p, 2, 2).unwrap();
    assert_eq!(
        s2.len(),
        1,
        "Arp must keep arpeggiating step 0's held chord at step 2 despite short note at step 1"
    );
    assert_eq!(s2[0].step.pitch, crate::music::Pitch::degree(5));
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
                    (music::MIN_DEGREE..=music::MAX_DEGREE).contains(&deg),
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
    p.patterns.push(Pattern {
        id: shifted,
        name: "ShiftedEnergy".into(),
        kind: PatternKind::Shift {
            source: ramp_id,
            steps: 4,
        },
    });
    let reversed = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: reversed,
        name: "RevEnergy".into(),
        kind: PatternKind::Reverse { source: shifted },
    });
    assert_eq!(p.value_mode(shifted).unwrap(), ValueMode::Ramp);
    assert_eq!(p.value_mode(reversed).unwrap(), ValueMode::Ramp);

    // Compiling a modulation referencing a derived Ramp emits ValueMode::Ramp.
    p.modulations[0].pattern = reversed;
    let score = p.compile().unwrap();
    assert_eq!(score.mixer.automations[0].mode, ValueMode::Ramp);

    // FreezePattern preserves ValueMode::Ramp through derived pattern!
    let frozen_id = p.max_id() + 1;
    p.apply(Edit::FreezePattern {
        source: reversed,
        id: frozen_id,
        name: "FrozenEnergy".into(),
        start: 0,
        length: 16,
    })
    .unwrap();
    assert_eq!(p.value_mode(frozen_id).unwrap(), ValueMode::Ramp);

    // compile_filter_pattern: preserves smooth_attack on derived Ramp, rejects Values(Degrees),
    // detects sub-step >= 0.125, and supports up to 64 steps!
    assert!(p.compile_filter_pattern(reversed).unwrap().smooth_attack);
    assert!(
        p.compile_filter_pattern(2).is_none(),
        "Values(Degrees) must be rejected for filter envelope"
    );
    let sub_id = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: sub_id,
        name: "Swung32".into(),
        kind: PatternKind::Swing {
            source: 6, // 16-step Pulse
            amount: 0.15,
        },
    });
    // Make a 32-step swung pattern so 32 * 2 = 64 filter env steps!
    let long_pulse = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: long_pulse,
        name: "Pulse32".into(),
        kind: PatternKind::Notes {
            steps: (0..32)
                .map(|i| {
                    if i % 2 == 1 {
                        note_step(1, 0.5)
                    } else {
                        Step::default()
                    }
                })
                .collect(),
        },
    });
    let swung32 = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: swung32,
        name: "Swung32Long".into(),
        kind: PatternKind::Swing {
            source: long_pulse,
            amount: 0.15,
        },
    });
    let compiled_flt = p.compile_filter_pattern(swung32).unwrap();
    assert_eq!(compiled_flt.resolution, 32);
    assert_eq!(compiled_flt.length, 64);

    // Validate rejects Filter with Values(Degrees) env_pattern_id, accepts swung32,
    // and Project::consumers() includes both env_pattern_id and Boundary::Cycle!
    let flt_id = p.max_id() + 1;
    let mut flt = EffectDevice::filter(flt_id);
    if let EffectKind::Filter(ref mut fp) = flt.kind {
        fp.env_pattern_id = Some(2); // Harmony = Values(Degrees)
    }
    p.mixer.master.inserts.push(flt);
    assert!(p.validate().is_err());

    if let EffectKind::Filter(ref mut fp) = p.mixer.master.inserts.last_mut().unwrap().kind {
        fp.env_pattern_id = Some(swung32);
    }
    p.timing.launch = Boundary::Cycle { pattern: sub_id };
    p.validate().unwrap();
    assert!(p
        .consumers(swung32)
        .iter()
        .any(|c| c.kind == "effect" && c.id == flt_id));
    assert!(p.consumers(sub_id).iter().any(|c| c.kind == "timing"));
}

#[test]
fn parameter_links_sample_fractional_offset_and_a_live_override_replaces_only_its_own_lane() {
    let mut p = Project::demo();
    let ramp_id = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: ramp_id,
        name: "StepRamp".into(),
        kind: PatternKind::Values {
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
    });
    let ratch_id = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: ratch_id,
        name: "Ratch4".into(),
        kind: PatternKind::Ratchet {
            source: 1,
            count: 4,
        },
    });
    p.parts[0].pattern = ratch_id;
    p.parts[0].parameter_links.push(ParameterLink {
        target: InstrumentParam::Module {
            zone: 1,
            module: 4,
            param: ModuleParam::Cutoff,
        },
        pattern: ramp_id,
    });
    let score = p.compile().unwrap();
    let evs: Vec<_> = score
        .step_events(0)
        .iter()
        .filter(|e| e.part_id == Some(p.parts[0].id))
        .collect();
    assert_eq!(evs.len(), 4);
    let lock_vals: Vec<f32> = evs.iter().map(|e| score.event_locks(e)[0].value).collect();
    assert!((lock_vals[0] - 0.0).abs() < 1e-4);
    assert!((lock_vals[1] - 0.25).abs() < 1e-4);
    assert!((lock_vals[2] - 0.50).abs() < 1e-4);
    assert!((lock_vals[3] - 0.75).abs() < 1e-4);

    // A live Override on lane 2 plays Instrument 1, which lane 1's arrangement also plays.
    // The Override replaces what lane 2 was playing and nothing else: the instrument hears
    // both lanes, in lane order.
    let sparse_pat = p.max_id() + 1;
    p.patterns.push(Pattern {
        id: sparse_pat,
        name: "SparseHigh".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(15, 0.5), Step::default()],
        },
    });
    let ov_part_id = p.max_id() + 1;
    p.parts.push(Part::new(ov_part_id, "OvLead", sparse_pat, 1));
    p.lanes[1].parts.push(LanePart::new(ov_part_id));
    p.parts[0].pattern = 1; // 5-step Motif on lane 1 (active on step 0 AND step 1!)
    p.validate().unwrap();

    let flags = LiveFlags::default();
    let active = [Override {
        lane: p.lanes[1].id,
        part: LanePart::new(ov_part_id),
        anchor: 0,
    }];
    let seg = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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
    let inst0 = live_score.instrument_index(1).unwrap();
    let heard = |step: u64| -> Vec<Option<Id>> {
        live_score
            .step_events(step)
            .iter()
            .filter(|event| usize::from(event.inst_idx) == inst0)
            .map(|event| event.part_id)
            .collect()
    };
    // Step 0: lane 1's arranged hit, then the Override's hit on lane 2.
    assert_eq!(heard(0), [Some(p.parts[0].id), Some(ov_part_id)]);
    // Step 1: the Override rests and lane 1's arrangement keeps playing.
    assert_eq!(heard(1), [Some(p.parts[0].id)]);
    // Lane 2's own arrangement is replaced for as long as the Override is active.
    assert!(live_score
        .provenance
        .iter()
        .all(|origin| origin.lane != p.lanes[1].id || origin.part == ov_part_id));
}

#[test]
fn rack_instrument_and_patchbay_edits_enforce_invariants() {
    let mut p = Project::demo();
    let inst_id = p.instruments[0].id;
    let ch = p.instruments[0].channel;
    let alt_ch = p
        .mixer
        .channels
        .iter()
        .find(|c| c.id != ch && c.kind == crate::mixer::ChannelKind::Audio)
        .unwrap()
        .id;

    // 1. CreateInstrument rejects duplicate IDs.
    let dup_err = p
        .apply(Edit::CreateInstrument {
            instrument: InstrumentInstance {
                id: inst_id,
                name: "Duplicate".into(),
                channel: ch,
                rack: RackPatch::default_synth(),
            },
        })
        .expect_err("CreateInstrument must reject existing instrument ID");
    assert!(dup_err.to_string().contains("already exists"));

    // 2. UpdateInstrumentMeta updates trimmed name and/or channel without touching rack.
    let original_rack = p.instrument(inst_id).unwrap().rack.clone();
    p.apply(Edit::UpdateInstrumentMeta {
        id: inst_id,
        name: Some("  Saw Renamed  ".into()),
        channel: Some(alt_ch),
    })
    .expect("UpdateInstrumentMeta must succeed");
    let updated = p.instrument(inst_id).unwrap();
    assert_eq!(updated.name, "Saw Renamed");
    assert_eq!(updated.channel, alt_ch);
    assert_eq!(updated.rack, original_rack);
    assert!(p
        .apply(Edit::UpdateInstrumentMeta {
            id: 999_999,
            name: Some("Ghost".into()),
            channel: None,
        })
        .is_err());

    // 3. Create a fresh modular Rack instrument and exercise granular zone/module/cable/pin edits.
    let rack_id = p.max_id() + 1;
    p.apply(Edit::CreateInstrument {
        instrument: InstrumentInstance {
            id: rack_id,
            name: "ModLab".into(),
            channel: ch,
            rack: RackPatch::default_synth(),
        },
    })
    .unwrap();

    // Cannot remove the only zone.
    assert!(p
        .apply(Edit::RemoveRackZone {
            instrument: rack_id,
            zone: 1,
        })
        .is_err());

    // Add a second zone, reorder it to index 0, then verify both zones stay intact.
    let z2 = RackZone::sample_pad(2, "Snare", 38, "snare.wav");
    p.apply(Edit::AddRackZone {
        instrument: rack_id,
        zone: z2,
        index: None,
    })
    .unwrap();
    assert_eq!(p.instrument(rack_id).unwrap().rack.zones.len(), 2);
    p.apply(Edit::ReorderRackZone {
        instrument: rack_id,
        zone: 2,
        target_index: 0,
    })
    .unwrap();
    assert_eq!(p.instrument(rack_id).unwrap().rack.zones[0].id, 2);
    assert_eq!(p.instrument(rack_id).unwrap().rack.zones[1].id, 1);

    // Add a LoFi module onto zone 1, rename it, patch it, adjust cable amount, and pin it.
    let lofi_id = p
        .instrument(rack_id)
        .unwrap()
        .rack
        .zone(1)
        .unwrap()
        .next_module_id();
    p.apply(Edit::AddRackModule {
        instrument: rack_id,
        zone: 1,
        module: RackModule::new(lofi_id, "Crunch", ModuleKind::LoFi(LoFiModule::default())),
    })
    .unwrap();
    p.apply(Edit::RenameRackModule {
        instrument: rack_id,
        zone: 1,
        module: lofi_id,
        name: "  BitCrush  ".into(),
    })
    .unwrap();
    assert_eq!(
        p.instrument(rack_id)
            .unwrap()
            .rack
            .zone(1)
            .unwrap()
            .module(lofi_id)
            .unwrap()
            .name,
        "BitCrush"
    );

    // Cannot add a second Out module or remove the mandatory Out module.
    let out_id = p
        .instrument(rack_id)
        .unwrap()
        .rack
        .zone(1)
        .unwrap()
        .out_module()
        .unwrap()
        .id;
    assert!(p
        .apply(Edit::AddRackModule {
            instrument: rack_id,
            zone: 1,
            module: RackModule::new(
                lofi_id + 1,
                "Out2",
                ModuleKind::Out(crate::rack::OutModule::default()),
            ),
        })
        .is_err());
    assert!(p
        .apply(Edit::RemoveRackModule {
            instrument: rack_id,
            zone: 1,
            module: out_id,
        })
        .is_err());

    // Patch VCA (#3) -> BitCrush -> Out (#6), tweak cable amount, pin bits, then remove module.
    let cable_in_id = p
        .instrument(rack_id)
        .unwrap()
        .rack
        .zone(1)
        .unwrap()
        .next_cable_id();
    let score = p
        .apply_transaction(&[
            Edit::ConnectCable {
                instrument: rack_id,
                zone: 1,
                cable: PatchCable::new(cable_in_id, 3, lofi_id, InPort::In, 0.75),
            },
            Edit::SetCableAmount {
                instrument: rack_id,
                zone: 1,
                cable: cable_in_id,
                amount: 1.25,
            },
            Edit::PinPanelControl {
                instrument: rack_id,
                pin: PanelPin::module(1, lofi_id, ModuleParam::Bits, "Bits"),
                index: Some(0),
            },
        ])
        .unwrap();
    let compiled_inst = score.instruments.iter().find(|i| i.id == rack_id).unwrap();
    let g1 = compiled_inst.compiled_zone(1).unwrap();
    let c_idx = g1.cable_index_for_id(cable_in_id).unwrap();
    assert!((g1.cables[c_idx].amount - 1.25).abs() < 1e-6);
    assert_eq!(
        p.instrument(rack_id).unwrap().rack.panel_pins[0].label,
        "Bits"
    );

    // Removing BitCrush automatically disconnects its cable AND prunes its panel pin!
    p.apply(Edit::RemoveRackModule {
        instrument: rack_id,
        zone: 1,
        module: lofi_id,
    })
    .unwrap();
    assert!(p
        .instrument(rack_id)
        .unwrap()
        .rack
        .zone(1)
        .unwrap()
        .cable(cable_in_id)
        .is_none());
    assert!(p
        .instrument(rack_id)
        .unwrap()
        .rack
        .panel_pins
        .iter()
        .all(|pin| pin.label != "Bits"));

    // Unpin removes a panel pin cleanly; missing instrument ID rejected by UpdateRackPatch.
    let before_pins = p.instrument(rack_id).unwrap().rack.panel_pins.len();
    p.apply(Edit::UnpinPanelControl {
        instrument: rack_id,
        index: 0,
    })
    .unwrap();
    assert_eq!(
        p.instrument(rack_id).unwrap().rack.panel_pins.len(),
        before_pins - 1
    );
    assert!(p
        .apply(Edit::UpdateRackPatch {
            id: 888_888,
            rack: RackPatch::default_synth(),
        })
        .is_err());
}

#[test]
fn rack_structural_edits_prune_stale_pins_macros_modulations_and_part_links() {
    use crate::macros::{MacroBinding, MacroControl};
    use crate::params::ParamAddress;

    let mut p = Project::demo();
    let ch = p.mixer.channels[0].id;
    let kit_id = p.max_id() + 1;
    let part_id = kit_id + 1;
    let mod_z1_filter = kit_id + 2;
    let mod_z1_cable = kit_id + 3;
    let mod_z2_gain = kit_id + 4;
    let val_pat_id = p.patterns[6].id;
    let note_pat_id = p.patterns[0].id;

    let mut initial_rack = RackPatch::default_synth();
    initial_rack
        .zones
        .push(RackZone::sample_pad(2, "Snare", 38, "snare.wav"));
    // `default_synth()` already pins cable 5 ("Env Mod"); also pin zone 2's Gain!
    assert!(initial_rack
        .panel_pins
        .iter()
        .any(|pin| pin.target == InstrumentParam::Cable { zone: 1, cable: 5 }));
    initial_rack
        .panel_pins
        .push(PanelPin::zone(2, ZoneParam::Gain, "SnareLvl"));

    let mut part = Part::new(part_id, "KitPart", note_pat_id, kit_id);
    part.parameter_links = vec![
        ParameterLink {
            target: InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            pattern: val_pat_id,
        },
        ParameterLink {
            target: InstrumentParam::Cable { zone: 1, cable: 5 },
            pattern: val_pat_id,
        },
        ParameterLink {
            target: InstrumentParam::Zone {
                zone: 2,
                param: ZoneParam::Gain,
            },
            pattern: val_pat_id,
        },
    ];

    let mut mac = MacroControl::new(0, "Rack Macro");
    mac.value = 0.75;
    mac.bindings = vec![
        // Survives all structural edits below (Rack bus gain).
        MacroBinding::new(
            ParamAddress::Rack {
                instrument: kit_id,
                param: crate::rack::RackParam::Gain,
            },
            0.0,
            1.0,
        ),
        // Survives zone 2 removal, pruned when cable 5 is disconnected.
        MacroBinding::new(
            ParamAddress::Cable {
                instrument: kit_id,
                zone: 1,
                cable: 5,
            },
            0.5,
            1.0,
        ),
        // Pruned when zone 2 is removed.
        MacroBinding::new(
            ParamAddress::Zone {
                instrument: kit_id,
                zone: 2,
                param: ZoneParam::Gain,
            },
            0.0,
            1.0,
        ),
        // Pruned when Filter module #2 is removed.
        MacroBinding::new(
            ParamAddress::Module {
                instrument: kit_id,
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            0.0,
            1.0,
        ),
    ];

    let score = p
        .apply_transaction(&[
            Edit::CreateInstrument {
                instrument: InstrumentInstance {
                    id: kit_id,
                    name: "HybridRack".into(),
                    channel: ch,
                    rack: initial_rack.clone(),
                },
            },
            Edit::PutPart { part },
            Edit::PutModulation {
                modulation: Modulation {
                    id: mod_z1_filter,
                    name: "Z1 Cutoff".into(),
                    target: ModulationTarget::Instrument {
                        instrument: kit_id,
                        parameter: InstrumentParam::Module {
                            zone: 1,
                            module: 2,
                            param: ModuleParam::Cutoff,
                        },
                    },
                    pattern: val_pat_id,
                },
            },
            Edit::PutModulation {
                modulation: Modulation {
                    id: mod_z1_cable,
                    name: "Z1 EnvMod".into(),
                    target: ModulationTarget::Instrument {
                        instrument: kit_id,
                        parameter: InstrumentParam::Cable { zone: 1, cable: 5 },
                    },
                    pattern: val_pat_id,
                },
            },
            Edit::PutModulation {
                modulation: Modulation {
                    id: mod_z2_gain,
                    name: "Z2 Gain".into(),
                    target: ModulationTarget::Instrument {
                        instrument: kit_id,
                        parameter: InstrumentParam::Zone {
                            zone: 2,
                            param: ZoneParam::Gain,
                        },
                    },
                    pattern: val_pat_id,
                },
            },
            Edit::PutMacro { macro_control: mac },
        ])
        .expect("initial Rack setup with macro/mod/part/pin bindings must compile");

    // Verify static Macro binding on cable #5 propagated into CompiledZoneGraph!
    let sc_inst = score.instruments.iter().find(|i| i.id == kit_id).unwrap();
    let g1 = sc_inst.compiled_zone(1).unwrap();
    let c5 = g1.cables[g1.cable_index_for_id(5).unwrap()];
    // Macro value 0.75 over [0.5, 1.0] => norm 0.875 on Filter Cv (-6..=6 oct) => +4.5 oct.
    assert!(
        (c5.amount - 4.5).abs() < 1e-4,
        "static macro must update CompiledCable.amount, got {}",
        c5.amount
    );

    // Step A: Reordering zones preserves EVERY reference (stable zone_id!).
    p.apply(Edit::ReorderRackZone {
        instrument: kit_id,
        zone: 2,
        target_index: 0,
    })
    .unwrap();
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 4);
    assert_eq!(p.part(part_id).unwrap().parameter_links.len(), 3);

    // Step B: RemoveRackZone(2) via apply_edit_only prunes zone 2 refs across all 4 tables!
    let mut direct = p.clone();
    direct
        .apply_edit_only(&Edit::RemoveRackZone {
            instrument: kit_id,
            zone: 2,
        })
        .unwrap();
    direct
        .validate()
        .expect("apply_edit_only(RemoveRackZone) must prune stale refs and stay valid");
    assert_eq!(direct.macro_control(0).unwrap().bindings.len(), 3);
    assert!(direct
        .instrument(kit_id)
        .unwrap()
        .rack
        .panel_pins
        .iter()
        .all(|pin| pin.label != "SnareLvl"));

    p.apply(Edit::RemoveRackZone {
        instrument: kit_id,
        zone: 2,
    })
    .unwrap();
    assert!(!p.modulations.iter().any(|m| m.id == mod_z2_gain));
    assert_eq!(p.part(part_id).unwrap().parameter_links.len(), 2);

    // Step C: DisconnectCable(5) prunes cable 5 pin, modulation, part link, and macro binding!
    p.apply(Edit::DisconnectCable {
        instrument: kit_id,
        zone: 1,
        cable: 5,
    })
    .unwrap();
    assert!(!p.modulations.iter().any(|m| m.id == mod_z1_cable));
    assert_eq!(p.part(part_id).unwrap().parameter_links.len(), 1);
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 2);
    assert!(p
        .instrument(kit_id)
        .unwrap()
        .rack
        .panel_pins
        .iter()
        .all(|pin| pin.target != InstrumentParam::Cable { zone: 1, cable: 5 }));

    // Step D: RemoveRackModule(Filter #2) prunes Filter cutoff modulation, link, macro, and pins!
    p.apply(Edit::RemoveRackModule {
        instrument: kit_id,
        zone: 1,
        module: 2,
    })
    .unwrap();
    assert!(!p.modulations.iter().any(|m| m.id == mod_z1_filter));
    assert!(p.part(part_id).unwrap().parameter_links.is_empty());
    let remaining = &p.macro_control(0).unwrap().bindings;
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].target,
        ParamAddress::Rack {
            instrument: kit_id,
            param: crate::rack::RackParam::Gain,
        }
    );

    // Step E: UpdateRackPatch to a bare blank_modular also validates cleanly!
    p.apply(Edit::UpdateRackPatch {
        id: kit_id,
        rack: RackPatch::blank_modular(),
    })
    .unwrap();
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 1);
}

#[test]
fn typed_channel_and_effect_edits_enforce_structural_invariants_and_round_trip() {
    use crate::macros::{MacroBinding, MacroControl};
    use crate::mixer::{
        Channel, ChannelKind, ChannelParam, ChannelRef, ChannelSend, EffectKind, EffectParam,
        EqPatch,
    };
    use crate::params::ParamAddress;
    use crate::take::diff_project_edits;

    let mut p = Project::demo();
    let audio_ch_id = p
        .mixer
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Audio)
        .unwrap()
        .id;
    let other_audio_ch_id = p
        .mixer
        .channels
        .iter()
        .find(|c| c.id != audio_ch_id && c.kind == ChannelKind::Audio)
        .unwrap()
        .id;

    // 1. CreateChannel rejects duplicate channel IDs and duplicate effect device IDs.
    let dup_ch = Channel::new(audio_ch_id, ChannelKind::Group, "Duplicate");
    let err = p
        .apply(Edit::CreateChannel { channel: dup_ch })
        .expect_err("CreateChannel must reject existing channel ID");
    assert!(err.to_string().contains("already exists"));

    let ret_id = p.max_id() + 1;
    let mut ret_ch = Channel::new(ret_id, ChannelKind::Return, "Verb Return");
    let existing_dev_id = p
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .chain(p.mixer.master.inserts.iter())
        .next()
        .map(|d| d.id);
    if let Some(dup_dev_id) = existing_dev_id {
        let mut bad_ch = ret_ch.clone();
        bad_ch.inserts.push(EffectDevice::reverb(dup_dev_id));
        assert!(
            p.apply(Edit::CreateChannel { channel: bad_ch }).is_err(),
            "CreateChannel must reject colliding effect device ID"
        );
    }
    let dup_internal_id = ret_id + 1;
    let mut bad_internal = ret_ch.clone();
    bad_internal
        .inserts
        .push(EffectDevice::reverb(dup_internal_id));
    bad_internal
        .inserts
        .push(EffectDevice::delay(dup_internal_id));
    assert!(
        p.apply(Edit::CreateChannel {
            channel: bad_internal,
        })
        .is_err(),
        "CreateChannel must reject duplicate device IDs inside inserts"
    );

    // Creating a fresh Return channel succeeds.
    ret_ch.strip.gain = 0.85;
    p.apply(Edit::CreateChannel {
        channel: ret_ch.clone(),
    })
    .expect("CreateChannel must accept fresh Return channel");
    assert_eq!(p.channel(ret_id).unwrap().kind, ChannelKind::Return);

    // Sneaky RemoveChannel + CreateChannel changing ChannelKind in one tx is rejected!
    let ret_as_group = Channel::new(ret_id, ChannelKind::Group, "Morph Attempt");
    let err = p
        .apply_transaction_validated(&[
            Edit::RemoveChannel { id: ret_id },
            Edit::CreateChannel {
                channel: ret_as_group,
            },
        ])
        .expect_err("RemoveChannel + CreateChannel kind swap must fail");
    assert!(err.to_string().contains("Return") && err.to_string().contains("Group"));

    // 2. UpdateChannelMeta updates name, output, and sends without touching kind, strip, or inserts.
    let grp_id = p.max_id() + 1;
    p.apply(Edit::CreateChannel {
        channel: Channel::new(grp_id, ChannelKind::Group, "Drum Bus"),
    })
    .unwrap();
    let prev_strip = p.channel(audio_ch_id).unwrap().strip;
    let prev_inserts = p.channel(audio_ch_id).unwrap().inserts.clone();
    p.apply(Edit::UpdateChannelMeta {
        id: audio_ch_id,
        name: Some("  Lead Bus  ".into()),
        output: Some(ChannelRef::Channel(grp_id)),
        sends: Some(vec![ChannelSend {
            target: ret_id,
            amount: 0.35,
        }]),
    })
    .expect("UpdateChannelMeta must succeed");
    let updated_ch = p.channel(audio_ch_id).unwrap();
    assert_eq!(updated_ch.name, "Lead Bus");
    assert_eq!(updated_ch.kind, ChannelKind::Audio);
    assert_eq!(updated_ch.output, ChannelRef::Channel(grp_id));
    assert_eq!(updated_ch.sends.len(), 1);
    assert_eq!(updated_ch.sends[0].target, ret_id);
    assert_eq!(updated_ch.strip, prev_strip);
    assert_eq!(updated_ch.inserts, prev_inserts);

    assert!(
        p.apply(Edit::UpdateChannelMeta {
            id: 999_999,
            name: Some("Ghost".into()),
            output: None,
            sends: None,
        })
        .is_err(),
        "UpdateChannelMeta must reject missing channel"
    );

    // 3. AddEffect adds strictly new device IDs onto channels & Master and rejects duplicates/OOB.
    let eq_id = p.max_id() + 1;
    let comp_id = eq_id + 1;
    p.apply(Edit::AddEffect {
        channel: ChannelRef::Channel(audio_ch_id),
        device: EffectDevice::eq(eq_id),
        index: None,
    })
    .expect("AddEffect on Audio channel must succeed");
    assert_eq!(p.device(eq_id).unwrap().0, ChannelRef::Channel(audio_ch_id));

    // Duplicate device ID rejected across both same channel and Master.
    assert!(
        p.apply(Edit::AddEffect {
            channel: ChannelRef::Master,
            device: EffectDevice::delay(eq_id),
            index: None,
        })
        .is_err(),
        "AddEffect must reject duplicate device ID"
    );
    // Out-of-bounds index rejected.
    assert!(
        p.apply(Edit::AddEffect {
            channel: ChannelRef::Channel(audio_ch_id),
            device: EffectDevice::compressor(comp_id),
            index: Some(99),
        })
        .is_err(),
        "AddEffect must reject out-of-range index"
    );
    // Explicit index 0 inserts ahead of EQ.
    p.apply(Edit::AddEffect {
        channel: ChannelRef::Channel(audio_ch_id),
        device: EffectDevice::compressor(comp_id),
        index: Some(0),
    })
    .unwrap();
    assert_eq!(p.channel(audio_ch_id).unwrap().inserts[0].id, comp_id);
    assert_eq!(p.channel(audio_ch_id).unwrap().inserts[1].id, eq_id);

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
                channel: ChannelRef::Master,
                device: EffectDevice::reverb(eq_id),
                index: None,
            },
        ])
        .expect_err("RemoveEffect + AddEffect kind swap must fail");
    assert!(err.to_string().contains("EQ") && err.to_string().contains("Reverb"));

    // 5. MoveEffect reorders within a channel and moves across channels & Master preserving
    //    id, name, bypassed, kind, AND Macro bindings!
    let mut mac = MacroControl::new(0, "Tone");
    mac.bindings.push(MacroBinding::new(
        ParamAddress::Effect {
            device: eq_id,
            param: EffectParam::Low,
        },
        0.2,
        0.8,
    ));
    p.apply(Edit::PutMacro { macro_control: mac }).unwrap();

    // Same-channel reorder: move EQ ahead of Comp (slot 0).
    p.apply(Edit::MoveEffect {
        device: eq_id,
        target_channel: ChannelRef::Channel(audio_ch_id),
        target_slot: Some(0),
    })
    .unwrap();
    assert_eq!(p.channel(audio_ch_id).unwrap().inserts[0].id, eq_id);
    assert_eq!(p.channel(audio_ch_id).unwrap().inserts[1].id, comp_id);

    // Move across Audio channels.
    p.apply(Edit::MoveEffect {
        device: eq_id,
        target_channel: ChannelRef::Channel(other_audio_ch_id),
        target_slot: None,
    })
    .unwrap();
    assert_eq!(
        p.device(eq_id).unwrap().0,
        ChannelRef::Channel(other_audio_ch_id)
    );
    assert_eq!(p.device(eq_id).unwrap().1.name, "Warm EQ");
    assert!(p.device(eq_id).unwrap().1.bypassed);
    assert_eq!(p.device(eq_id).unwrap().1.kind, EffectKind::Eq(next_eq));
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 1);

    // Move onto Master at slot 0.
    p.apply(Edit::MoveEffect {
        device: eq_id,
        target_channel: ChannelRef::Master,
        target_slot: Some(0),
    })
    .unwrap();
    assert_eq!(p.device(eq_id).unwrap().0, ChannelRef::Master);
    assert_eq!(p.mixer.master.inserts[0].id, eq_id);
    assert_eq!(p.device(eq_id).unwrap().1.name, "Warm EQ");
    assert!(p.device(eq_id).unwrap().1.bypassed);
    assert_eq!(p.macro_control(0).unwrap().bindings.len(), 1);

    // Out-of-bounds MoveEffect target_slot is rejected.
    assert!(p
        .apply(Edit::MoveEffect {
            device: eq_id,
            target_channel: ChannelRef::Master,
            target_slot: Some(99),
        })
        .is_err());

    // 6. RemoveEffect removes from channel or Master, prunes stale Macro bindings, and rejects missing IDs.
    p.apply(Edit::RemoveEffect { device: eq_id }).unwrap();
    assert!(p.device(eq_id).is_none());
    assert!(
        p.macro_control(0).unwrap().bindings.is_empty(),
        "RemoveEffect must prune stale Macro bindings"
    );
    assert!(p.apply(Edit::RemoveEffect { device: eq_id }).is_err());

    // 7. diff_project_edits round-trips complex mixer changes using only typed channel/effect/param edits!
    let before = p.clone();
    let mut after = before.clone();
    // Create a brand new Return channel with a moved device + brand new device.
    let new_ret_id = after.max_id() + 1;
    let new_dly_id = new_ret_id + 1;
    let mut new_ret = Channel::new(new_ret_id, ChannelKind::Return, "Delay Return");
    new_ret.strip.gain = 0.72;
    new_ret.strip.pan = -0.25;
    // Move comp_id from audio_ch_id to new_ret, rename & bypass it, and put a brand new Delay ahead of it.
    let mut moved_comp = after
        .mixer
        .channels
        .iter_mut()
        .find(|c| c.id == audio_ch_id)
        .unwrap()
        .inserts
        .remove(0);
    assert_eq!(moved_comp.id, comp_id);
    moved_comp.name = "Ret Comp".into();
    moved_comp.bypassed = true;
    new_ret.inserts.push(EffectDevice::delay(new_dly_id));
    new_ret.inserts.push(moved_comp);
    after.mixer.channels.push(new_ret);

    // Update audio_ch_id metadata + strip gain/pan, and Master strip gain/pan + add a Master Limiter.
    let lim_id = new_dly_id + 1;
    let ch = after
        .mixer
        .channels
        .iter_mut()
        .find(|c| c.id == audio_ch_id)
        .unwrap();
    ch.name = "Lead Strip".into();
    ch.strip.gain = 1.25;
    ch.strip.pan = 0.4;
    ch.sends.push(ChannelSend {
        target: new_ret_id,
        amount: 0.5,
    });
    after.mixer.master.strip.gain = 0.92;
    after.mixer.master.strip.pan = -0.1;
    after
        .mixer
        .master
        .inserts
        .insert(0, EffectDevice::limiter(lim_id));

    let edits = diff_project_edits(&before, &after);
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::CreateChannel { channel } if channel.id == new_ret_id
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::UpdateChannelMeta { id, name: Some(n), .. } if *id == audio_ch_id && n == "Lead Strip"
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::SetParam {
            address: ParamAddress::Channel {
                channel: ChannelRef::Channel(id),
                param: ChannelParam::Gain,
            },
            value,
        } if *id == audio_ch_id && (*value - 1.25).abs() < 1e-6
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::SetParam {
            address: ParamAddress::Channel {
                channel: ChannelRef::Master,
                param: ChannelParam::Pan,
            },
            value,
        } if (*value + 0.1).abs() < 1e-6
    )));
    assert!(edits.iter().any(|e| matches!(
        e,
        Edit::MoveEffect {
            device,
            target_channel: ChannelRef::Channel(ch_id),
            ..
        } if *device == comp_id && *ch_id == new_ret_id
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
            channel: ChannelRef::Master,
            device,
            index: None | Some(0),
        } if device.id == lim_id
    )));

    let mut rebuilt = before.clone();
    rebuilt
        .apply_transaction_validated(&edits)
        .expect("diff_project_edits forward round-trip must succeed");
    assert_eq!(rebuilt.mixer, after.mixer);

    // Reverse diff (removing new channel/effects & moving comp back) also round-trips cleanly!
    let reverse_edits = diff_project_edits(&after, &before);
    assert!(reverse_edits.iter().any(|e| matches!(
        e,
        Edit::RemoveEffect { device } if *device == lim_id
    )));
    assert!(reverse_edits.iter().any(|e| matches!(
        e,
        Edit::RemoveChannel { id } if *id == new_ret_id
    )));
    rebuilt
        .apply_transaction_validated(&reverse_edits)
        .expect("diff_project_edits reverse round-trip must succeed");
    assert_eq!(rebuilt.mixer, before.mixer);
}

#[test]
fn patch_score_sound_propagates_zone_compilation_errors() {
    let mut project = Project::demo();
    let score = project.compile().unwrap();
    // Corrupt zone 0 with a dangling cable referencing a non-existent module ID.
    project.instruments[0].rack.zones[0]
        .cables
        .push(PatchCable::new(999, 1, 999, InPort::In, 1.0));
    let err = project
        .patch_score_sound(&score, &LiveFlags::default())
        .expect_err("patch_score_sound must propagate compile_zones errors");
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

    let edits = crate::take::diff_project_edits(&before, &after);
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
fn pattern_kind_summary_names_scalar_parameters() {
    let cases = [
        (
            PatternKind::Chance {
                source: 1,
                probability: 0.3,
                seed: 1,
            },
            "Chance 30%",
        ),
        (
            PatternKind::Swing {
                source: 1,
                amount: 0.18,
            },
            "Swing 18%",
        ),
        (
            PatternKind::TimeScale {
                source: 1,
                num: 3,
                den: 1,
            },
            "Time scale ×3",
        ),
        (
            PatternKind::TimeScale {
                source: 1,
                num: 3,
                den: 2,
            },
            "Time scale ×3/2",
        ),
        (
            PatternKind::Ratchet {
                source: 1,
                count: 2,
            },
            "Ratchet ×2",
        ),
        (
            PatternKind::Transpose {
                source: 1,
                semitones: 12,
            },
            "Transpose +12 st",
        ),
        (
            PatternKind::Transpose {
                source: 1,
                semitones: -5,
            },
            "Transpose -5 st",
        ),
        (
            PatternKind::Shift {
                source: 1,
                steps: -2,
            },
            "Shift -2",
        ),
        (
            PatternKind::Every {
                interval: 4,
                base: 1,
                alt: 2,
            },
            "Every 4",
        ),
        (
            PatternKind::Arp {
                source: 1,
                mode: ArpMode::Up,
                rate: 2,
            },
            "Arp up ×2",
        ),
        (
            PatternKind::RangeFold {
                source: 1,
                low_midi: 36,
                high_midi: 48,
            },
            "Range fold C2–C3",
        ),
        (
            PatternKind::Euclidean {
                pulses: 5,
                steps: 16,
                rotation: 0,
            },
            "Euclidean 5/16",
        ),
        (PatternKind::Reverse { source: 1 }, "Reverse"),
        (PatternKind::Stack { parts: vec![1, 2] }, "Stack"),
    ];
    for (kind, expected) in cases {
        assert_eq!(kind.summary(), expected);
    }
}

#[test]
fn nudged_moves_the_primary_parameter_in_fine_and_coarse_steps() {
    let chance = PatternKind::Chance {
        source: 1,
        probability: 0.3,
        seed: 7,
    };
    assert_eq!(
        chance.nudged(1, false),
        Some(PatternKind::Chance {
            source: 1,
            probability: 0.35,
            seed: 7,
        })
    );
    assert_eq!(
        chance.nudged(-1, true),
        Some(PatternKind::Chance {
            source: 1,
            probability: 0.15,
            seed: 7,
        })
    );
    assert_eq!(
        PatternKind::Swing {
            source: 1,
            amount: 0.18
        }
        .nudged(1, false),
        Some(PatternKind::Swing {
            source: 1,
            amount: 0.19
        })
    );
    assert_eq!(
        PatternKind::Transpose {
            source: 1,
            semitones: 0
        }
        .nudged(1, true),
        Some(PatternKind::Transpose {
            source: 1,
            semitones: 12
        })
    );
    assert_eq!(
        PatternKind::TimeScale {
            source: 1,
            num: 2,
            den: 1
        }
        .nudged(1, false),
        Some(PatternKind::TimeScale {
            source: 1,
            num: 3,
            den: 1
        })
    );
    assert_eq!(
        PatternKind::Shift {
            source: 1,
            steps: 0
        }
        .nudged(-1, true),
        Some(PatternKind::Shift {
            source: 1,
            steps: -4
        })
    );
}

#[test]
fn nudged_parameters_stop_at_the_bounds_validation_enforces() {
    let held = |kind: PatternKind, direction: i32| {
        let mut current = kind;
        for _ in 0..200 {
            current = current
                .nudged(direction, true)
                .expect("kind has a parameter");
        }
        current
    };
    assert_eq!(
        held(
            PatternKind::Swing {
                source: 1,
                amount: 0.2
            },
            1
        ),
        PatternKind::Swing {
            source: 1,
            amount: *SWING_AMOUNT.end()
        }
    );
    assert_eq!(
        held(
            PatternKind::Chance {
                source: 1,
                probability: 0.5,
                seed: 1
            },
            -1
        ),
        PatternKind::Chance {
            source: 1,
            probability: 0.0,
            seed: 1
        }
    );
    assert_eq!(
        held(
            PatternKind::Ratchet {
                source: 1,
                count: 2
            },
            1
        ),
        PatternKind::Ratchet {
            source: 1,
            count: *RATCHET_COUNT.end()
        }
    );
    assert_eq!(
        held(
            PatternKind::Every {
                interval: 4,
                base: 1,
                alt: 2
            },
            -1
        ),
        PatternKind::Every {
            interval: *EVERY_INTERVAL.start(),
            base: 1,
            alt: 2
        }
    );
    assert_eq!(
        held(
            PatternKind::Transpose {
                source: 1,
                semitones: 0
            },
            1
        ),
        PatternKind::Transpose {
            source: 1,
            semitones: *TRANSPOSE_SEMITONES.end()
        }
    );
    assert_eq!(
        held(
            PatternKind::Euclidean {
                pulses: 3,
                steps: 8,
                rotation: 0
            },
            1
        ),
        PatternKind::Euclidean {
            pulses: 8,
            steps: 8,
            rotation: 0
        }
    );
}

#[test]
fn kinds_without_a_scalar_parameter_do_not_nudge() {
    for kind in [
        PatternKind::Reverse { source: 1 },
        PatternKind::Stack { parts: vec![1, 2] },
        PatternKind::Mask {
            notes: 1,
            rhythm: 2,
        },
        PatternKind::Rhythm { steps: vec![true] },
    ] {
        assert_eq!(kind.nudged(1, false), None);
    }
}

#[test]
fn derives_from_follows_sources_to_any_depth_and_not_the_other_way() {
    let mut p = Project::empty();
    let notes = |id: Id, name: &str| Pattern {
        id,
        name: name.into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(1, 1.0)],
        },
    };
    p.patterns.push(notes(1, "Motif"));
    p.patterns.push(notes(2, "Other"));
    p.patterns.push(Pattern {
        id: 3,
        name: "Fast".into(),
        kind: PatternKind::TimeScale {
            source: 1,
            num: 2,
            den: 1,
        },
    });
    p.patterns.push(Pattern {
        id: 4,
        name: "Loose".into(),
        kind: PatternKind::Chance {
            source: 3,
            probability: 0.5,
            seed: 1,
        },
    });
    assert!(p.derives_from(3, 1));
    assert!(p.derives_from(4, 1), "two levels down");
    assert!(p.derives_from(4, 3));
    assert!(
        !p.derives_from(1, 4),
        "a source does not derive from its consumer"
    );
    assert!(!p.derives_from(4, 2));
    assert!(
        !p.derives_from(1, 1),
        "a pattern does not derive from itself"
    );
}

#[test]
fn chain_lists_the_main_inputs_from_the_source_up_to_the_pattern() {
    let mut p = Project::empty();
    let put = |p: &mut Project, id: Id, name: &str, kind: PatternKind| {
        p.patterns.push(Pattern {
            id,
            name: name.into(),
            kind,
        });
    };
    put(
        &mut p,
        1,
        "Motif",
        PatternKind::Notes {
            steps: vec![note_step(1, 1.0)],
        },
    );
    put(
        &mut p,
        2,
        "Gate",
        PatternKind::Rhythm {
            steps: vec![true, false],
        },
    );
    put(
        &mut p,
        3,
        "Masked",
        PatternKind::Mask {
            notes: 1,
            rhythm: 2,
        },
    );
    put(
        &mut p,
        4,
        "Swung",
        PatternKind::Swing {
            source: 3,
            amount: 0.2,
        },
    );
    assert_eq!(p.chain(4), [1, 3, 4], "side inputs are not on the chain");
    assert_eq!(p.chain(1), [1]);
    assert!(p.chain(99).is_empty());
}

#[test]
fn with_main_source_moves_only_the_main_input() {
    let mask = PatternKind::Mask {
        notes: 1,
        rhythm: 2,
    };
    assert_eq!(mask.main_source(), Some(1));
    assert_eq!(
        mask.with_main_source(7),
        Some(PatternKind::Mask {
            notes: 7,
            rhythm: 2
        })
    );
    let stack = PatternKind::Stack {
        parts: vec![1, 2, 3],
    };
    assert_eq!(
        stack.with_main_source(7),
        Some(PatternKind::Stack {
            parts: vec![7, 2, 3]
        })
    );
    let every = PatternKind::Every {
        interval: 4,
        base: 1,
        alt: 2,
    };
    assert_eq!(
        every
            .with_main_source(7)
            .and_then(|kind| kind.main_source()),
        Some(7)
    );
    let literal = PatternKind::Rhythm { steps: vec![true] };
    assert_eq!(literal.main_source(), None);
    assert_eq!(literal.with_main_source(7), None);
}

#[test]
fn a_fixed_note_is_never_re_pitched_by_key_harmony_transposition_or_folding() {
    use crate::music::Pitch;
    let mut p = Project::empty();
    let fixed = Step {
        active: true,
        pitch: Pitch::Midi(36),
        ..Step::default()
    };
    let melodic = Step {
        active: true,
        pitch: Pitch::degree(1),
        ..Step::default()
    };
    let put = |p: &mut Project, id: Id, name: &str, kind: PatternKind| {
        p.patterns.push(Pattern {
            id,
            name: name.into(),
            kind,
        });
    };
    put(
        &mut p,
        1,
        "Hits",
        PatternKind::Notes {
            steps: vec![fixed.clone(), melodic.clone()],
        },
    );
    put(
        &mut p,
        2,
        "Line",
        PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 2,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 4.0,
            }],
        },
    );
    put(
        &mut p,
        3,
        "Followed",
        PatternKind::AddDegrees {
            notes: 1,
            values: 2,
        },
    );
    put(
        &mut p,
        4,
        "Up",
        PatternKind::Transpose {
            source: 1,
            semitones: 7,
        },
    );
    put(
        &mut p,
        5,
        "Folded",
        PatternKind::RangeFold {
            source: 1,
            low_midi: 72,
            high_midi: 84,
        },
    );
    let heard = |p: &Project, pattern: Id, step: i64| {
        let events = crate::evaluate::evaluate_notes_at(p, pattern, step).unwrap();
        p.midi_of(events[0].step.pitch)
    };
    let melodic_before = heard(&p, 1, 1);
    for transform in [3, 4, 5] {
        assert_eq!(
            heard(&p, transform, 0),
            36,
            "pattern {transform} left the hit alone"
        );
        assert_ne!(
            heard(&p, transform, 1),
            melodic_before,
            "pattern {transform} moved the degree note"
        );
    }

    // A part's transpose moves degree notes and leaves fixed notes where they were written.
    let mut part = Part::new(9, "Kit", 1, 1);
    part.transpose = 12;
    let (mut hit, mut note) = (fixed.clone(), melodic.clone());
    p.interpret(&p.definition_context(), &part, &mut hit);
    p.interpret(&p.definition_context(), &part, &mut note);
    assert_eq!(hit.pitch, Pitch::Midi(36));
    assert_eq!(p.midi_of(note.pitch), melodic_before + 12);

    // Changing the key moves the melody and not the hit.
    p.root_midi += 2;
    assert_eq!(heard(&p, 1, 0), 36);
    assert_eq!(heard(&p, 1, 1), melodic_before + 2);
}

#[test]
fn a_note_is_written_with_a_degree_or_a_midi_note_and_never_both() {
    use crate::music::Pitch;
    let degree: Step = serde_json::from_str(
        r#"{"active":true,"degree":3,"accidental":-1,"velocity":0.8,"gate":0.75,
            "condition":{"turn":1,"every":1}}"#,
    )
    .unwrap();
    assert_eq!(
        degree.pitch,
        Pitch::Degree {
            degree: 3,
            accidental: -1
        }
    );
    let natural: Step = serde_json::from_str(
        r#"{"active":true,"degree":3,"velocity":0.8,"gate":0.75,"condition":{"turn":1,"every":1}}"#,
    )
    .unwrap();
    assert_eq!(
        natural.pitch,
        Pitch::degree(3),
        "the accidental may be left out"
    );

    let fixed: Step = serde_json::from_str(
        r#"{"active":true,"midi":36,"velocity":0.9,"gate":0.5,"condition":{"turn":1,"every":1},
            "chord":[{"midi":42,"velocity":0.7,"gate":0.5}]}"#,
    )
    .unwrap();
    assert_eq!(fixed.pitch, Pitch::Midi(36));
    assert_eq!(fixed.chord[0].pitch, Pitch::Midi(42));
    let written = serde_json::to_value(&fixed).unwrap();
    assert_eq!(written["midi"], 36);
    assert!(written.get("degree").is_none() && written.get("accidental").is_none());
    assert_eq!(serde_json::from_value::<Step>(written).unwrap(), fixed);
    assert_eq!(
        serde_json::from_value::<Step>(serde_json::to_value(&degree).unwrap()).unwrap(),
        degree
    );

    let both = serde_json::from_str::<Step>(
        r#"{"active":true,"degree":1,"midi":36,"velocity":0.8,"gate":0.75,
            "condition":{"turn":1,"every":1}}"#,
    )
    .unwrap_err();
    assert!(both.to_string().contains("not both"), "{both}");
    let neither = serde_json::from_str::<Step>(
        r#"{"active":true,"velocity":0.8,"gate":0.75,"condition":{"turn":1,"every":1}}"#,
    )
    .unwrap_err();
    assert!(
        neither.to_string().contains("needs a `degree`"),
        "{neither}"
    );
    let unknown = serde_json::from_str::<Step>(
        r#"{"active":true,"degree":1,"pitch":1,"velocity":0.8,"gate":0.75,
            "condition":{"turn":1,"every":1}}"#,
    );
    assert!(unknown.is_err(), "unknown fields are still refused");
}

/// Two bars of a first-degree note on every step, placed on one lane of a default synth.
fn one_lane_song(steps: Vec<Step>) -> Project {
    let mut p = Project::empty();
    p.bars = 2;
    p.mixer.channels.push(crate::mixer::Channel::new(
        10,
        crate::mixer::ChannelKind::Audio,
        "Voice",
    ));
    p.instruments.push(InstrumentInstance {
        id: 11,
        name: "Voice".into(),
        rack: crate::rack::RackPatch::default_synth(),
        channel: 10,
    });
    p.patterns.push(Pattern {
        id: 1,
        name: "Line".into(),
        kind: PatternKind::Notes { steps },
    });
    p.parts.push(Part::new(20, "Line", 1, 11));
    let mut lane = Lane::new(30, "Line");
    lane.placements.push(Placement::new(31, 20, 0, 32));
    p.lanes.push(lane);
    p
}

fn sounding(score: &crate::score::ScoreWindow, step: u64) -> Vec<(f32, u8)> {
    score
        .step_events(step)
        .iter()
        .map(|event| (event.offset, event.midi))
        .collect()
}

#[test]
fn the_song_harmony_moves_degree_notes_where_they_enter_a_chain() {
    use crate::music::Pitch;
    let mut p = one_lane_song(vec![
        note_step(1, 0.5),
        Step {
            active: true,
            pitch: Pitch::Midi(36),
            ..Step::default()
        },
    ]);
    p.patterns.push(Pattern {
        id: 2,
        name: "Harmony".into(),
        kind: PatternKind::Values {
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
    });
    let plain = p.compile().unwrap();
    let tonic = p.midi_of(Pitch::degree(1));
    let fourth = p.midi_of(Pitch::degree(4));
    assert_eq!(sounding(&plain, 0), [(0.0, tonic)]);
    assert_eq!(sounding(&plain, 16), [(0.0, tonic)]);

    p.apply(Edit::SetHarmony { pattern: Some(2) }).unwrap();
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

    // The pattern on its own is unchanged: the harmony is context, not part of the notes.
    assert_eq!(
        crate::evaluate::evaluate_notes_at(&p, 1, 16).unwrap()[0]
            .step
            .pitch,
        Pitch::degree(1)
    );

    // A transform after the source sees harmonised notes: folding into one octave above
    // the fourth keeps the fourth and would have moved the tonic.
    p.patterns.push(Pattern {
        id: 3,
        name: "Folded".into(),
        kind: PatternKind::RangeFold {
            source: 1,
            low_midi: fourth,
            high_midi: fourth + 11,
        },
    });
    p.parts[0].pattern = 3;
    assert_eq!(sounding(&p.compile().unwrap(), 16), [(0.0, fourth)]);
    assert_eq!(sounding(&p.compile().unwrap(), 0), [(0.0, tonic + 12)]);
    p.parts[0].pattern = 1;

    // A chain that follows a harmony of its own does not also take the song's.
    p.patterns.push(Pattern {
        id: 4,
        name: "Own".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 1.0,
            }],
        },
    });
    p.patterns.push(Pattern {
        id: 5,
        name: "Follows own".into(),
        kind: PatternKind::AddDegrees {
            notes: 1,
            values: 4,
        },
    });
    assert!(!p.inheritance(5).harmony && p.inheritance(1).harmony);
    p.parts[0].pattern = 5;
    let own = p.compile().unwrap();
    assert_eq!(sounding(&own, 16), [(0.0, p.midi_of(Pitch::degree(2)))]);
    p.parts[0].pattern = 1;

    // A placement exception is a written note too, and follows the harmony.
    p.lanes[0].placements[0].exceptions.push(Exception {
        step: 18,
        value: note_step(2, 0.5),
    });
    assert_eq!(
        sounding(&p.compile().unwrap(), 18),
        [(0.0, p.midi_of(Pitch::degree(5)))]
    );

    // The harmony has to be a degree curve that exists.
    assert!(p
        .clone()
        .apply(Edit::SetHarmony { pattern: Some(1) })
        .is_err());
    assert!(p
        .clone()
        .apply(Edit::SetHarmony { pattern: Some(99) })
        .is_err());
    assert!(p.clone().apply(Edit::RemovePattern { id: 2 }).is_err());
    p.apply(Edit::SetHarmony { pattern: None }).unwrap();
    assert_eq!(sounding(&p.compile().unwrap(), 16), [(0.0, tonic)]);
}

#[test]
fn the_song_feel_delays_odd_sixteenths_and_carries_late_hits_to_the_next_step() {
    let mut p = one_lane_song(vec![note_step(1, 0.2)]);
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
    p.patterns.push(Pattern {
        id: 2,
        name: "Rolled".into(),
        kind: PatternKind::Ratchet {
            source: 1,
            count: 4,
        },
    });
    p.parts[0].pattern = 2;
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
    p.patterns.push(Pattern {
        id: 3,
        name: "Own swing".into(),
        kind: PatternKind::Swing {
            source: 1,
            amount: 0.1,
        },
    });
    assert!(!p.inheritance(3).feel && p.inheritance(2).feel);
    p.parts[0].pattern = 3;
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
    let mut p = one_lane_song(vec![note_step(1, 0.2)]);
    p.patterns.push(Pattern {
        id: 2,
        name: "Harmony".into(),
        kind: PatternKind::Values {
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
    });
    p.apply(Edit::SetHarmony { pattern: Some(2) }).unwrap();
    p.apply(Edit::SetFeel { amount: Some(0.2) }).unwrap();
    let song = p.compile().unwrap();
    let flags = LiveFlags::default();
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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

    // A launched part reads the harmony and the swing grid by time, like the arrangement.
    p.lanes[0].placements.clear();
    p.lanes[0].parts.push(LanePart::new(20));
    let launched = [Override {
        lane: 30,
        part: LanePart::new(20),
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
    // `AddDegrees` and `Swing` wired into its chain.
    let line = vec![
        note_step(1, 0.4),
        note_step(3, 0.4),
        Step::default(),
        note_step(5, 0.4),
        note_step(2, 0.4),
    ];
    let harmony = Pattern {
        id: 2,
        name: "Harmony".into(),
        kind: PatternKind::Values {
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
    };

    let mut by_context = one_lane_song(line.clone());
    by_context.patterns.push(harmony.clone());
    by_context.harmony = Some(2);
    by_context.feel = Some(0.18);
    by_context.validate().unwrap();

    let mut by_chain = one_lane_song(line);
    by_chain.patterns.push(harmony);
    by_chain.patterns.push(Pattern {
        id: 3,
        name: "Followed".into(),
        kind: PatternKind::AddDegrees {
            notes: 1,
            values: 2,
        },
    });
    by_chain.patterns.push(Pattern {
        id: 4,
        name: "Swung".into(),
        kind: PatternKind::Swing {
            source: 3,
            amount: 0.18,
        },
    });
    by_chain.parts[0].pattern = 4;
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
    let mut p = one_lane_song(vec![note_step(1, 0.4), note_step(3, 0.4)]);
    let curve = |id: Id, name: &str, points: &[(u32, f32)]| Pattern {
        id,
        name: name.into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: points
                .iter()
                .map(|&(step, value)| ValuePoint { step, value })
                .collect(),
        },
    };
    p.patterns.push(curve(2, "Song harmony", &[(0, 1.0)]));
    p.patterns
        .push(curve(3, "Chorus harmony", &[(0, 0.0), (8, 4.0)]));
    p.harmony = Some(2);
    let song_root = p.root_midi;
    let major = vec![0, 2, 4, 5, 7, 9, 11];

    // Bar 2 is a chorus a fourth up, in major, with a harmony of its own.
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.key = Some(Key {
        root_midi: song_root + 5,
        scale: major.clone(),
    });
    chorus.harmony = Some(3);
    p.apply(Edit::PutSection { section: chorus }).unwrap();
    let place = |id: Id, start_step: u32| Edit::PutInstance {
        instance: SectionInstance {
            id,
            section: 40,
            start_step,
            overrides: Vec::new(),
        },
    };
    p.apply(place(1, 16)).unwrap();

    let score = p.compile().unwrap();
    let in_song = |degree: i16| crate::music::pitch_midi(song_root, &p.scale, degree, 0, 0);
    let in_chorus = |degree: i16| crate::music::pitch_midi(song_root + 5, &major, degree, 0, 0);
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
    p.patterns.push(Pattern {
        id: 4,
        name: "Up a third".into(),
        kind: PatternKind::Transpose {
            source: 1,
            semitones: 4,
        },
    });
    p.parts[0].pattern = 4;
    let transposed = p.compile().unwrap();
    assert_eq!(sounding(&transposed, 16), [(0.0, in_chorus(1) + 4)]);
    p.parts[0].pattern = 1;

    // The pattern on its own is still in the song key with no harmony.
    assert_eq!(
        p.midi_of(
            crate::evaluate::evaluate_notes_at(&p, 1, 16).unwrap()[0]
                .step
                .pitch
        ),
        in_song(1)
    );

    // Placed again, the chorus brings its key, and its harmony starts over there.
    p.bars = 4;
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
            instance: SectionInstance {
                id: 3,
                section: 99,
                start_step: 0,
                overrides: Vec::new(),
            },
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
    bad.harmony = Some(1);
    assert!(p.clone().apply(Edit::PutSection { section: bad }).is_err());
    let mut bad = Section::new(43, "Bad", 16);
    bad.key = Some(Key {
        root_midi: 60,
        scale: vec![0, 5, 3],
    });
    assert!(p.clone().apply(Edit::PutSection { section: bad }).is_err());
}

#[test]
fn the_live_window_hears_section_context_like_the_song() {
    let mut p = one_lane_song(vec![note_step(1, 0.4), note_step(3, 0.4)]);
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.key = Some(Key {
        root_midi: p.root_midi + 5,
        scale: vec![0, 2, 4, 5, 7, 9, 11],
    });
    p.apply(Edit::PutSection { section: chorus }).unwrap();
    p.apply(Edit::PutInstance {
        instance: SectionInstance {
            id: 1,
            section: 40,
            start_step: 16,
            overrides: Vec::new(),
        },
    })
    .unwrap();
    let song = p.compile().unwrap();
    let flags = LiveFlags::default();
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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
fn reader_counts_agree_with_consumers_for_every_pattern() {
    let mut p = Project::demo();
    p.harmony = p
        .patterns
        .iter()
        .find(|pattern| {
            p.pattern_type(pattern.id).ok() == Some(PatternType::Values(ValueUnit::Degrees))
        })
        .map(|pattern| pattern.id);
    let counts = p.reader_counts();
    for pattern in &p.patterns {
        assert_eq!(
            counts.get(&pattern.id).copied().unwrap_or(0),
            p.consumers(pattern.id).len(),
            "{}",
            pattern.name
        );
    }
    assert!(counts.values().any(|&readers| readers > 1));
}

#[test]
fn part_notes_at_is_what_the_compiler_writes_for_the_step() {
    let mut p = one_lane_song(vec![
        note_step(1, 0.4),
        Step {
            chord: vec![ChordTone {
                pitch: crate::music::Pitch::degree(5),
                velocity: 0.6,
                gate: 0.3,
            }],
            ..note_step(3, 0.4)
        },
    ]);
    p.patterns.push(Pattern {
        id: 2,
        name: "Harmony".into(),
        kind: PatternKind::Values {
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
    });
    p.patterns.push(Pattern {
        id: 3,
        name: "Rolled".into(),
        kind: PatternKind::Ratchet {
            source: 1,
            count: 4,
        },
    });
    p.parts[0].pattern = 3;
    p.parts[0].transpose = 12;
    p.parts[0].velocity_scale = 0.5;
    p.harmony = Some(2);
    p.feel = Some(0.3);
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.key = Some(Key {
        root_midi: p.root_midi + 5,
        scale: vec![0, 2, 4, 5, 7, 9, 11],
    });
    p.sections.push(chorus);
    p.instances.push(SectionInstance {
        id: 1,
        section: 40,
        start_step: 16,
        overrides: Vec::new(),
    });
    p.validate().unwrap();

    let score = p.compile().unwrap();
    let part = p.parts[0].clone();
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
            .part_notes_at(
                &part,
                step,
                step as i64,
                step.checked_sub(1).map(|s| s as i64),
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

/// The values compiled for the demo's driven channel gain, one per step of the window.
fn demo_gain_curve(score: &crate::score::ScoreWindow) -> Vec<f32> {
    use crate::mixer::{ChannelRef, MixerParamTarget};
    score
        .mixer
        .automations
        .iter()
        .find(|a| {
            matches!(
                a.target,
                MixerParamTarget::ChannelGainScale {
                    channel: ChannelRef::Channel(4)
                }
            )
        })
        .expect("the demo drives channel 4's gain")
        .points
        .iter()
        .map(|point| point.value)
        .collect()
}

#[test]
fn a_live_value_is_heard_in_place_of_the_curve_until_it_is_released() {
    use crate::live::Performance;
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

    // A live value goes with the modulation it rides.
    live.set_live_value(target, Some(0.5), "ride".into());
    let mut undriven = p.clone();
    undriven.modulations.clear();
    live.update_heard_project(&undriven, &flags);
    assert_eq!(live.live_value(target), None);
}

#[test]
fn a_take_replays_live_values_on_the_steps_they_were_set_and_released() {
    use crate::live::Performance;
    use crate::take::{Take, TakeChange, TakeJournal};
    let p = Project::demo();
    let target = p.modulations[0].target;
    let flags = LiveFlags::default();
    let driven = demo_gain_curve(&Performance::new(&p).compile(&p, &flags, None).unwrap());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ridden.take.jsonl");
    let mut journal = TakeJournal::open(Some(path.clone()), &p, &flags, &[], 0, None).unwrap();
    let mut live = Performance::new(&p);
    live.next_step = 16;
    journal.record(&[live.set_live_value(target, Some(0.4), "ride".into())]);
    live.next_step = 32;
    journal.record(&[live.set_live_value(target, None, "release".into())]);
    journal.seal(64).unwrap().unwrap();

    let take = Take::load(&path).unwrap();
    assert_eq!(
        take.events[0].change,
        TakeChange::LiveValue {
            target,
            value: Some(0.4)
        }
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"op\":\"live_value\""), "{text}");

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
/// part (degrees 5, 6, 7) and a 16-step `Chorus` that plays the riff from its step 4 for
/// 8 steps, placed at steps 16 and 41.
fn song_with_a_chorus_that_plays_a_riff(phase: PhaseMode) -> Project {
    let mut p = one_lane_song(vec![note_step(1, 0.4), note_step(3, 0.4)]);
    p.bars = 4;
    p.lanes[0].placements[0].length_steps = 64;
    p.patterns.push(Pattern {
        id: 2,
        name: "Riff".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(5, 0.4), note_step(6, 0.4), note_step(7, 0.4)],
        },
    });
    p.parts.push(Part::new(21, "Riff", 2, 11));
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.items.push(Item::Play {
        lane: 30,
        placement: Placement {
            id: 50,
            part: 21,
            start_step: 4,
            length_steps: 8,
            phase,
            offset_steps: 0,
            exceptions: Vec::new(),
        },
    });
    p.sections.push(chorus);
    for (id, start_step) in [(1, 16), (2, 41)] {
        p.instances.push(SectionInstance {
            id,
            section: 40,
            start_step,
            overrides: Vec::new(),
        });
    }
    p.validate().unwrap();
    p
}

fn midi_at(p: &Project, score: &crate::score::ScoreWindow, step: u64) -> u8 {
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
    // section's clock, and so plays what the pattern has two steps on.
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
        crate::music::pitch_midi(p.root_midi, &p.scale, 5, 0, 0),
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
            value: Some(note_step(2, 0.4)),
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
    let degree = |d: i16| crate::music::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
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

    // Each event says which placement made it: the item's inside, the song's outside.
    let origin_at = |step: u32| {
        score
            .provenance
            .iter()
            .find(|origin| origin.song_step == step)
            .map(|origin| (origin.placement, origin.part))
    };
    assert_eq!(origin_at(20), Some((50, 21)));
    assert_eq!(origin_at(45), Some((50, 21)));
    assert_eq!(origin_at(17), Some((31, 20)));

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
fn an_item_reads_its_pattern_on_the_clock_its_phase_names() {
    let degree = |p: &Project, d: i16| crate::music::pitch_midi(p.root_midi, &p.scale, d, 0, 0);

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
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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
    p.instances.push(SectionInstance {
        id: 2,
        section: 40,
        start_step: 40,
        overrides: Vec::new(),
    });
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
    assert!(with(&|item| item.as_play_mut().unwrap().part = 99).is_err());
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
    // Whatever removes the riff has the item to remove with it.
    assert_eq!(p.placements_playing(|part| part == 21), [50]);
    assert_eq!(p.placements_playing(|part| part == 20), [31]);
    assert!(p.part_in_use(21));
    assert!(p.lane_plays(&p.lanes[0], 11));
    assert!(p.max_id() >= 50);

    // Removing the item by its ID, or the lane it plays on, takes it out of the section.
    let mut removed = p.clone();
    removed.apply(Edit::RemovePlacement { id: 50 }).unwrap();
    assert!(removed.sections[0].items.is_empty());
    assert!(!removed.part_in_use(21));
    let mut laneless = p.clone();
    laneless.apply(Edit::RemoveLane { id: 30 }).unwrap();
    assert!(laneless.sections[0].items.is_empty());
}

#[test]
fn an_instance_override_plays_in_that_instance_only_over_its_section_and_the_song() {
    let mut p = song_with_a_chorus_that_plays_a_riff(PhaseMode::Section);
    // A third pattern for the second chorus alone: one held degree.
    p.patterns.push(Pattern {
        id: 3,
        name: "Answer".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(9, 0.4)],
        },
    });
    p.parts.push(Part::new(22, "Answer", 3, 11));
    // In the chorus at step 41: steps 6..10 of the instance, which lies over the middle
    // of the riff (4..12).
    p.instances[1].overrides.push(Item::Play {
        lane: 30,
        placement: Placement {
            id: 70,
            part: 22,
            start_step: 6,
            length_steps: 4,
            phase: PhaseMode::Section,
            offset_steps: 0,
            exceptions: Vec::new(),
        },
    });
    p.validate().unwrap();
    let score = p.compile().unwrap();
    let degree = |d: i16| crate::music::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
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
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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

    // The file keeps items and overrides, and writes neither field when it is empty.
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), p);
    let first = serde_json::to_value(&p.instances[0]).unwrap();
    assert!(first.get("overrides").is_none(), "{first}");
    let ov = &serde_json::to_value(&p.instances[1]).unwrap()["overrides"][0];
    assert_eq!(ov["kind"], "play");
    assert_eq!(ov["placement"]["part"], 22);

    // An override is checked like an item, is found by its ID, and goes with its lane,
    // its part and its instance.
    assert!(p.part_in_use(22));
    assert_eq!(p.placements_playing(|part| part == 22), [70]);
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
    assert!(!unplaced.part_in_use(22));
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
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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
    let playback = crate::playback::pattern_playback(
        &p,
        &flags,
        crate::playback::PlaybackRequest {
            pattern: 1,
            scope: crate::playback::PlaybackScope::Definition,
            preferred_placement: None,
            clock: crate::playback::PlaybackClock::Song { step: 22.0 },
        },
    )
    .unwrap();
    assert!(playback.markers.is_empty());

    let arr_view = crate::arrangement_view::arrangement_notes(
        &p,
        &score,
        &flags,
        crate::arrangement_view::ArrangementRequest {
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

    // Serde round-trip preserves Silence tag.
    let json = serde_json::to_string(&inst_silence).unwrap();
    assert_eq!(
        serde_json::from_str::<Project>(&json).unwrap(),
        inst_silence
    );
    let ov = &serde_json::to_value(&inst_silence.instances[1]).unwrap()["overrides"][0];
    assert_eq!(ov["kind"], "silence");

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
    // Pattern 1 (4 steps): degrees 1, 2, 3, 4 — makes local_step / clock bugs immediately visible.
    let mut p = one_lane_song((1..=4).map(|d| note_step(d, 0.4)).collect());
    p.bars = 4; // 64 steps
    p.lanes[0].placements.clear();
    // Pattern 2 (1 step): held degree 7 ("Tail").
    p.patterns.push(Pattern {
        id: 2,
        name: "Tail".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(7, 0.4)],
        },
    });
    // Pattern 3 (1 step): held degree 9 ("InstOv").
    p.patterns.push(Pattern {
        id: 3,
        name: "InstOv".into(),
        kind: PatternKind::Notes {
            steps: vec![note_step(9, 0.4)],
        },
    });
    p.parts.push(Part::new(21, "Tail", 2, 11));
    p.parts.push(Part::new(22, "InstOv", 3, 11));

    // Section A (length 16):
    // - Pickup at -2..4 (length 6) in Restart phase:
    //   - On instance 1 at step 0: spans -2..4, clipped to 0..4 with local_step 2..6!
    //   - On instance 2 at step 16: spans 14..20, colliding with instance 1's tail 12..22!
    // - Tail at 12..22 (length 10):
    //   - On instance 1 at step 0: spans 12..22 (overhangs nominal end 16 by 6).
    //   - On instance 2 at step 16: spans 28..38.
    // - Completely-before-song pickup at -8..-4 (length 4):
    //   - On instance 1 at step 0: spans -8..-4 (skipped cleanly).
    //   - On instance 2 at step 16: spans 8..12.
    let mut verse = Section::new(40, "Verse", 16);
    verse.items = vec![
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 50,
                part: 20,
                start_step: -2,
                length_steps: 6,
                phase: PhaseMode::Restart,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 51,
                part: 21,
                start_step: 12,
                length_steps: 10,
                phase: PhaseMode::Restart,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 52,
                part: 20,
                start_step: -8,
                length_steps: 4,
                phase: PhaseMode::Restart,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
    ];
    p.sections.push(verse);

    // Section B (length 16) at step 48 (nominal end == 64):
    // - Tail at 14..24 (song 62..72, clipped to 62..64).
    // - Completely past-end item at 24..28 (song 72..76, skipped cleanly).
    let mut outro = Section::new(41, "Outro", 16);
    outro.items = vec![
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 53,
                part: 21,
                start_step: 14,
                length_steps: 10,
                phase: PhaseMode::Restart,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 54,
                part: 20,
                start_step: 24,
                length_steps: 4,
                phase: PhaseMode::Restart,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
    ];
    p.sections.push(outro);

    p.instances = vec![
        SectionInstance {
            id: 1,
            section: 40,
            start_step: 0,
            overrides: Vec::new(),
        },
        SectionInstance {
            id: 2,
            section: 40,
            start_step: 16,
            overrides: Vec::new(),
        },
        SectionInstance {
            id: 3,
            section: 41,
            start_step: 48,
            overrides: Vec::new(),
        },
    ];
    p.validate().unwrap();

    let degree = |d: i16| crate::music::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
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
            // Inst 1's tail 12..22 yields 14..20 to Inst 2's pickup (later instance wins!)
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
    // At song step 0..4, clipped pickup (-2..4) has local_step = song_step - (-2) = 2, 3, 4, 5 -> degrees 3, 4, 1, 2!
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
    with_inst_override.instances[0].overrides.push(Item::Play {
        lane: 30,
        placement: Placement {
            id: 60,
            part: 22,
            start_step: 12,
            length_steps: 4,
            phase: PhaseMode::Restart,
            offset_steps: 0,
            exceptions: Vec::new(),
        },
    });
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
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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
    let mut p = one_lane_song(vec![note_step(1, 0.4)]);
    p.bars = 4; // 64 steps
    p.root_midi = 60; // C major
    p.lanes[0].placements.clear();

    // Second instrument & lane playing on the Song sheet across the whole song.
    p.mixer.channels.push(crate::mixer::Channel::new(
        12,
        crate::mixer::ChannelKind::Audio,
        "Pad",
    ));
    p.instruments.push(InstrumentInstance {
        id: 13,
        name: "Pad".into(),
        rack: crate::rack::RackPatch::default_synth(),
        channel: 12,
    });
    p.parts.push(Part::new(21, "PadPart", 1, 13));
    let mut pad_lane = Lane::new(32, "Pad");
    pad_lane.placements.push(Placement::new(33, 21, 0, 64));
    p.lanes.push(pad_lane);

    // Pattern 2: section harmony (period 16): step 0..8 -> +2 deg, step 8..16 -> +5 deg.
    p.patterns.push(Pattern {
        id: 2,
        name: "SecHarm".into(),
        kind: PatternKind::Values {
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
    });
    // Pattern 3: song harmony (period 16): 0 deg everywhere.
    p.patterns.push(Pattern {
        id: 3,
        name: "SongHarm".into(),
        kind: PatternKind::Values {
            period: 16,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    });
    p.harmony = Some(3);

    // Chorus at step 16..32 in D major (root 62) with SecHarm (+2 on 0..8, +5 on 8..16).
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.key = Some(Key {
        root_midi: 62,
        scale: p.scale.clone(),
    });
    chorus.harmony = Some(2);
    chorus.items = vec![
        // Pickup: song steps 12..20
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 50,
                part: 20,
                start_step: -4,
                length_steps: 8,
                phase: PhaseMode::Section,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
        // Tail: song steps 28..36
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 51,
                part: 20,
                start_step: 12,
                length_steps: 8,
                phase: PhaseMode::Section,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        },
    ];
    p.sections.push(chorus);
    p.instances.push(SectionInstance {
        id: 1,
        section: 40,
        start_step: 16,
        overrides: Vec::new(),
    });
    p.validate().unwrap();

    let song_deg = |d: i16| crate::music::pitch_midi(60, &p.scale, d, 0, 0);
    let chorus_deg = |d: i16| crate::music::pitch_midi(62, &p.scale, d, 0, 0);
    let score = p.compile().unwrap();
    let midi_for = |inst_idx: u8, step: u64| -> u8 {
        score
            .step_events(step)
            .iter()
            .find(|e| e.inst_idx == inst_idx)
            .map(|e| e.midi)
            .unwrap()
    };

    // Pickup steps 12..16: Lead is owned by Chorus, so it uses Chorus's key (62) and
    // clamps section harmony clock (step - 16).max(0) == 0 -> degree 1 + 2 = 3 (NOT 1 + 5 from wrap!).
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
    // while Song-sheet Pad returns to Song context (C major, degree 1).
    for step in 28..32u64 {
        assert_eq!(midi_for(0, step), chorus_deg(6));
    }
    for step in 32..36u64 {
        assert_eq!(midi_for(0, step), chorus_deg(3), "tail harmony at {step}");
        assert_eq!(midi_for(1, step), song_deg(1), "song pad resumes at {step}");
    }

    // Live window agrees step-for-step with offline compile.
    let flags = LiveFlags::default();
    let timeline = crate::timeline::Segment::new(0, 0, None, EndRule::Loop);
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
    // 5-step Notes pattern: degrees 1, 2, 3, 4, 5.
    let mut p = one_lane_song((1..=5).map(|d| note_step(d, 0.4)).collect());
    p.bars = 2; // 32 steps
    p.lanes[0].placements.clear();

    // Derived NotesFromValues: 4-step Rhythm (all active) + 3-step Values (offsets 1, 3, 5 -> degrees 2, 4, 6).
    p.patterns.push(Pattern {
        id: 2,
        name: "Rhy".into(),
        kind: PatternKind::Rhythm {
            steps: vec![true; 4],
        },
    });
    p.patterns.push(Pattern {
        id: 3,
        name: "Vals".into(),
        kind: PatternKind::Values {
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
    });
    p.patterns.push(Pattern {
        id: 4,
        name: "Comb".into(),
        kind: PatternKind::NotesFromValues {
            rhythm: 2,
            values: 3,
            degree_offset: 0,
            velocity: 0.8,
            gate: 0.4,
        },
    });
    p.parts.push(Part::new(21, "Comb", 4, 11));
    p.lanes.push(Lane::new(31, "B"));

    // Section at step 16 with pickup start_step = -3 and negative offset_steps = -2
    // -> section clock at song step `s` is `(s - 16) + (-2) = s - 18`.
    // For s = 13..20, clock = -5, -4, -3, -2, -1, 0, 1!
    let mut sec = Section::new(40, "Sec", 16);
    sec.items = vec![
        Item::Play {
            lane: 30,
            placement: Placement {
                id: 50,
                part: 20,
                start_step: -3,
                length_steps: 7,
                phase: PhaseMode::Section,
                offset_steps: -2,
                exceptions: Vec::new(),
            },
        },
        Item::Play {
            lane: 31,
            placement: Placement {
                id: 51,
                part: 21,
                start_step: -3,
                length_steps: 7,
                phase: PhaseMode::Section,
                offset_steps: -2,
                exceptions: Vec::new(),
            },
        },
    ];
    p.sections.push(sec);
    p.instances.push(SectionInstance {
        id: 1,
        section: 40,
        start_step: 16,
        overrides: Vec::new(),
    });
    p.validate().unwrap();
    let score = p.compile().unwrap();
    let deg = |d: i16| crate::music::pitch_midi(p.root_midi, &p.scale, d, 0, 0);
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
    p.root_midi = 60; // C major
    p.patterns.push(Pattern {
        id: 1,
        name: "Lead".into(),
        kind: PatternKind::Notes {
            steps: vec![
                Step {
                    active: true,
                    pitch: music::Pitch::degree(1),
                    velocity: 0.9,
                    gate: 1.5,
                    ..Step::default()
                },
                Step::default(),
                Step {
                    active: true,
                    pitch: music::Pitch::Midi(67), // G4 = degree 5 -> 0-based offset 4
                    velocity: 0.65,
                    gate: 0.5,
                    ..Step::default()
                },
                Step {
                    active: true,
                    pitch: music::Pitch::degree(3), // 0-based offset 2
                    velocity: 0.8,
                    gate: 1.0,
                    ..Step::default()
                },
            ],
        },
    });
    p.patterns.push(Pattern {
        id: 5,
        name: "Lift".into(),
        kind: PatternKind::Values {
            period: 4,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 2.0,
            }],
        },
    });
    p.patterns.push(Pattern {
        id: 2,
        name: "Lifted".into(),
        kind: PatternKind::AddDegrees {
            notes: 1,
            values: 5,
        },
    });
    p.patterns.push(Pattern {
        id: 3,
        name: "Rests".into(),
        kind: PatternKind::Notes {
            steps: vec![Step::default(); 4],
        },
    });
    p.patterns.push(Pattern {
        id: 4,
        name: "Pulse".into(),
        kind: PatternKind::Rhythm { steps: vec![true] },
    });
    p.validate().unwrap();

    // Literal Notes -> Rhythm preserves exact active/rest steps.
    let rhy = p.extract_rhythm(1, 10, "LeadRhy".into()).unwrap();
    let PatternKind::Rhythm { steps } = &rhy.kind else {
        panic!("expected Rhythm");
    };
    assert_eq!(steps, &[true, false, true, true]);

    // Literal Notes -> Contour preserves step positions and 0-based degree offsets (including MIDI->degree).
    let contour = p.extract_contour(1, 11, "LeadContour".into()).unwrap();
    let PatternKind::Values {
        period,
        unit,
        mode,
        points,
    } = &contour.kind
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

    // Derived Notes (AddDegrees +2): degree 1 -> offset 2, fixed MIDI G4 stays offset 4,
    // degree 3 -> offset 4 (collapsed with step 2 as consecutive identical hold value).
    let derived_contour = p.extract_contour(2, 12, "DerivedContour".into()).unwrap();
    let PatternKind::Values { points, .. } = &derived_contour.kind else {
        panic!("expected Values");
    };
    assert_eq!(
        points
            .iter()
            .map(|pt| (pt.step, pt.value.round() as i32))
            .collect::<Vec<_>>(),
        [(0, 2), (2, 4)]
    );

    // All-rests pattern extracts a valid Rhythm and a valid single-anchor Values contour,
    // and recombining LeadRhy + LeadContour via NotesFromValues validates and round-trips pitches.
    let rest_rhy = p.extract_rhythm(3, 13, "RestRhy".into()).unwrap();
    let rest_contour = p.extract_contour(3, 14, "RestContour".into()).unwrap();
    p.patterns.push(rhy);
    p.patterns.push(contour);
    p.patterns.push(Pattern {
        id: 15,
        name: "Rebuilt".into(),
        kind: PatternKind::NotesFromValues {
            rhythm: 10,
            values: 11,
            degree_offset: 0,
            velocity: 0.8,
            gate: 0.75,
        },
    });
    p.patterns.push(rest_rhy);
    p.patterns.push(rest_contour);
    p.validate().unwrap();

    // Non-Notes patterns are rejected cleanly.
    assert!(p.extract_rhythm(4, 20, "Bad".into()).is_err());
    assert!(p.extract_contour(4, 21, "Bad".into()).is_err());
}
