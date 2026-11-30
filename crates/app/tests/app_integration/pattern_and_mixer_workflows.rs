//! Integration tests for Pattern authoring across all 22 `PatternKind` variants,
//! Rhythm/Values clipboard & `:value-mode`, `:mini` / `:len` guards, and complete
//! Mixer/Section/Part/Placement/LiveTiming workflows.
use super::common::{demo_app, empty_app};
use cadence_app::view::{DeckView, OverlayView, PatternContentView, PatternDeckView};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    Action, App, ControlTarget, Detail, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, PlacedSound,
    Request,
};
use cadence_core::material::{
    ArpMode, Boundary, Edit, EditTiming, ModulationTarget, PatternKind, Project, ValuePoint,
    ValueUnit,
};
use cadence_core::mixer::{ChannelKind, ChannelRef, EffectParam};
use cadence_core::music::{ChordTone, Pitch, Step};
use cadence_core::params::{ParamAddress, ValueMode};
use cadence_core::rack::RackTemplate;
use cadence_core::runtime::AudioSnapshot;
use std::collections::HashSet;

fn note_steps(degrees: &[Option<i16>]) -> Vec<Step> {
    degrees
        .iter()
        .map(|deg| match deg {
            Some(d) => Step {
                active: true,
                pitch: Pitch::degree(*d),
                ..Step::default()
            },
            None => Step::default(),
        })
        .collect()
}

fn pattern_view(app: &mut App) -> PatternDeckView {
    app.press_keys(["g", "p"]).unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    frame
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("Pattern deck visible after gp")
}

fn pattern_kind_tag(kind: &PatternKind) -> &'static str {
    match kind {
        PatternKind::Notes { .. } => "Notes",
        PatternKind::Rhythm { .. } => "Rhythm",
        PatternKind::Values {
            unit: ValueUnit::Degrees,
            ..
        } => "Values(Degrees)",
        PatternKind::Values {
            unit: ValueUnit::Normalized,
            ..
        } => "Values(Normalized)",
        PatternKind::SeededValues {
            unit: ValueUnit::Normalized,
            ..
        } => "SeededValues(Normalized)",
        PatternKind::SeededValues {
            unit: ValueUnit::Degrees,
            ..
        } => "SeededValues(Degrees)",
        PatternKind::Mini { .. } => "Mini",
        PatternKind::Euclidean { .. } => "Euclidean",
        PatternKind::AddDegrees { .. } => "AddDegrees",
        PatternKind::Mask { .. } => "Mask",
        PatternKind::Transpose { .. } => "Transpose",
        PatternKind::NotesFromValues { .. } => "NotesFromValues",
        PatternKind::TimeScale { .. } => "TimeScale",
        PatternKind::Swing { .. } => "Swing",
        PatternKind::Ratchet { .. } => "Ratchet",
        PatternKind::Shift { .. } => "Shift",
        PatternKind::Reverse { .. } => "Reverse",
        PatternKind::Chance { .. } => "Chance",
        PatternKind::Every { .. } => "Every",
        PatternKind::Arp { .. } => "Arp",
        PatternKind::RangeFold { .. } => "RangeFold",
        PatternKind::Concat { .. } => "Concat",
        PatternKind::Stack { .. } => "Stack",
        PatternKind::Shape { .. } => "Shape",
    }
}

#[test]
fn all_22_pattern_kinds_authored_via_drafts_and_edited_in_place() {
    let mut app = empty_app();
    app.press_keys(["g", "p"]).unwrap();

    let mut seen_tags: HashSet<&'static str> = HashSet::new();
    let record_selected = |app: &App, seen: &mut HashSet<&'static str>| {
        let pat = app.selected_pattern_object().expect("selected pattern");
        seen.insert(pattern_kind_tag(&pat.kind));
        pat.id
    };

    // 1. Notes (`nn`)
    app.press_keys([
        cadence_app::KeyStep::text("nnBaseNotes"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let notes_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(notes_id).unwrap().kind,
        PatternKind::Notes { ref steps } if steps.len() == 8
    ));
    app.apply(Action::Edit {
        edit: Edit::SetNote {
            pattern: notes_id,
            step: 0,
            value: Step {
                active: true,
                pitch: Pitch::degree(1),
                velocity: 0.8,
                gate: 1.0,
                chord: vec![
                    ChordTone {
                        pitch: Pitch::degree(3),
                        velocity: 0.8,
                        gate: 1.0,
                    },
                    ChordTone {
                        pitch: Pitch::degree(5),
                        velocity: 0.8,
                        gate: 1.0,
                    },
                ],
                ..Step::default()
            },
        },
    })
    .unwrap();

    // Case-insensitive duplicate pattern name rejection in Draft.
    app.press_keys([
        cadence_app::KeyStep::text("nnbasenotes"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.is_authoring());
    assert!(
        app.authoring_view()
            .unwrap()
            .error
            .as_deref()
            .is_some_and(|e| e.contains("already exists")),
        "duplicate pattern name must be rejected case-insensitively"
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Rhythm (`nr`)
    app.press_keys([
        cadence_app::KeyStep::text("nrBaseRhy"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let rhy_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(rhy_id).unwrap().kind,
        PatternKind::Rhythm { ref steps } if steps.len() == 8
    ));

    // 3. Degrees (`nd`)
    app.press_keys([
        cadence_app::KeyStep::text("ndBaseDeg"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    record_selected(&app, &mut seen_tags);

    // 4. Values Normalized (`nv`)
    app.press_keys([
        cadence_app::KeyStep::text("nvBaseVal"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("h"),
    ])
    .unwrap();
    record_selected(&app, &mut seen_tags);

    // 5. SeededValues Normalized (`ns`) + in-place `r` edit (starts on ValueUnit!)
    app.press_keys([
        cadence_app::KeyStep::text("nsSeedNorm"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("9"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let seed_norm_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(seed_norm_id).unwrap().kind,
        PatternKind::SeededValues {
            unit: ValueUnit::Normalized,
            period: 16,
            seed: 77,
            ..
        }
    ));
    app.press_keys([
        cadence_app::KeyStep::text("rn32"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("9"),
        cadence_app::KeyStep::stroke("9"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(seed_norm_id).unwrap().kind,
        PatternKind::SeededValues {
            unit: ValueUnit::Normalized,
            period: 32,
            seed: 99,
            ..
        }
    ));

    // 6. SeededValues Degrees (`ng`) + in-place `r` edit (starts on ValueUnit!)
    app.press_keys([
        cadence_app::KeyStep::text("ngSeedDeg"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("-"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let seed_deg_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(seed_deg_id).unwrap().kind,
        PatternKind::SeededValues {
            unit: ValueUnit::Degrees,
            period: 16,
            seed: 42,
            ..
        }
    ));
    app.press_keys([
        "r", "d", "8", "Enter", "5", "5", "Enter", "-", "3", "Enter", "4", "Enter",
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(seed_deg_id).unwrap().kind,
        PatternKind::SeededValues {
            unit: ValueUnit::Degrees,
            period: 8,
            seed: 55,
            ..
        }
    ));

    // 7. Mini (`nm`) + in-place `r` edit (starts on MiniCode -> Period!)
    app.press_keys([
        cadence_app::KeyStep::text("nmMiniSeq"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("c4 e4 g4 ~"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let mini_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(mini_id).unwrap().kind,
        PatternKind::Mini { ref code, steps: 8 } if code == "c4 e4 g4 ~"
    ));
    app.press_keys([
        cadence_app::KeyStep::text("rd4 f4 a4 c5"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(mini_id).unwrap().kind,
        PatternKind::Mini { ref code, steps: 16 } if code == "d4 f4 a4 c5"
    ));

    // 8. Euclidean (`ne`) + in-place `r` edit (starts on Period -> Pulses -> Rotation!)
    app.press_keys([
        cadence_app::KeyStep::text("neEuclid5"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let euclid_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(euclid_id).unwrap().kind,
        PatternKind::Euclidean {
            pulses: 5,
            steps: 16,
            rotation: 2
        }
    ));
    app.press_keys(["r", "1", "2", "Enter", "7", "Enter", "1", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(euclid_id).unwrap().kind,
        PatternKind::Euclidean {
            pulses: 7,
            steps: 12,
            rotation: 1
        }
    ));

    // Select BaseNotes before deriving so note-source pickers preselect it cleanly.
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();

    // 9. AddDegrees (`d` -> 'a') + in-place `r` (starts on Operation!)
    app.press_keys([
        cadence_app::KeyStep::text("dDerAdd"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("a"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::AddDegrees { .. }
    ));
    app.press_keys(["r", "Enter", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // 10. Mask (`d` -> 'm') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerMask"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("m"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Mask { .. }
    ));
    app.press_keys(["r", "Enter", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // 11. Transpose (`d` -> 't') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerTrans"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("t"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Transpose { semitones: 7, .. }
    ));
    app.press_keys(["r", "Enter", "Enter", "-", "5", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Transpose { semitones: -5, .. }
    ));

    // 12. NotesFromValues (`d` -> 'f') + in-place `r`
    app.press_keys([
        cadence_app::KeyStep::text("dDerFromVal"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("f"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("."),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::NotesFromValues {
            degree_offset: 2,
            ..
        }
    ));
    app.press_keys([
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("0.75"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::NotesFromValues {
            degree_offset: 4,
            ..
        }
    ));

    // 13. TimeScale (`d` -> 'x') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerTime"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("x"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::TimeScale { num: 2, den: 1, .. }
    ));
    app.press_keys(["r", "Enter", "Enter", "1", "Enter", "2", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::TimeScale { num: 1, den: 2, .. }
    ));

    // 14. Swing (`d` -> 'w', amount 0..=45%) + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerSwing"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("w"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Swing { amount, .. } if (amount - 0.28).abs() < 1e-3
    ));
    app.press_keys(["r", "Enter", "Enter", "1", "8", "%", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Swing { amount, .. } if (amount - 0.18).abs() < 1e-3
    ));

    // 15. Ratchet (`d` -> 'r') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerRatchet"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("3"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Ratchet { count: 3, .. }
    ));
    app.press_keys(["r", "Enter", "Enter", "4", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Ratchet { count: 4, .. }
    ));

    // 16. Shift (`d` -> 'h') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerShift"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("h"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("-"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Shift { steps: -2, .. }
    ));
    app.press_keys(["r", "Enter", "Enter", "3", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Shift { steps: 3, .. }
    ));

    // 17. Reverse (`d` -> 'v') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerRev"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("v"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Reverse { .. }
    ));
    app.press_keys(["r", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // 18. Chance (`d` -> 'c') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerChance"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("c"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Chance { seed: 11, probability, .. } if (probability - 0.70).abs() < 1e-3
    ));
    app.press_keys([
        "r", "Enter", "Enter", "8", "5", "%", "Enter", "1", "9", "Enter",
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Chance { seed: 19, probability, .. } if (probability - 0.85).abs() < 1e-3
    ));

    // 19. Every (`d` -> 'e', fields: EveryInterval -> Source -> AltSource) + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerEvery"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("e"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/MiniSeq"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Every { interval: 4, .. }
    ));
    app.press_keys(["r", "Enter", "2", "Enter", "Enter", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Every { interval: 2, .. }
    ));

    // 20. Arp (`d` -> 'p', ArpMode: u/d/p/r) + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerArp"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("p"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("d"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Arp {
            mode: ArpMode::Down,
            rate: 2,
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "p", "3", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Arp {
            mode: ArpMode::UpDown,
            rate: 3,
            ..
        }
    ));

    // 21. RangeFold (`d` -> 'o') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerFold"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("o"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("C"),
        cadence_app::KeyStep::stroke("3"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("C"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::RangeFold {
            low_midi: 48,
            high_midi: 72,
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "3", "6", "Enter", "6", "0", "Enter"])
        .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::RangeFold {
            low_midi: 36,
            high_midi: 60,
            ..
        }
    ));

    // 22. Concat (`d` -> 'n') + in-place `r` appending a 3rd part via ExtraParts picker!
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerConcat"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("n"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/MiniSeq"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Concat { ref parts } if parts.len() == 2
    ));
    // Edit in-place: keep Operation, Source, AltSource, then search `/DerRev` + Enter (lock) + Enter (append), then Enter on Done!
    app.press_keys([
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/DerRev"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Concat { ref parts } if parts.len() == 3
    ));

    // 23. Stack (`d` -> 's') + in-place `r`
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("dDerStack"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("s"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/MiniSeq"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Stack { ref parts } if parts.len() == 2
    ));
    app.press_keys(["r", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert!(!app.is_authoring());

    // 24. Shape (`na` via Create menu -> 'g' to prove zero fake KeyEvent!) + in-place `r` adding optional Gate!
    app.apply(Action::SelectPattern { pattern: notes_id })
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("naDerShape"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("g"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/BaseVal"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Shape { gate: None, .. }
    ));
    app.press_keys([
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/BaseVal"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.pattern(id).unwrap().kind,
        PatternKind::Shape { gate: Some(_), .. }
    ));

    // Every single one of the 22 PatternKind variants (24 sub-variants counting Normalized+Degrees)
    // was authored cleanly via the UI and compiles without errors!
    assert_eq!(seen_tags.len(), 24, "seen variants: {seen_tags:?}");
    app.project().validate().unwrap();
    app.project().compile().unwrap();
}

#[test]
fn rhythm_and_values_clipboard_span_paste_unit_guard_and_value_mode() {
    let mut app = empty_app();
    app.press_keys(["g", "p"]).unwrap();

    // 1. Rhythm clipboard: yank 4-step span from Euclidean, paste into literal Rhythm, undo atomically!
    app.apply(Action::CreatePattern {
        name: "Euc4".into(),
        kind: PatternKind::Euclidean {
            pulses: 3,
            steps: 8,
            rotation: 0,
        },
    })
    .unwrap();
    let euc_id = app.selected_pattern.unwrap();
    let expected_first4: Vec<bool> = (0..4)
        .map(|s| match app.resolve_pattern(euc_id, s).unwrap() {
            cadence_core::material::PatternValue::Rhythm(on) => on,
            _ => panic!("expected rhythm"),
        })
        .collect();
    app.cursor = 0;
    app.press_keys(["4", "y"]).unwrap();

    app.apply(Action::CreatePattern {
        name: "LitRhy".into(),
        kind: PatternKind::Rhythm {
            steps: vec![false; 8],
        },
    })
    .unwrap();
    let lit_rhy_id = app.selected_pattern.unwrap();
    let before_rev = app.revision();
    app.cursor = 2;
    app.press_keys(["P"]).unwrap();
    assert_eq!(
        app.revision(),
        before_rev + 1,
        "4-step rhythm paste must commit ONE atomic undo revision"
    );
    if let PatternKind::Rhythm { steps } = &app.pattern(lit_rhy_id).unwrap().kind {
        assert_eq!(&steps[2..6], expected_first4.as_slice());
    } else {
        panic!("expected literal Rhythm");
    }
    // Single step y/p: empty cell (step 0 is a rest) pastes in place; occupied step pastes after!
    app.cursor = 2;
    app.press_keys(["y"]).unwrap();
    assert!(
        app.status
            .contains("p pastes here/after, P overwrites here"),
        "expected updated yank hint, got: {}",
        app.status
    );
    app.cursor = 0;
    app.press_keys(["p"]).unwrap(); // step 0 is empty (rest) -> pastes at step 0
    assert_eq!(app.cursor, 0);
    assert!(
        app.status.contains("Pasted rhythm hit at step 1"),
        "expected informative rhythm paste status, got: {}",
        app.status
    );
    if let PatternKind::Rhythm { steps } = &app.pattern(lit_rhy_id).unwrap().kind {
        assert_eq!(steps[0], expected_first4[0]);
        assert!(!steps[1]);
    }
    // Step 0 is now occupied (hit), so pressing `p` again pastes after at step 1.
    app.press_keys(["p"]).unwrap();
    assert_eq!(app.cursor, 1);
    if let PatternKind::Rhythm { steps } = &app.pattern(lit_rhy_id).unwrap().kind {
        assert_eq!(steps[1], expected_first4[0]);
    }
    // Undo three times returns LitRhy to all false.
    app.press_keys(["u", "u", "u"]).unwrap();
    if let PatternKind::Rhythm { steps } = &app.pattern(lit_rhy_id).unwrap().kind {
        assert!(steps.iter().all(|&b| !b));
    }

    // 2. Values clipboard: span yank & paste clears stale points inside span + atomic undo + unit guard.
    app.apply(Action::CreatePattern {
        name: "Env".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 2,
                    value: 0.9,
                },
                ValuePoint {
                    step: 8,
                    value: 0.5,
                },
                ValuePoint {
                    step: 9,
                    value: 0.7,
                },
                ValuePoint {
                    step: 10,
                    value: 0.4,
                },
            ],
        },
    })
    .unwrap();
    let env_id = app.selected_pattern.unwrap();
    app.cursor = 0;
    app.press_keys(["4", "y"]).unwrap(); // captures offsets 0 (0.2) and 2 (0.9) across span=4
    let rev_before_val_paste = app.revision();
    app.cursor = 8;
    app.press_keys(["P"]).unwrap(); // writes 8:0.2, 10:0.9 and clears stale 9:0.7!
    assert_eq!(app.revision(), rev_before_val_paste + 1);
    assert!(
        app.status.contains("Pasted 2 value points at step 9"),
        "expected informative value paste status, got: {}",
        app.status
    );
    if let PatternKind::Values { points, .. } = &app.pattern(env_id).unwrap().kind {
        assert!(points
            .iter()
            .any(|p| p.step == 8 && (p.value - 0.2).abs() < 1e-4));
        assert!(points
            .iter()
            .any(|p| p.step == 10 && (p.value - 0.9).abs() < 1e-4));
        assert!(
            !points.iter().any(|p| p.step == 9),
            "stale point inside pasted span must be removed atomically"
        );
    } else {
        panic!("expected Values");
    }
    app.press_keys(["u"]).unwrap();
    if let PatternKind::Values { points, .. } = &app.pattern(env_id).unwrap().kind {
        assert!(points.contains(&ValuePoint {
            step: 9,
            value: 0.7
        }));
    }

    // Values `p` empty-cell vs occupied-cell: step 4 has no explicit point -> lands at step 4;
    // pressing `p` again while step 4 now has an explicit point advances to step 5.
    app.cursor = 0;
    app.press_keys(["y"]).unwrap();
    app.cursor = 4;
    app.press_keys(["p"]).unwrap();
    assert_eq!(app.cursor, 4);
    if let PatternKind::Values { points, .. } = &app.pattern(env_id).unwrap().kind {
        assert!(points
            .iter()
            .any(|p| p.step == 4 && (p.value - 0.2).abs() < 1e-4));
        assert!(!points.iter().any(|p| p.step == 5));
    }
    app.press_keys(["p"]).unwrap();
    assert_eq!(app.cursor, 5);
    if let PatternKind::Values { points, .. } = &app.pattern(env_id).unwrap().kind {
        assert!(points
            .iter()
            .any(|p| p.step == 5 && (p.value - 0.2).abs() < 1e-4));
    }

    // Unit mismatch guard: pasting Normalized clipboard into Degrees pattern fails cleanly.
    app.apply(Action::CreatePattern {
        name: "Degs".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 4,
                    value: 2.0,
                },
            ],
        },
    })
    .unwrap();
    let deg_id = app.selected_pattern.unwrap();
    assert!(app.press_keys(["P"]).is_err());

    // 3. Action::SetValueMode + UI `mh`/`mr`/`mm` + undo!
    assert!(app
        .apply(Action::SetValueMode {
            pattern: deg_id,
            mode: ValueMode::Ramp,
        })
        .is_err());

    // Set value mode on Env while focused on another pattern (`Degs`).
    assert_eq!(app.selected_pattern, Some(deg_id));
    app.apply(Action::SetValueMode {
        pattern: env_id,
        mode: ValueMode::Ramp,
    })
    .unwrap();
    assert!(matches!(
        app.pattern(env_id).unwrap().kind,
        PatternKind::Values {
            mode: ValueMode::Ramp,
            ..
        }
    ));
    app.apply(Action::SelectPattern { pattern: env_id })
        .unwrap();
    app.apply(Action::SetValueMode {
        pattern: env_id,
        mode: ValueMode::Hold,
    })
    .unwrap();
    assert!(matches!(
        app.pattern(env_id).unwrap().kind,
        PatternKind::Values {
            mode: ValueMode::Hold,
            ..
        }
    ));
    app.apply(Action::SetValueMode {
        pattern: env_id,
        mode: ValueMode::Ramp,
    })
    .unwrap();
    assert!(matches!(
        app.pattern(env_id).unwrap().kind,
        PatternKind::Values {
            mode: ValueMode::Ramp,
            ..
        }
    ));
    // UI fast toggle `mm`, explicit `mh`, `mr`, and undo inside Mode::Edit!
    app.press_keys(["e", "m", "m"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert!(matches!(
        app.pattern(env_id).unwrap().kind,
        PatternKind::Values {
            mode: ValueMode::Hold,
            ..
        }
    ));
    app.press_keys(["m", "r"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert!(matches!(
        app.pattern(env_id).unwrap().kind,
        PatternKind::Values {
            mode: ValueMode::Ramp,
            ..
        }
    ));
    app.press_keys(["u", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(matches!(
        app.pattern(env_id).unwrap().kind,
        PatternKind::Values {
            mode: ValueMode::Hold,
            ..
        }
    ));
}

#[test]
fn mixer_workflows_channel_effect_send_duck_and_case_insensitive_delete() {
    let mut app = demo_app();
    app.press_keys(["g", "m"]).unwrap();

    // 1. Create Group & Return channels from Mixer (`c`) and Audio channel via `n`→`c`.
    app.press_keys([
        cadence_app::KeyStep::text("cgDrumBus"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let group_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "DrumBus" && c.kind == ChannelKind::Group)
        .expect("DrumBus group created")
        .id;
    app.press_keys(["g", "m"]).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("crHallRet"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let ret_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "HallRet" && c.kind == ChannelKind::Return)
        .expect("HallRet return created")
        .id;
    app.press_keys(["g", "m"]).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("ncuExtraCh"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let extra_ch_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "ExtraCh" && c.kind == ChannelKind::Audio)
        .expect("ExtraCh audio created")
        .id;

    // 2. Rename channel via UI `r` (`WorkflowKind::RenameChannel`) and via Action::RenameChannel.
    app.press_keys([
        cadence_app::KeyStep::text("rPercCh"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.channel(extra_ch_id).unwrap().name, "PercCh");
    app.apply(Action::RenameChannel {
        channel: extra_ch_id,
        name: "AuxAudio".into(),
    })
    .unwrap();
    assert_eq!(app.channel(extra_ch_id).unwrap().name, "AuxAudio");

    // 3. Add all 8 EffectKinds via UI `f` (`WorkflowKind::Effect`) across channels & verify Return auto-100% Mix.
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(ret_id),
    })
    .unwrap();
    app.press_keys(["f", "r", "Enter"]).unwrap(); // Reverb on HallRet
    let rev_id = app.channel(ret_id).unwrap().inserts[0].id;
    assert!(
        (app.effect(rev_id)
            .unwrap()
            .1
            .read_normalized(EffectParam::Mix)
            .unwrap()
            - 1.0)
            .abs()
            < 1e-4,
        "Return insert must initialize Mix=100%"
    );

    // Add remaining 7 FX kinds across group_id (`e`/`f`/`c`/`l`) and extra_ch_id (`d`/`t`/`h`) via UI `f`.
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(group_id),
    })
    .unwrap();
    for key in ["e", "f", "c", "l"] {
        app.press_keys(["f", key, "Enter"]).unwrap();
        app.apply(Action::SelectChannel {
            channel: ChannelRef::Channel(group_id),
        })
        .unwrap();
    }
    assert_eq!(app.channel(group_id).unwrap().inserts.len(), 4);

    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(extra_ch_id),
    })
    .unwrap();
    for key in ["d", "t", "h"] {
        app.press_keys(["f", key, "Enter"]).unwrap();
        app.apply(Action::SelectChannel {
            channel: ChannelRef::Channel(extra_ch_id),
        })
        .unwrap();
    }
    assert_eq!(app.channel(extra_ch_id).unwrap().inserts.len(), 3);

    // 4. Reorder Effect within channel via `J`/`K` inside EDIT in Detail::Channel (cursor tracks moved effect!).
    let ids_before: Vec<u64> = app
        .channel(extra_ch_id)
        .unwrap()
        .inserts
        .iter()
        .map(|d| d.id)
        .collect();
    let fx0 = ids_before[0];
    let fx0_ctrl_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx0))
        .unwrap();
    app.control_cursor = fx0_ctrl_idx;
    app.press_keys(["e", "J"]).unwrap();
    assert_eq!(app.channel(extra_ch_id).unwrap().inserts[1].id, fx0);
    assert!(matches!(
        app.control_descriptors()[app.control_cursor].target,
        ControlTarget::Effect(id) if id == fx0
    ));
    app.press_keys(["K", "Esc"]).unwrap();
    assert_eq!(app.channel(extra_ch_id).unwrap().inserts[0].id, fx0);

    // 5. Move Effect across channels via `v` (`WorkflowKind::MoveEffect`) AND via `Detail::Effect` `EffectChannel`!
    app.press_keys([
        cadence_app::KeyStep::text("v/Master"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .project()
        .mixer
        .master
        .inserts
        .iter()
        .any(|d| d.id == fx0));
    assert!(!app
        .channel(extra_ch_id)
        .unwrap()
        .inserts
        .iter()
        .any(|d| d.id == fx0));

    // Open Detail::Effect(fx0) and cycle `ControlTarget::EffectChannel` inside EDIT + delete via `X`.
    app.open_effect(fx0).unwrap();
    assert_eq!(app.detail, Detail::Effect(fx0));
    let ch_ctrl = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::EffectChannel(id) if id == fx0))
        .expect("EffectChannel control in Detail::Effect");
    app.control_cursor = ch_ctrl;
    let owner_before = app.effect(fx0).unwrap().0;
    app.press_keys(["e", "l", "Esc"]).unwrap();
    assert_ne!(app.effect(fx0).unwrap().0, owner_before);

    // Attach a modulation to fx0, then press `X` in Detail::Effect — must prune modulation cleanly!
    let val_pat = app
        .project()
        .patterns
        .iter()
        .find(|p| {
            app.project().pattern_type(p.id).is_ok_and(|t| {
                t == cadence_core::material::PatternType::Values(ValueUnit::Normalized)
            })
        })
        .unwrap()
        .id;
    app.apply(Action::CreateModulation {
        name: "FxDriveMod".into(),
        target: ModulationTarget::Effect {
            device: fx0,
            parameter: EffectParam::Drive,
        },
        pattern: val_pat,
    })
    .unwrap();
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    app.press_keys(["y"]).unwrap();
    assert!(app.effect(fx0).is_none());
    assert!(!app
        .project()
        .modulations
        .iter()
        .any(|m| m.name == "FxDriveMod"));

    // 6. On Detail::Channel, `w` jumps control groups while `a` opens the Mixer Add picker (`2` -> Send) + delete Send via `x` (even when modulated!).
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(extra_ch_id),
    })
    .unwrap();
    app.control_cursor = 0;
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(
        app.control_cursor > 0,
        "w on Detail::Channel must jump to next control group instead of opening Send workflow"
    );
    app.press_keys([
        cadence_app::KeyStep::stroke("a"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/HallRet"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .channel(extra_ch_id)
        .unwrap()
        .sends
        .iter()
        .any(|s| s.target == ret_id && (s.amount - 0.45).abs() < 1e-3));
    app.apply(Action::CreateModulation {
        name: "SendMod".into(),
        target: ModulationTarget::Send {
            channel: ChannelRef::Channel(extra_ch_id),
            target: ret_id,
        },
        pattern: val_pat,
    })
    .unwrap();
    let send_ctrl = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamAddress::Send {
                    channel: ChannelRef::Channel(ch),
                    target,
                }) if ch == extra_ch_id && target == ret_id
            )
        })
        .expect("Send control on AuxAudio");
    app.control_cursor = send_ctrl;
    app.press_keys(["x"]).unwrap();
    assert!(app.channel(extra_ch_id).unwrap().sends.is_empty());
    assert!(!app
        .project()
        .modulations
        .iter()
        .any(|m| m.name == "SendMod"));

    // 7. Duck workflow (`d` -> WorkflowKind::Duck), coalesced nudges, `r` EditDuck, and `x` delete!
    app.press_keys([
        cadence_app::KeyStep::text("dSidePump"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let duck_id = app
        .project()
        .ducks
        .iter()
        .find(|d| d.name == "SidePump")
        .expect("SidePump duck created")
        .id;
    let depth_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::DuckDepth(id) if id == duck_id))
        .expect("DuckDepth control");
    app.control_cursor = depth_idx;
    let rev_before_duck_nudge = app.revision();
    app.press_keys(["e"]).unwrap();
    app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE))
        .unwrap();
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('l'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('l'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    let depth_after = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap()
        .depth;
    assert!((depth_after - 0.63).abs() < 1e-3);
    app.press_keys(["u", "Esc"]).unwrap();
    let depth_undone = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap()
        .depth;
    assert!(
        (depth_undone - 0.60).abs() < 1e-3,
        "coalesced DuckDepth nudges must revert in ONE undo (rev before {rev_before_duck_nudge})"
    );
    // Edit duck in place via `r` (`WorkflowKind::EditDuck`).
    app.press_keys([
        cadence_app::KeyStep::text("rDeepPump"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let edited_duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert_eq!(edited_duck.name, "DeepPump");
    assert!((edited_duck.depth - 0.80).abs() < 1e-3);
    assert!((edited_duck.recovery_ms - 240.0).abs() < 1e-2);

    // 8. Safe Channel delete with confirmation + atomic reroute/cleanup + undo!
    app.apply(Action::SetChannelOutput {
        channel: extra_ch_id,
        output: ChannelRef::Channel(group_id),
    })
    .unwrap();
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(group_id),
    })
    .unwrap();
    app.press_keys(["X"]).unwrap();
    assert!(
        app.in_confirm_mode(),
        "deleting a channel with inserts & routed child must open Mode::Confirm"
    );
    app.press_keys(["y"]).unwrap();
    assert!(app.channel(group_id).is_none());
    assert_eq!(
        app.channel(extra_ch_id).unwrap().output,
        ChannelRef::Master,
        "child channel output must be rerouted to Master atomically"
    );
    app.press_keys(["u"]).unwrap();
    assert!(app.channel(group_id).is_some());
    assert_eq!(
        app.channel(extra_ch_id).unwrap().output,
        ChannelRef::Channel(group_id)
    );

    // 9. Typed delete actions for Duck and Channel.
    app.apply(Action::DeleteDuck { duck: duck_id }).unwrap();
    assert!(!app.project().ducks.iter().any(|d| d.id == duck_id));
    app.apply(Action::DeleteChannel { channel: group_id })
        .unwrap();
    assert!(app.channel(group_id).is_none());
}

#[test]
fn section_part_placement_and_live_timing_cycle_workflows() {
    let mut app = demo_app();

    // 1. Section UI workflows: end the demo's Motion at bar 8 so bar 9 is free, then
    // create via `n→t`, edit via `r` in Arrange, delete via `X` + Undo!
    let motion_id = app
        .project()
        .sections
        .iter()
        .find(|s| s.name == "Motion")
        .unwrap()
        .id;
    app.apply(Action::ResizeSection {
        section: motion_id,
        length_steps: 4 * 16,
    })
    .unwrap();
    app.press_keys(["g", "a"]).unwrap();
    let sec_count_before = app.project().sections.len();
    app.press_keys([
        cadence_app::KeyStep::text("ntBridge"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("9"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.project().sections.len(), sec_count_before + 1);
    let bridge = app
        .project()
        .sections
        .iter()
        .find(|s| s.name == "Bridge")
        .expect("Bridge section created")
        .clone();
    let placed_at = |app: &App| -> Vec<u32> {
        app.project()
            .instances_of(bridge.id)
            .iter()
            .map(|instance| instance.start_step)
            .collect()
    };
    assert_eq!(placed_at(&app), [8 * 16], "defined and placed in one step");
    assert_eq!(bridge.length_steps, 4 * 16);
    // Arrange cursor is now at Bridge's start; edit via `r` (`WorkflowKind::EditSection`):
    // the form renames and resizes the section and moves the instance under the cursor.
    app.arrange_ui.step = 8 * 16;
    app.press_keys([
        cadence_app::KeyStep::text("rBridgeOut"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let edited = app.project().section(bridge.id).unwrap().clone();
    assert_eq!(edited.name, "BridgeOut");
    assert_eq!(placed_at(&app), [9 * 16]);
    assert_eq!(edited.length_steps, 2 * 16);
    // Delete via `X` in Arrange (Confirm guarded) + undo!
    app.arrange_ui.step = 9 * 16;
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    app.press_keys(["y"]).unwrap();
    assert!(!app.project().sections.iter().any(|s| s.id == bridge.id));
    app.press_keys(["u"]).unwrap();
    assert!(app.project().sections.iter().any(|s| s.id == bridge.id));

    // 2. Part creation exposes `transpose` and `velocity_scale` in drafts (`nb`).
    app.press_keys([
        cadence_app::KeyStep::text("nbSubPart"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("-"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("5"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let sub_part = app
        .project()
        .parts
        .iter()
        .find(|p| p.name == "SubPart")
        .expect("SubPart created");
    assert_eq!(sub_part.transpose, -12);
    assert!((sub_part.velocity_scale - 0.75).abs() < 1e-4);

    // 3. Placement `phase` & `offset_steps` direct editing in `Detail::Placement` with undo coalescing!
    let pl_id = app.project().lanes[0].placements[0].id;
    app.apply(Action::SelectPlacement { placement: pl_id })
        .unwrap();
    assert_eq!(app.detail, Detail::Placement(pl_id));
    let phase_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::PlacementPhase(id) if id == pl_id))
        .expect("PlacementPhase control");
    let offset_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::PlacementOffset(id) if id == pl_id))
        .expect("PlacementOffset control");

    let phase_before = app.placement(pl_id).unwrap().1.phase;
    app.control_cursor = phase_idx;
    app.press_keys(["e", "l"]).unwrap();
    assert_ne!(app.placement(pl_id).unwrap().1.phase, phase_before);

    let offset_before = app.placement(pl_id).unwrap().1.offset_steps;
    app.control_cursor = offset_idx;
    app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE))
        .unwrap();
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('l'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('l'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    assert_eq!(
        app.placement(pl_id).unwrap().1.offset_steps,
        offset_before + 3
    );
    app.press_keys(["u"]).unwrap();
    assert_eq!(
        app.placement(pl_id).unwrap().1.offset_steps,
        offset_before,
        "coalesced PlacementOffset nudges must revert in ONE undo"
    );
    // Enter on PlacementOffset inside EDIT opens unified ValueInput for signed step offset.
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    assert!(app
        .value_input_view()
        .unwrap()
        .subtitle
        .contains("PLACEMENT"));
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");

    // 4. LiveTiming / Boundary::Cycle selector (`tq`, `tQ`, `tE`, Settings `g,`) + Chrome projection!
    let first_pat_id = app.project().patterns[0].id;
    let first_pat_name = app.project().patterns[0].name.clone();
    assert_eq!(app.project().timing.launch, Boundary::Bar);
    app.press_keys(["t", "q"]).unwrap();
    assert_eq!(app.project().timing.launch, Boundary::Bars { count: 2 });

    // `tQ` opens Cycle pattern picker -> Enter selects pattern 0!
    app.press_keys(["t", "Q"]).unwrap();
    assert!(app.picker_view().is_some());
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.project().timing.launch,
        Boundary::Cycle {
            pattern: first_pat_id
        }
    );

    // `tE` toggles Live Edit Timing (`Now` -> `Launch`).
    assert_eq!(app.project().timing.edits, EditTiming::Now);
    app.press_keys(["t", "E"]).unwrap();
    assert_eq!(app.project().timing.edits, EditTiming::Launch);

    // ChromeView projects LiveTiming label & flags cleanly.
    let fv = app.frame_view(&AudioSnapshot::default(), "silent");
    assert_eq!(
        fv.chrome.live_timing_label,
        format!("cycle {first_pat_name}")
    );
    assert!(fv.chrome.live_timing_cycle);
    assert!(fv.chrome.live_edits_on_launch);

    // Settings overlay (`g,`) exposes Contextual Key Hints (2), Monitoring rows (3..=6),
    // Auto-Record Takes (8), Default Scale (11), and LiveTiming rows 12, 13, 14 without
    // marking global `config_dirty`!
    app.settings_ui.config_dirty = false;
    app.press_keys(["g", ","]).unwrap();
    let fv_settings = app.frame_view(&AudioSnapshot::default(), "silent");
    let Some(OverlayView::Settings(sv)) = fv_settings.overlay else {
        panic!("expected Settings overlay");
    };
    assert_eq!(sv.rows.len(), 17);
    assert_eq!(sv.rows[2].group, "WORKSPACE");
    assert_eq!(sv.rows[2].label, "Contextual Key Hints");
    assert_eq!(sv.rows[3].group, "MONITORING");
    assert_eq!(sv.rows[3].label, "Output Monitor");
    assert_eq!(sv.rows[4].label, "Top-Bar DSP CPU");
    assert_eq!(sv.rows[5].label, "Top-Bar Stereo Meter");
    assert_eq!(sv.rows[6].label, "Arrange Lane Meters");
    assert_eq!(sv.rows[8].group, "TRANSPORT");
    assert_eq!(sv.rows[8].label, "Auto-Record Takes");
    assert_eq!(sv.rows[11].group, "NEW PROJECT");
    assert_eq!(sv.rows[11].label, "Default Scale");
    assert_eq!(sv.rows[12].group, "LIVE TIMING (PROJECT)");
    assert_eq!(sv.rows[12].label, "Launch Quantize");
    assert_eq!(sv.rows[13].label, "Live Edit Timing");
    assert_eq!(sv.rows[14].label, "Late Tolerance");
    assert_eq!(sv.rows[15].group, "ASSET DIRECTORIES");
    assert_eq!(sv.rows[16].group, "ASSET DIRECTORIES");

    // Navigate to row 14 (Late Tolerance), enter edit sub-mode (`e`), and nudge +1 -> 2 steps via `l`.
    app.press_keys([
        cadence_app::KeyStep::text("j".repeat(14)),
        "e".into(),
        "l".into(),
    ])
    .unwrap();
    assert_eq!(app.mode_name(), "SETTINGS · EDIT");
    assert_eq!(app.project().timing.late_tolerance_steps, 2);
    assert!(
        !app.settings_ui.config_dirty,
        "Project LiveTiming edits in Settings must NOT dirty global config.json"
    );
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
}

#[test]
fn seeded_degrees_view_and_resize_patterns() {
    let mut app = empty_app();

    // 1. Create a Mini pattern and verify Action::ResizePattern works on Mini and Euclidean.
    app.apply(Action::CreatePattern {
        name: "ArpCode".into(),
        kind: PatternKind::Mini {
            code: "c4 e4 g4 b4".into(),
            steps: 16,
        },
    })
    .unwrap();
    let mini_id = app.selected_pattern.unwrap();

    // 2. Action::ResizePattern works on Mini and Euclidean (clamping pulses/rotation).
    app.apply(Action::ResizePattern {
        pattern: mini_id,
        length: 32,
    })
    .unwrap();
    assert_eq!(
        app.pattern(mini_id).unwrap().kind,
        PatternKind::Mini {
            code: "c4 e4 g4 b4".into(),
            steps: 32,
        }
    );

    app.apply(Action::CreatePattern {
        name: "EucBeat".into(),
        kind: PatternKind::Euclidean {
            pulses: 11,
            steps: 16,
            rotation: 12,
        },
    })
    .unwrap();
    let euc_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "EucBeat")
        .unwrap()
        .id;
    app.apply(Action::ResizePattern {
        pattern: euc_id,
        length: 8,
    })
    .unwrap();
    assert_eq!(
        app.pattern(euc_id).unwrap().kind,
        PatternKind::Euclidean {
            pulses: 8,
            steps: 8,
            rotation: 7,
        }
    );

    // 3. PatternDeckView projects SeededValues(Degrees) and derived Values(Degrees) as Degrees.
    app.apply(Action::CreatePattern {
        name: "SeedDeg".into(),
        kind: PatternKind::SeededValues {
            unit: ValueUnit::Degrees,
            period: 16,
            seed: 42,
            min: -4.0,
            max: 4.0,
        },
    })
    .unwrap();
    let seed_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "SeedDeg")
        .unwrap()
        .id;
    app.selected_pattern = Some(seed_id);
    let pview = pattern_view(&mut app);
    assert!(!pview.editable_literal);
    assert!(!pview.is_placement_scope);
    match pview.content {
        PatternContentView::Values {
            unit,
            mode,
            cursor_authored,
            ..
        } => {
            assert_eq!(unit, ValueUnit::Degrees);
            assert_eq!(mode, ValueMode::Hold);
            assert!(!cursor_authored);
        }
        other => panic!("expected Values view for SeededValues(Degrees), got {other:?}"),
    }

    app.apply(Action::CreatePattern {
        name: "ShiftedDeg".into(),
        kind: PatternKind::Shift {
            source: seed_id,
            steps: 2,
        },
    })
    .unwrap();
    let shifted_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "ShiftedDeg")
        .unwrap()
        .id;
    app.selected_pattern = Some(shifted_id);
    let pview2 = pattern_view(&mut app);
    assert!(!pview2.editable_literal);
    assert!(!pview2.is_placement_scope);
    match pview2.content {
        PatternContentView::Values {
            unit,
            cursor_authored,
            ..
        } => {
            assert_eq!(unit, ValueUnit::Degrees);
            assert!(!cursor_authored);
        }
        other => panic!("expected Values view for shifted Degrees, got {other:?}"),
    }
}

#[test]
fn typed_mixer_actions_delete_fx_or_macro_and_update_duck() {
    let mut app = demo_app();

    // 1. Typed mixer Actions: CreateChannel, RouteInstrument, MoveEffect (JSON Request), DeleteEffect, and ClearMacro.
    app.apply(Action::CreateChannel {
        name: "SubBus".into(),
        kind: ChannelKind::Group,
    })
    .unwrap();
    app.apply(Action::CreateChannel {
        name: "AltAudio".into(),
        kind: ChannelKind::Audio,
    })
    .unwrap();
    let bus_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "SubBus")
        .unwrap()
        .id;
    let alt_audio_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "AltAudio")
        .unwrap()
        .id;
    let inst_id = app.project().instruments[0].id;
    app.apply(Action::RouteInstrument {
        instrument: inst_id,
        channel: alt_audio_id,
    })
    .unwrap();
    assert_eq!(app.instrument(inst_id).unwrap().channel, alt_audio_id);

    app.apply(Action::AddEffect {
        channel: ChannelRef::Master,
        kind: "drive".into(),
    })
    .unwrap();
    let fx_id = app.project().mixer.master.inserts.last().unwrap().id;
    let (reply, _) = app.execute_request(Request {
        id: Some("mv".into()),
        expected_revision: None,
        compact: false,
        action: Action::MoveEffect {
            device: fx_id,
            channel: ChannelRef::Channel(bus_id),
            position: 0,
        },
    });
    assert_eq!(reply["ok"], true);
    assert!(app
        .channel(bus_id)
        .unwrap()
        .inserts
        .iter()
        .any(|d| d.id == fx_id));

    app.apply(Action::DeleteEffect { device: fx_id }).unwrap();
    assert!(app.effect(fx_id).is_none());
    app.apply(Action::Undo).unwrap();
    assert!(app.effect(fx_id).is_some());

    app.apply(Action::DeleteEffect { device: fx_id }).unwrap();
    assert!(app.effect(fx_id).is_none());

    app.apply(Action::RenameMacro {
        index: 0,
        name: "FilterSweep".into(),
    })
    .unwrap();
    assert!(app.project().macro_control(0).is_some());
    app.apply(Action::ClearMacro { index: 0 }).unwrap();
    assert!(app.project().macro_control(0).is_none());

    // 2. CreateDuck + UpdateDuck edits an existing duck in-place cleanly.
    let src_part = app.project().parts[0].id;
    let dst_ch = ChannelRef::Channel(app.project().mixer.channels[1].id);
    let ducks_before = app.project().ducks.len();
    app.apply(Action::CreateDuck {
        name: "PumpA".into(),
        source_part: src_part,
        target: dst_ch,
        depth: 0.5,
        recovery_ms: 120.0,
    })
    .unwrap();
    assert_eq!(app.project().ducks.len(), ducks_before + 1);
    let duck_id = app.project().ducks.last().unwrap().id;
    app.apply(Action::UpdateDuck {
        duck: duck_id,
        name: None,
        source_part: None,
        target: None,
        depth: Some(0.85),
        recovery_ms: Some(200.0),
    })
    .unwrap();
    assert_eq!(app.project().ducks.len(), ducks_before + 1);
    let updated_duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert!((updated_duck.depth - 0.85).abs() < 1e-4);
    assert!((updated_duck.recovery_ms - 200.0).abs() < 1e-4);
}

#[test]
fn clip_meter_clearing_via_c_tc_and_palette_plus_count_row_status() {
    let mut app = demo_app();
    app.press_keys(["g", "m"]).unwrap();
    let ch0 = app.selected_channel;

    // 1. `C` in Mixer clears focused channel's peak/clip hold.
    let out = app.press_keys(["C"]).unwrap();
    assert_eq!(out.last().unwrap().clear_mixer_meters, Some(Some(ch0)));

    // 2. Count prefix in Mixer advertises `j/k row` (matching the vertical detail stack).
    app.press_keys(["3"]).unwrap();
    assert!(
        app.status.contains("j/k row"),
        "expected 'j/k row' in Mixer count status, got: {}",
        app.status
    );
    app.press_keys(["Esc"]).unwrap();

    // 3. `C` in `Detail::Channel` clears that channel's peak/clip hold.
    app.press_keys(["o"]).unwrap();
    assert_eq!(app.detail, Detail::Channel(ch0));
    let out_detail = app.press_keys(["C"]).unwrap();
    assert_eq!(
        out_detail.last().unwrap().clear_mixer_meters,
        Some(Some(ch0))
    );

    // 4. `tC` (Transport prefix) globally clears all clipped meters from any deck.
    app.press_keys(["g", "a"]).unwrap();
    let out_global = app.press_keys(["t", "C"]).unwrap();
    assert_eq!(out_global.last().unwrap().clear_mixer_meters, Some(None));

    // 5. Fuzzy Action Palette exposes "Clear Clipped Meters" and executes global clear.
    app.press_keys([cadence_app::KeyStep::text(":Clear Clipped Meters")])
        .unwrap();
    let pv = app.palette_view().expect("palette open");
    assert!(
        pv.items.iter().any(|i| i.label == "Clear Clipped Meters"),
        "Palette must include 'Clear Clipped Meters'"
    );
    let out_pal = app.press_keys(["Enter"]).unwrap();
    assert_eq!(out_pal.last().unwrap().clear_mixer_meters, Some(None));
}

#[test]
fn effect_rename_action_shortcuts_and_commands() {
    let mut app = demo_app();
    let ch0_id = app.project().mixer.channels[0].id;
    let ch0 = ChannelRef::Channel(ch0_id);
    app.apply(Action::SelectChannel { channel: ch0 }).unwrap();
    app.apply(Action::AddEffect {
        channel: ch0,
        kind: "eq".into(),
    })
    .unwrap();
    let fx_id = app.channel(ch0_id).unwrap().inserts.last().unwrap().id;
    let orig_name = app.effect(fx_id).unwrap().1.name.clone();

    // 1. Direct Action::RenameEffect + Undo / Redo + validation.
    app.apply(Action::RenameEffect {
        device: fx_id,
        name: "  Vocal Sculpt  ".into(),
    })
    .unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, "Vocal Sculpt");
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, orig_name);
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, "Vocal Sculpt");
    assert!(app
        .apply(Action::RenameEffect {
            device: fx_id,
            name: "   ".into(),
        })
        .is_err());
    assert!(app
        .apply(Action::RenameEffect {
            device: fx_id,
            name: "x".repeat(81),
        })
        .is_err());

    // 2. `r` in Detail::Effect opens WorkflowKind::RenameEffect.
    app.open_effect(fx_id).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("rWarm EQ"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, "Warm EQ");

    // 4. `r` on focused MixerSlot::Insert in gm renames that effect.
    app.apply(Action::SelectChannel { channel: ch0 }).unwrap();
    app.press_keys(["g", "m"]).unwrap();
    let insert_idx = app
        .channel(ch0_id)
        .unwrap()
        .inserts
        .iter()
        .position(|d| d.id == fx_id)
        .unwrap();
    app.view_state.mixer_slot = cadence_app::MixerSlot::Insert(insert_idx);
    app.press_keys([
        cadence_app::KeyStep::text("rPunch EQ"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, "Punch EQ");

    // 5. `r` on focused ControlTarget::Effect in Detail::Channel renames that effect.
    app.press_keys(["o"]).unwrap();
    let fx_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx_id))
        .expect("Effect row in Detail::Channel");
    app.control_cursor = fx_row;
    app.press_keys([
        cadence_app::KeyStep::text("rFinal EQ"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, "Final EQ");
}

#[test]
fn effect_bypass_and_move_symmetry_across_mixer_and_channel_detail() {
    let mut app = demo_app();
    let ch0_id = app.project().mixer.channels[0].id;
    let ch0 = ChannelRef::Channel(ch0_id);
    app.apply(Action::SelectChannel { channel: ch0 }).unwrap();
    app.apply(Action::AddEffect {
        channel: ch0,
        kind: "drive".into(),
    })
    .unwrap();
    let fx_id = app.channel(ch0_id).unwrap().inserts.last().unwrap().id;
    let insert_idx = app.channel(ch0_id).unwrap().inserts.len() - 1;

    // 1. Mixer `gm`: `b` toggles bypass (and ignores repeat); `v` opens MoveEffect.
    app.apply(Action::SelectChannel { channel: ch0 }).unwrap();
    app.press_keys(["g", "m"]).unwrap();
    app.view_state.mixer_slot = cadence_app::MixerSlot::Insert(insert_idx);
    assert!(!app.effect(fx_id).unwrap().1.bypassed);
    app.press_keys(["b"]).unwrap();
    assert!(app.effect(fx_id).unwrap().1.bypassed);
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('b'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    assert!(
        app.effect(fx_id).unwrap().1.bypassed,
        "key repeat on `b` must not flutter bypass state"
    );
    app.press_keys(["v"]).unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    app.press_keys(["Esc"]).unwrap();

    // 2. Detail::Channel: `b` toggles bypass on focused ControlTarget::Effect, `v` opens MoveEffect,
    //    and `b` still jumps control group backward on non-Effect rows!
    app.press_keys(["o"]).unwrap();
    assert_eq!(app.detail, Detail::Channel(ch0));
    let fx_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx_id))
        .expect("Effect row");
    app.control_cursor = fx_row;
    app.press_keys(["b"]).unwrap();
    assert!(!app.effect(fx_id).unwrap().1.bypassed);
    app.press_keys(["v"]).unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    app.press_keys(["Esc"]).unwrap();

    // Verify `b` jumps backward on non-Effect controls (e.g. from ROUTING -> STRIP).
    let routing_row = app
        .control_descriptors()
        .iter()
        .position(|c| c.group == "ROUTING")
        .expect("ROUTING row");
    app.control_cursor = routing_row;
    app.press_keys(["b"]).unwrap();
    assert_eq!(app.control_descriptors()[app.control_cursor].group, "STRIP");
}

#[test]
fn synthetic_macro_and_mod_sends_are_focusable_learnable_and_materialize() {
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::{
        Modulation, ModulationTarget, Pattern, PatternKind, ValuePoint, ValueUnit,
    };
    use cadence_core::midi_map::MidiTarget;
    use cadence_core::params::ValueMode;

    let mut project = Project::demo();
    let ch0_id = project.mixer.channels[0].id;
    let ch0_ref = ChannelRef::Channel(ch0_id);
    project.mixer.channels[0].sends.clear();

    // Create two fresh Return channels with NO explicit ChannelSend on ch0.
    let ret_macro_id = project.max_id() + 1;
    let ret_mod_id = project.max_id() + 2;
    project
        .mixer
        .channels
        .push(cadence_core::mixer::Channel::new(
            ret_macro_id,
            ChannelKind::Return,
            "MacroVerb",
        ));
    project
        .mixer
        .channels
        .push(cadence_core::mixer::Channel::new(
            ret_mod_id,
            ChannelKind::Return,
            "ModDelay",
        ));

    // Bind Macro 1 to ch0 -> MacroVerb (synthetic Macro-only send).
    project.macros.push(MacroControl {
        index: 0,
        name: "VerbSend".into(),
        value: 0.4,
        bindings: vec![MacroBinding::new(
            ParamAddress::Send {
                channel: ch0_ref,
                target: ret_macro_id,
            },
            0.0,
            0.8,
        )],
    });

    // Bind global Modulation to ch0 -> ModDelay (synthetic Mod-only send).
    let pat_id = project.max_id() + 3;
    project.patterns.push(Pattern {
        id: pat_id,
        name: "DelayThrow".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    });
    let mod_id = project.max_id() + 4;
    project.modulations.push(Modulation {
        id: mod_id,
        name: "ThrowMod".into(),
        pattern: pat_id,
        target: ModulationTarget::Send {
            channel: ch0_ref,
            target: ret_mod_id,
        },
    });

    let mut app = App::new_in_memory(project, "synthetic-sends.json".into()).unwrap();
    app.apply(Action::SelectChannel { channel: ch0_ref })
        .unwrap();
    app.press_keys(["g", "m"]).unwrap();

    // 1. Both synthetic sends appear in `mixer_slots_for` (Return channel still omits Output).
    let slots = app.mixer_slots_for(ch0_ref);
    assert!(slots.contains(&cadence_app::MixerSlot::Send(0)));
    assert!(slots.contains(&cadence_app::MixerSlot::Send(1)));
    assert!(!app
        .mixer_slots_for(ChannelRef::Channel(ret_macro_id))
        .contains(&cadence_app::MixerSlot::Output));

    // 2. Focus synthetic Mod-only send (index 1) in gm: MIDI-learnable via `M`!
    app.view_state.mixer_slot = cadence_app::MixerSlot::Send(1);
    let learn = app.learn_target_from_focus().expect("MIDI learn target");
    assert_eq!(
        learn.0,
        MidiTarget::Param {
            address: ParamAddress::Send {
                channel: ch0_ref,
                target: ret_mod_id,
            },
        }
    );

    // 3. A curve drives the Mod-only send, so nudging it in Mode::Edit rides it with a live value:
    //    no ChannelSend is written and the focus stays where it is. Backspace resets/releases it.
    let throw = ModulationTarget::Send {
        channel: ch0_ref,
        target: ret_mod_id,
    };
    let revision = app.revision();
    assert!(app.channel(ch0_id).unwrap().sends.is_empty());
    app.press_keys(["e", "l"]).unwrap();
    assert_eq!(app.live.live_value(throw), Some(0.52));
    assert!(app.channel(ch0_id).unwrap().sends.is_empty());
    assert_eq!(app.revision(), revision);
    assert_eq!(app.view_state.mixer_slot, cadence_app::MixerSlot::Send(1));
    app.press_keys(["Backspace", "Esc"]).unwrap();
    assert_eq!(app.live.live_value(throw), None);

    //    Writing that send materializes an explicit ChannelSend AND re-anchors `mixer_slot`
    //    to the newly materialized send (which moved to index 0)!
    app.apply(Action::SetParam {
        address: ParamAddress::Send {
            channel: ch0_ref,
            target: ret_mod_id,
        },
        value: 0.01,
    })
    .unwrap();
    let sends = &app.channel(ch0_id).unwrap().sends;
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].target, ret_mod_id);
    assert!((sends[0].amount - 0.01).abs() < 1e-4);
    assert_eq!(
        app.view_state.mixer_slot,
        cadence_app::MixerSlot::Send(0),
        "focus must follow materialized send when it shifts into explicit sends"
    );

    // 4. Open Detail::Channel: synthetic Macro-only send is visible, MIDI-learnable, and materializes via Enter!
    app.press_keys(["o"]).unwrap();
    let macro_send_addr = ParamAddress::Send {
        channel: ch0_ref,
        target: ret_macro_id,
    };
    let send_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Param(a) if a == macro_send_addr))
        .expect("Macro-only synthetic send in Detail::Channel");
    app.control_cursor = send_row;
    let detail_learn = app
        .learn_target_from_focus()
        .expect("MIDI learn target in Detail::Channel");
    assert_eq!(
        detail_learn.0,
        MidiTarget::Param {
            address: macro_send_addr
        }
    );
    app.press_keys(["Enter", "3", "5", "%", "Enter"]).unwrap();
    let materialized = app
        .channel(ch0_id)
        .unwrap()
        .sends
        .iter()
        .find(|s| s.target == ret_macro_id)
        .expect("Macro-only send materialized");
    assert!((materialized.amount - 0.35).abs() < 1e-4);
}

#[test]
fn filter_env_source_picker_includes_long_patterns_and_gs_jumps_to_pattern() {
    use cadence_core::mixer::{EffectKind, FilterPatch};

    let mut app = empty_app();
    app.apply(Action::CreatePattern {
        name: "HarmDeg".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 8,
                    value: 2.0,
                },
            ],
        },
    })
    .unwrap();
    app.apply(Action::CreatePattern {
        name: "LongSweep".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Normalized,
            period: 128,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.1,
                },
                ValuePoint {
                    step: 64,
                    value: 0.9,
                },
            ],
        },
    })
    .unwrap();
    let long_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "LongSweep")
        .unwrap()
        .id;

    app.apply(Action::AddEffect {
        channel: ChannelRef::Master,
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.project().mixer.master.inserts[0].id;
    assert_eq!(app.detail, Detail::Effect(fx_id));

    let src_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::FilterEnvSource(id) if id == fx_id))
        .expect("FilterEnvSource row");
    app.control_cursor = src_row;

    // 1. Pressing `gs` while on Groove Bank keeps us on Filter with an informative status.
    app.press_keys(["g", "s"]).unwrap();
    assert_eq!(app.detail, Detail::Effect(fx_id));
    assert!(app.status.contains("Groove Bank"));

    // 2. Pressing `Enter` opens searchable Picker containing LongSweep (period 128) and excluding HarmDeg.
    app.press_keys(["Enter"]).unwrap();
    let pv = app.picker_view().expect("Filter env source picker open");
    assert!(pv.items.iter().any(|(name, _, _)| name == "Groove Bank"));
    assert!(
        pv.items.iter().any(|(name, _, _)| name == "LongSweep"),
        "Filter env picker must include period > 64 patterns matching :param source"
    );
    assert!(
        !pv.items.iter().any(|(name, _, _)| name == "HarmDeg"),
        "Filter env picker must exclude Values(Degrees) patterns"
    );

    // Filter with `/Long<Enter>` then select with `<Enter>`.
    app.press_keys([
        cadence_app::KeyStep::text("/Long"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let EffectKind::Filter(FilterPatch { env_pattern_id, .. }) = app.effect(fx_id).unwrap().1.kind
    else {
        panic!("expected Filter");
    };
    assert_eq!(env_pattern_id, Some(long_id));

    // 3. Pressing `gs` from Detail::Effect jumps directly to the linked LongSweep pattern!
    app.press_keys(["g", "s"]).unwrap();
    assert_eq!(app.selected_pattern, Some(long_id));
}

#[test]
fn channel_output_picker_and_duck_exact_value_input_and_r_edit() {
    let mut app = demo_app();
    let ch0_id = app.project().mixer.channels[0].id;
    let ch0_ref = ChannelRef::Channel(ch0_id);
    app.apply(Action::CreateChannel {
        name: "SubBus".into(),
        kind: ChannelKind::Group,
    })
    .unwrap();
    let bus_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "SubBus")
        .unwrap()
        .id;

    // 1. `Enter` on Detail::Channel Output opens the bus route picker directly.
    app.press_keys(["g", "m"]).unwrap();
    app.apply(Action::SelectChannel { channel: ch0_ref })
        .unwrap();
    app.press_keys(["o"]).unwrap();
    let out_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::ChannelOutput(id) if id == ch0_id))
        .expect("ChannelOutput control");
    app.control_cursor = out_row;
    app.press_keys(["Enter"]).unwrap();
    let pv = app.picker_view().expect("bus route picker open");
    assert!(pv.items.iter().any(|(name, _, _)| name == "SubBus"));
    app.press_keys([
        cadence_app::KeyStep::text("/SubBus"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.channel(ch0_id).unwrap().output,
        ChannelRef::Channel(bus_id)
    );

    // 2. Create a Duck on ch0 and test exact ValueInput on DuckDepth & DuckRecovery in Detail::Channel.
    let src_part = app.project().parts[0].id;
    app.apply(Action::CreateDuck {
        name: "Pump".into(),
        source_part: src_part,
        target: ch0_ref,
        depth: 0.4,
        recovery_ms: 100.0,
    })
    .unwrap();
    let duck_id = app.project().ducks.last().unwrap().id;

    let depth_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::DuckDepth(id) if id == duck_id))
        .expect("DuckDepth control");
    app.control_cursor = depth_row;
    app.press_keys(["Enter", "7", "2", "%", "Enter"]).unwrap();
    let duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert!((duck.depth - 0.72).abs() < 1e-4);

    let rec_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::DuckRecovery(id) if id == duck_id))
        .expect("DuckRecovery control");
    app.control_cursor = rec_row;
    app.press_keys([
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("320ms"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert!((duck.recovery_ms - 320.0).abs() < 1e-3);

    // 3. In Mixer `gm`, `Enter` on MixerSlot::Duck opens exact DuckDepth ValueInput, and `r` opens EditDuck!
    app.apply(Action::SelectChannel { channel: ch0_ref })
        .unwrap();
    app.press_keys(["g", "m"]).unwrap();
    let duck_idx = app
        .project()
        .ducks
        .iter()
        .filter(|d| d.target == ch0_ref)
        .position(|d| d.id == duck_id)
        .unwrap();
    app.view_state.mixer_slot = cadence_app::MixerSlot::Duck(duck_idx);
    app.press_keys(["Enter", "5", "5", "%", "Enter"]).unwrap();
    let duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert!((duck.depth - 0.55).abs() < 1e-4);

    app.press_keys([
        cadence_app::KeyStep::text("rPumpEdited"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let duck = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap();
    assert_eq!(duck.name, "PumpEdited");
    assert!((duck.depth - 0.68).abs() < 1e-4);
    assert!((duck.recovery_ms - 210.0).abs() < 1e-3);
}

#[test]
fn derivation_parameters_show_on_headers_and_chips_and_nudge_in_place() {
    let mut app = empty_app();
    app.apply(Action::CreatePattern {
        name: "Hats".into(),
        kind: PatternKind::Notes {
            steps: note_steps(&[Some(1), None, Some(1), None]),
        },
    })
    .unwrap();
    let hats = app.selected_pattern.unwrap();
    app.apply(Action::CreatePattern {
        name: "Loose".into(),
        kind: PatternKind::Chance {
            source: hats,
            probability: 0.70,
            seed: 1,
        },
    })
    .unwrap();
    let loose = app.selected_pattern.unwrap();

    // The header names the parameter, Normal hints advertise `e edit`, and Mode::Edit hints offer `h/l H/L parameter`.
    assert_eq!(pattern_view(&mut app).kind_label, "Chance 70%");
    assert!(app
        .frame_view(&AudioSnapshot::default(), "ready")
        .chrome
        .hints
        .iter()
        .any(|(keys, what)| keys == "e" && what == "edit"));
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert!(app
        .frame_view(&AudioSnapshot::default(), "ready")
        .chrome
        .hints
        .iter()
        .any(|(keys, what)| keys == "h/l H/L" && what == "parameter"));

    // `h` moves it one fine step down; held repeats join the same undo entry.
    let key = |app: &mut App, c: char, kind: KeyEventKind| {
        app.handle_key(KeyEvent::new_with_kind(
            KeyCode::Char(c),
            KeyModifiers::NONE,
            kind,
        ))
        .unwrap()
    };
    key(&mut app, 'h', KeyEventKind::Press);
    key(&mut app, 'h', KeyEventKind::Repeat);
    key(&mut app, 'h', KeyEventKind::Repeat);
    let probability = |app: &App| match app.pattern(loose).unwrap().kind {
        PatternKind::Chance { probability, .. } => probability,
        ref other => panic!("expected Chance, got {other:?}"),
    };
    assert!((probability(&app) - 0.55).abs() < 1e-6);
    assert_eq!(pattern_view(&mut app).kind_label, "Chance 55%");
    app.press_keys(["u"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert!((probability(&app) - 0.70).abs() < 1e-6);

    // `L` is the coarse step up, and the parameter stops at its bound.
    key(&mut app, 'L', KeyEventKind::Press);
    assert!((probability(&app) - 0.85).abs() < 1e-6);
    key(&mut app, 'L', KeyEventKind::Press);
    key(&mut app, 'L', KeyEventKind::Press);
    assert!((probability(&app) - 1.0).abs() < 1e-6);
    let revision = app.revision();
    key(&mut app, 'L', KeyEventKind::Press);
    assert_eq!(
        app.revision(),
        revision,
        "a nudge at the bound changes nothing"
    );
    app.press_keys(["Esc"]).unwrap();

    // A pattern that uses it shows the parameter on its source chip.
    app.apply(Action::CreatePattern {
        name: "Kit".into(),
        kind: PatternKind::Stack {
            parts: vec![loose, hats],
        },
    })
    .unwrap();
    let kit = pattern_view(&mut app);
    assert_eq!(kit.kind_label, "Stack");
    assert_eq!(kit.sources[0].name, "Loose");
    assert_eq!(kit.sources[0].kind_label, "Chance 100%");
    assert_eq!(kit.sources[1].kind_label, "Notes");

    // Kinds without a scalar parameter omit `e edit` in Normal hints and ignore adjust keys in Edit.
    assert!(!app
        .frame_view(&AudioSnapshot::default(), "ready")
        .chrome
        .hints
        .iter()
        .any(|(keys, what)| keys == "e" && what == "edit"));
    app.press_keys(["e"]).unwrap();
    let revision = app.revision();
    key(&mut app, 'l', KeyEventKind::Press);
    assert_eq!(app.revision(), revision);
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn derived_pattern_redefinition_updates_in_place_with_undo_and_cycle_rejection() {
    let mut app = empty_app();
    app.apply(Action::CreatePattern {
        name: "Hats".into(),
        kind: PatternKind::Notes {
            steps: note_steps(&[Some(1), None, Some(1), None]),
        },
    })
    .unwrap();
    let hats = app.selected_pattern.unwrap();
    app.apply(Action::CreatePattern {
        name: "Fast".into(),
        kind: PatternKind::TimeScale {
            source: hats,
            num: 2,
            den: 1,
        },
    })
    .unwrap();
    let fast = app.selected_pattern.unwrap();
    app.apply(Action::CreatePattern {
        name: "Kit".into(),
        kind: PatternKind::Stack {
            parts: vec![fast, hats],
        },
    })
    .unwrap();
    let kit = app.selected_pattern.unwrap();
    let count = app.project().patterns.len();

    // Redefining a derived pattern in place via Edit::PutPattern preserves ID and downstream consumers.
    let mut updated = app.pattern(fast).unwrap().clone();
    updated.kind = PatternKind::TimeScale {
        source: hats,
        num: 3,
        den: 1,
    };
    app.apply(Action::Edit {
        edit: Edit::PutPattern { pattern: updated },
    })
    .unwrap();
    assert_eq!(app.project().patterns.len(), count);
    assert_eq!(
        app.pattern(fast).unwrap().kind,
        PatternKind::TimeScale {
            source: hats,
            num: 3,
            den: 1
        }
    );
    assert_eq!(
        app.pattern(kit).unwrap().kind,
        PatternKind::Stack {
            parts: vec![fast, hats]
        }
    );

    // The operation itself may change and undo cleanly.
    let mut chance = app.pattern(fast).unwrap().clone();
    chance.kind = PatternKind::Chance {
        source: hats,
        probability: 0.5,
        seed: 1,
    };
    app.apply(Action::Edit {
        edit: Edit::PutPattern { pattern: chance },
    })
    .unwrap();
    assert!(matches!(
        app.pattern(fast).unwrap().kind,
        PatternKind::Chance { source, .. } if source == hats
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        app.pattern(fast).unwrap().kind,
        PatternKind::TimeScale { num: 3, .. }
    ));

    // A redefinition that would make the pattern depend on itself is refused and changes nothing.
    let mut cyclic = app.pattern(fast).unwrap().clone();
    cyclic.kind = PatternKind::Stack {
        parts: vec![kit, hats],
    };
    assert!(app
        .apply(Action::Edit {
            edit: Edit::PutPattern { pattern: cyclic },
        })
        .is_err());
    assert!(matches!(
        app.pattern(fast).unwrap().kind,
        PatternKind::TimeScale { num: 3, .. }
    ));
}

#[test]
fn rebind_picker_lists_related_patterns_first_and_the_bank_marks_unused_material() {
    let mut app = empty_app();
    app.apply(Action::CreatePattern {
        name: "Other".into(),
        kind: PatternKind::Notes {
            steps: note_steps(&[Some(1), None, None, None]),
        },
    })
    .unwrap();
    app.apply(Action::PlacedPart {
        name: "Pad".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        notes: note_steps(&[Some(1), None, Some(3), None]),
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let pad_motif = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "Pad motif")
        .unwrap()
        .id;
    app.apply(Action::CreatePattern {
        name: "PadSwing".into(),
        kind: PatternKind::Swing {
            source: pad_motif,
            amount: 0.30,
        },
    })
    .unwrap();

    // Nothing points at the new derivation yet, and the Bank says so.
    app.press_keys(["g", "b"]).unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    let bank = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Bank(b) => Some(b),
            _ => None,
        })
        .expect("Bank deck visible after gb");
    let unused = |name: &str| {
        bank.patterns
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .unused
    };
    assert!(unused("PadSwing"));
    assert!(unused("Other"));
    assert!(!unused("Pad motif"));

    // Rebinding the part: the pattern it plays comes first, then what derives from it.
    app.press_keys(["g", "a", "Enter", "Enter", "r"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    let picker = match app.frame_view(&AudioSnapshot::default(), "ready").overlay {
        Some(OverlayView::Picker(p)) => p,
        other => panic!("expected the rebind picker, got {other:?}"),
    };
    let names: Vec<&str> = picker
        .items
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    assert_eq!(names, ["Pad motif", "PadSwing", "Other"]);
    assert_eq!(picker.items[1].1, "Swing 30% · from Pad motif");

    // Choosing it connects the derivation, and the Bank mark goes away.
    app.press_keys(["j", "Enter"]).unwrap();
    let part = app
        .project()
        .parts
        .iter()
        .find(|p| p.name == "Pad")
        .unwrap();
    assert_ne!(part.pattern, pad_motif);
    assert!(app.project().consumers(part.pattern).len() == 1);
}

#[test]
fn clipboard_empty_cell_notes_arrange_paste_status_fader_db_confirm_esc_step_jump_pickup_and_links()
{
    use cadence_core::material::{Item, Placement, Section, SectionInstance};

    let mut app = empty_app();

    // 1. Notes clipboard empty-cell vs occupied-cell `p` + `P` and Arrange paste status.
    let mut bar1_notes = vec![None; 32];
    bar1_notes[0] = Some(1);
    bar1_notes[2] = Some(3);
    bar1_notes[4] = Some(5);
    app.apply(Action::PlacedPart {
        name: "Pad".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        notes: note_steps(&bar1_notes),
        start_step: 0,
        length_steps: Some(32),
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let pat_id = app.project().parts[0].pattern;
    app.apply(Action::SelectPattern { pattern: pat_id })
        .unwrap();
    app.cursor = 0;
    app.press_keys(["4", "y"]).unwrap();
    // Moving to empty bar-2 downbeat (0-based step 16 = step 17) and pressing `p` lands at step 17!
    app.cursor = 16;
    app.press_keys(["p"]).unwrap();
    assert_eq!(app.cursor, 16);
    assert_eq!(app.status, "Pasted 4 note steps at step 17");
    if let PatternKind::Notes { steps } = &app.pattern(pat_id).unwrap().kind {
        assert!(steps[16].active && steps[16].pitch == Pitch::degree(1));
        assert!(steps[18].active && steps[18].pitch == Pitch::degree(3));
        assert!(!steps[17].active);
    } else {
        panic!("expected Notes pattern");
    }
    // Pressing `p` while on occupied step 16 advances to step 17 and pastes after.
    app.cursor = 0;
    app.press_keys(["y"]).unwrap();
    app.cursor = 16;
    app.press_keys(["p"]).unwrap();
    assert_eq!(app.cursor, 17);
    assert_eq!(app.status, "Pasted note step at step 18");
    if let PatternKind::Notes { steps } = &app.pattern(pat_id).unwrap().kind {
        assert!(steps[17].active && steps[17].pitch == Pitch::degree(1));
    }
    // `P` always overwrites at the cursor even when occupied.
    app.cursor = 2;
    app.press_keys(["y"]).unwrap();
    app.cursor = 16;
    app.press_keys(["P"]).unwrap();
    assert_eq!(app.cursor, 16);
    if let PatternKind::Notes { steps } = &app.pattern(pat_id).unwrap().kind {
        assert!(steps[16].active && steps[16].pitch == Pitch::degree(3));
    }

    // 2. `w`/`b` point jump omits "navigation only" in Mode::Edit and includes it in Mode::Normal.
    app.cursor = 0;
    app.press_keys(["w"]).unwrap();
    assert!(
        app.status.contains("navigation only"),
        "Normal mode point jump must note navigation-only, got: {}",
        app.status
    );
    app.press_keys(["e", "w"]).unwrap();
    assert!(
        !app.status.contains("navigation only") && app.status.contains("Step "),
        "Edit mode point jump must omit navigation-only, got: {}",
        app.status
    );
    app.press_keys(["Esc"]).unwrap();

    // 3. Arrange placement paste sets an informative label rather than "Committed musical transaction".
    app.press_keys(["g", "a"]).unwrap();
    app.press_keys(["y", "p"]).unwrap();
    assert_eq!(app.status, "Pasted 'Pad' at bar 3");

    // 4. Mixer Fader status formats gain with a single `"dB"` unit (never `"dB dB"`).
    app.press_keys(["g", "m"]).unwrap();
    app.press_keys(["j", "k"]).unwrap(); // Pan -> Fader
    assert!(
        app.status.contains("Fader") && app.status.contains("dB") && !app.status.contains("dB dB"),
        "Mixer Fader status must not duplicate dB unit: {}",
        app.status
    );

    // 5. Dynamic Link Menu picker count (`1–{count}`, never hardcoded `1–9` when fewer items exist).
    app.press_keys(["&"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    let link_items = app.picker_view().expect("link menu picker").items.len();
    assert!(
        (2..9).contains(&link_items),
        "expected 2..9 link menu items on Fader to exercise dynamic count, got {link_items}"
    );
    let expected_token = format!("1–{link_items} / Enter");
    assert!(
        app.status.contains(&expected_token),
        "Link menu status must report dynamic count '{expected_token}' for {link_items} items, got: {}",
        app.status
    );
    app.press_keys(["Esc"]).unwrap();

    // 6. `Esc` out of `Mode::Confirm` clears stale confirmation prompt to `"Cancelled"`.
    app.press_keys(["g", "a", "X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert_eq!(app.status, "Cancelled");

    // 7. `PlacementStart` ValueInput preserves bar-1 negative pickup and shows section/pickup preview.
    let mut project = Project::demo();
    project.sections.clear();
    project.instances.clear();
    let lane_id = project.lanes[0].id;
    let part_id = project.parts[0].id;
    let base_id = project.max_id() + 1;
    let section_id = base_id;
    let instance_id = base_id + 1;
    let pickup_id = base_id + 2;
    let mut section = Section::new(section_id, "Chorus", 32);
    section.items.push(Item::Play {
        lane: lane_id,
        placement: Placement::new(pickup_id, part_id, -4, 24),
    });
    project.sections.push(section);
    project
        .instances
        .push(SectionInstance::new(instance_id, section_id, 0));
    let mut pickup_app =
        App::new_in_memory(project, "/tmp/pickup-value-input.json".into()).expect("init app");
    pickup_app
        .apply(Action::SelectPlacement {
            placement: pickup_id,
        })
        .unwrap();
    let start_idx = pickup_app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::PlacementStart(_)))
        .expect("Starts control");
    pickup_app.control_cursor = start_idx;
    pickup_app.press_keys(["Enter"]).unwrap();
    let view = pickup_app.value_input_view().expect("PlacementStart modal");
    assert_eq!(
        view.current_display, "4 steps before bar 1 (-4 steps before Chorus)",
        "bar-1 negative pickup must not clamp to Bar 1"
    );
    // Typing bar 1 previews section-relative context `(Chorus bar 1)`.
    pickup_app.press_keys(["1"]).unwrap();
    let preview_view = pickup_app
        .value_input_view()
        .expect("PlacementStart preview");
    assert_eq!(
        preview_view.live_preview.as_deref(),
        Some("bar 1 · step 1 (Chorus bar 1)")
    );
    pickup_app.press_keys(["Esc"]).unwrap();
}
