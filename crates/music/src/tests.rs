use crate::chord::*;
use crate::event::*;
use crate::pitch::*;
use crate::scale::*;
use crate::time::*;

#[test]
fn named_scales_spot_covers_all_thirteen_scales_and_cycles_cleanly() {
    assert_eq!(NAMED_SCALES.len(), 13);
    for spec in NAMED_SCALES {
        assert_eq!(spec.intervals[0], 0);
        assert!(spec.intervals.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(scale_name(spec.intervals), spec.id);
        assert_eq!(scale_label(spec.intervals), spec.label);
        assert_eq!(named_scale(spec.id).as_deref(), Some(spec.intervals));
        assert_eq!(named_scale(spec.label).as_deref(), Some(spec.intervals));
        for alias in spec.aliases {
            assert_eq!(named_scale(alias).as_deref(), Some(spec.intervals));
        }
    }
    let first = NAMED_SCALES[0].intervals;
    let last = NAMED_SCALES.last().unwrap().intervals;
    assert_eq!(cycle_scale(first, -1).intervals, last);
    assert_eq!(cycle_scale(last, 1).intervals, first);
    assert_eq!(cycle_scale(&[0, 1, 5], 1).intervals, first);
}

#[test]
fn note_event_builders_and_validation_enforce_bounds() {
    let plain = NoteEvent::degree(4, 3);
    assert!(plain.validate().is_ok());

    let midi = NoteEvent::midi(2, 36);
    assert!(midi.validate().is_ok());

    let rich = NoteEvent::note(
        7,
        Pitch::Degree {
            degree: 5,
            accidental: -1,
        },
    )
    .with_offset(0.5)
    .unwrap()
    .with_velocity(Velocity::new(0.95).unwrap())
    .with_gate(NoteGate::new(2.0).unwrap())
    .with_condition(StepCondition::new(2, 4).unwrap())
    .with_probability(0.6)
    .unwrap()
    .with_retrigger(3)
    .unwrap()
    .with_chord(vec![ChordTone {
        pitch: Pitch::degree(7),
        velocity: Velocity::new(0.7).unwrap(),
        gate: NoteGate::new(1.5).unwrap(),
    }])
    .unwrap();
    assert!(rich.validate().is_ok());

    // Constructor & mutator boundary rejections on StepCondition and NoteEvent.
    assert!(StepCondition::new(0, 1).is_err());
    assert!(StepCondition::new(1, 0).is_err());
    assert!(StepCondition::new(3, 2).is_err());
    assert!(StepCondition::new(1, StepCondition::MAX_EVERY + 1).is_err());
    assert!(NoteEvent::degree(0, 1).with_offset(-0.01).is_err());
    assert!(NoteEvent::degree(0, 1).with_offset(1.0).is_err());
    assert!(NoteEvent::degree(0, 1).with_offset(f32::NAN).is_err());
    assert!(NoteEvent::degree(0, 1).with_probability(-0.01).is_err());
    assert!(NoteEvent::degree(0, 1).with_probability(1.2).is_err());
    assert!(NoteEvent::degree(0, 1).with_probability(f32::NAN).is_err());
    assert!(NoteEvent::degree(0, 1).with_retrigger(0).is_err());
    assert!(NoteEvent::degree(0, 1).with_retrigger(9).is_err());
    let too_many_tones = vec![
        ChordTone {
            pitch: Pitch::degree(3),
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
        };
        MAX_CHORD_TONES + 1
    ];
    assert!(NoteEvent::degree(0, 1).with_chord(too_many_tones).is_err());
    assert!(NoteEvent::degree(0, 1)
        .with_chord(vec![ChordTone {
            pitch: Pitch::Midi(128),
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
        }])
        .is_err());
    assert!(NoteEvent::from_spec(NoteEventSpec {
        pitch: Pitch::Midi(128),
        ..NoteEventSpec::default()
    })
    .is_err());
    assert!(NoteGate::new(0.01).is_err());
    assert!(NoteEvent::midi(0, 128).validate().is_err());

    let rest = StepChange::rest(3);
    assert!(rest.is_rest());

    let change = StepChange::events(
        5,
        vec![
            NoteEvent::degree(5, 1),
            NoteEvent::degree(5, 3).with_offset(0.5).unwrap(),
        ],
    );
    assert!(!change.is_rest());
}

#[test]
fn euclidean_hit_produces_classic_tresillo() {
    let hits: Vec<bool> = (0..8).map(|t| euclidean_hit(3, 8, 0, t)).collect();
    assert_eq!(hits, [true, false, false, true, false, false, true, false]);
    assert!(!euclidean_hit(0, 8, 0, 0));
    assert!(!euclidean_hit(3, 0, 0, 0));
}

#[test]
fn pitch_inflected_saturates_and_parse_duration_in_respects_default_unit_and_overflow() {
    assert_eq!(
        Pitch::degree(1).inflected(i8::MAX).inflected(10),
        Pitch::Degree {
            degree: 1,
            accidental: 1
        }
    );
    assert_eq!(
        Pitch::degree(1).inflected(i8::MIN).inflected(-10),
        Pitch::Degree {
            degree: 1,
            accidental: -1
        }
    );

    assert_eq!(parse_duration_in("4", 16, DefaultUnit::Bars).unwrap(), 64);
    assert_eq!(parse_duration_in("4", 16, DefaultUnit::Steps).unwrap(), 4);
    assert_eq!(parse_duration_in("2b", 12, DefaultUnit::Steps).unwrap(), 24);
    assert_eq!(parse_duration_in("8s", 16, DefaultUnit::Bars).unwrap(), 8);
    assert_eq!(parse_duration_in("0", 16, DefaultUnit::Bars).unwrap(), 0);
    assert!(parse_duration_in("", 16, DefaultUnit::Bars).is_err());
    assert!(parse_duration_in("4widgets", 16, DefaultUnit::Bars).is_err());
    assert!(parse_duration_in("18446744073709551615b", 16, DefaultUnit::Bars).is_err());
}

#[test]
fn chord_analysis_and_neo_riemannian_plr_handle_triads_extensions_and_scale_steps() {
    assert_eq!(analyze_chord(&[60, 64, 67]).unwrap().name(), "C");
    assert_eq!(analyze_chord(&[64, 67, 72]).unwrap().name(), "C/E");
    assert_eq!(analyze_chord(&[60, 63, 67, 70, 74]).unwrap().name(), "Cm9");
    assert_eq!(analyze_chord(&[62, 65, 69, 72, 76]).unwrap().name(), "Dm9");
    assert_eq!(analyze_chord(&[55, 59, 64, 65]).unwrap().name(), "G13");

    for root in 0..12_u8 {
        for quality in [TriadQuality::Major, TriadQuality::Minor] {
            let t = Triad::new(root, quality);
            for op in [
                NeoRiemannianOp::Parallel,
                NeoRiemannianOp::Leittonwechsel,
                NeoRiemannianOp::Relative,
            ] {
                let next = t.transform(op);
                assert_eq!(next.transform(op), t);
                let midi = t.to_midi(4);
                let moved = transform_midi_triad(&midi, op).unwrap();
                assert_eq!(Triad::from_midi_notes(&moved), Some(next));
            }
        }
    }

    let seeded_cm = transform_midi_chord_plr(&[60], NeoRiemannianOp::Parallel).unwrap();
    assert_eq!(seeded_cm, vec![60, 63, 67]);
    assert_eq!(
        transform_midi_chord_plr(&seeded_cm, NeoRiemannianOp::Parallel).unwrap(),
        vec![60, 64, 67]
    );

    let c_major = &[0, 2, 4, 5, 7, 9, 11];
    assert_eq!(step_midi_in_scale(60, 1, 60, c_major), 62);
    assert_eq!(step_midi_in_scale(60, 2, 60, c_major), 64);
    assert_eq!(step_midi_in_scale(60, 4, 60, c_major), 67);
    assert_eq!(step_midi_in_scale(60, 7, 60, c_major), 72);
    assert_eq!(step_midi_in_scale(60, -1, 60, c_major), 59);
    assert_eq!(format_tick_duration(TICKS_PER_STEP), "1/16");
    assert_eq!(format_tick_duration(TICKS_PER_BEAT / 3), "1/12T");
}

#[test]
fn flat_key_enharmonic_spelling_uses_db_and_gb_in_flat_signatures() {
    let major = &[0, 2, 4, 5, 7, 9, 11];
    let minor = &[0, 2, 3, 5, 7, 8, 10];
    let phrygian = &[0, 1, 3, 5, 7, 8, 10];

    // F Minor (4 flats: Bb, Eb, Ab, Db) prefers flats; E Major / A Minor / F# Minor prefer sharps.
    assert!(key_prefers_flats(65, minor)); // F Minor
    assert!(key_prefers_flats(65, major)); // F Major
    assert!(key_prefers_flats(60, minor)); // C Minor
    assert!(key_prefers_flats(62, minor)); // D Minor
    assert!(key_prefers_flats(60, phrygian)); // C Phrygian
    assert!(!key_prefers_flats(60, major)); // C Major
    assert!(!key_prefers_flats(64, major)); // E Major
    assert!(!key_prefers_flats(69, minor)); // A Minor
    assert!(!key_prefers_flats(66, minor)); // F# Minor

    assert_eq!(note_name_in_key(61, true), "D♭4");
    assert_eq!(note_name_in_key(61, false), "C♯4");
    assert_eq!(note_name_in_key(63, true), "E♭4");
    assert_eq!(note_name_in_key(63, false), "D♯4");
    assert_eq!(note_name_in_key(66, true), "G♭4");
    assert_eq!(note_name_in_key(66, false), "F♯4");
    assert_eq!(note_name_in_key(68, true), "A♭4");
    assert_eq!(note_name_in_key(68, false), "G♯4");
    assert_eq!(note_name_in_key(70, true), "B♭4");
    assert_eq!(note_name_in_key(70, false), "A♯4");
    assert_eq!(midi_note_str_in_key(61, true), "D♭4");
    assert_eq!(midi_note_str_in_key(61, false), "C♯4");
    assert_eq!(midi_note_str_in_key(68, true), "A♭4");
    assert_eq!(midi_note_str_in_key(68, false), "G♯4");

    let db_maj7 = analyze_chord(&[61, 65, 68, 72]).expect("Dbmaj7");
    assert_eq!(db_maj7.name_in_key(true), "D♭maj7");
    assert_eq!(db_maj7.name_in_key(false), "C♯maj7");
}

#[test]
fn time_signature_enforces_invariants_on_construction() {
    let ts = TimeSignature::new(7, 8).unwrap();
    assert_eq!(ts.numerator(), 7);
    assert_eq!(ts.denominator(), 8);
    assert_eq!(ts.steps_per_bar(), 14);
    assert!(TimeSignature::new(0, 4).is_err());
    assert!(TimeSignature::new(4, 3).is_err());
    assert!(TimeSignature::new(17, 4).is_err());
}

#[test]
fn time_signature_steps_and_compound_beat_grouping() {
    let cases = [
        (4, 4, 16, 4, 4, false),
        (3, 4, 12, 4, 3, false),
        (5, 4, 20, 4, 5, false),
        (2, 2, 16, 8, 2, false),
        (3, 8, 6, 2, 3, false),
        (5, 8, 10, 2, 5, false),
        (6, 8, 12, 6, 2, true),
        (7, 8, 14, 2, 7, false),
        (9, 8, 18, 6, 3, true),
        (12, 8, 24, 6, 4, true),
        (7, 16, 7, 1, 7, false),
        (11, 16, 11, 1, 11, false),
    ];
    for (n, d, spb, beat, beats, compound) in cases {
        let ts = TimeSignature::new(n, d).unwrap();
        assert_eq!(ts.steps_per_bar(), spb, "{ts}");
        assert_eq!(ts.steps_per_beat(), beat, "{ts}");
        assert_eq!(ts.beats_per_bar(), beats, "{ts}");
        assert_eq!(ts.is_compound(), compound, "{ts}");
        assert_eq!(TimeSignature::parse(&ts.label()).unwrap(), ts);
    }
    assert!(TimeSignature::new(0, 4).is_err());
    assert!(TimeSignature::new(4, 3).is_err());
    assert!(TimeSignature::new(17, 4).is_err());
    assert!(TimeSignature::new(33, 16).is_err());
}

#[test]
fn a_steps_replacement_is_written_in_step_order_in_place_of_the_one_there() {
    use crate::event::{NoteEvent, StepChange};

    let mut changes = vec![StepChange::rest(2), StepChange::rest(6)];
    let steps =
        |changes: &[StepChange]| changes.iter().map(|change| change.step).collect::<Vec<_>>();

    // A note is written at the step asked for, whatever step it carries.
    StepChange::write(&mut changes, 4, Some(vec![NoteEvent::degree(9, 3)]));
    assert_eq!(steps(&changes), [2, 4, 6]);
    assert_eq!(changes[1].events, [NoteEvent::degree(4, 3)]);

    // What is written for a step replaces what was, and an empty replacement is a rest.
    StepChange::write(&mut changes, 4, Some(Vec::new()));
    assert_eq!(steps(&changes), [2, 4, 6]);
    assert!(changes[1].is_rest());

    // Nothing written leaves the step as it is.
    StepChange::write(&mut changes, 4, None);
    StepChange::write(&mut changes, 5, None);
    assert_eq!(steps(&changes), [2, 6]);
    StepChange::write(&mut changes, 0, Some(Vec::new()));
    StepChange::write(&mut changes, 9, Some(Vec::new()));
    assert_eq!(steps(&changes), [0, 2, 6, 9]);
}
