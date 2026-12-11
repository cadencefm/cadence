//! Integration tests for Node authoring across all `NodeBody` and `TransformOp` variants,
//! Rhythm/Values clipboard & `SetValueMode`, `ResizeNode` guards, and complete
//! Mixer/Section/Lane/Placement/LiveTiming workflows.
use super::common::{demo_app, empty_app};
use cadence_app::pointer::PointerOp;
use cadence_app::view::{DeckView, OverlayView, PatternContentView, PatternDeckView};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    Action, App, ControlTarget, Detail, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, PlacedSound,
    Request,
};
use cadence_core::material::{
    ArpMode, Boundary, Edit, EditTiming, Node, NodeBody, NodeType, NodeValue, PhaseMode, Project,
    TransformOp, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::{ChannelKind, ChannelRef, EffectParam};
use cadence_core::music::{ChordTone, NoteEvent, Pitch};
use cadence_core::params::{ParamAddress, ValueMode};
use cadence_core::rack::RackTemplate;
use cadence_core::runtime::AudioSnapshot;
use std::collections::HashSet;

fn note_events(degrees: &[Option<i16>]) -> Vec<NoteEvent> {
    degrees
        .iter()
        .enumerate()
        .filter_map(|(step, deg)| deg.map(|d| NoteEvent::degree(step as u32, d)))
        .collect()
}

fn pattern_view(app: &mut App) -> PatternDeckView {
    app.press_keys(["2"]).unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    frame
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("Pattern deck visible after 2")
}

fn node_body_tag(body: &NodeBody) -> &'static str {
    match body {
        NodeBody::Notes { .. } => "Notes",
        NodeBody::Rhythm { .. } => "Rhythm",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            ..
        } => "Values(Degrees)",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            ..
        } => "Values(Normalized)",
        NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            ..
        } => "SeededValues(Normalized)",
        NodeBody::SeededValues {
            unit: ValueUnit::Degrees,
            ..
        } => "SeededValues(Degrees)",
        NodeBody::Euclidean { .. } => "Euclidean",
        NodeBody::Variation { .. } => "Variation",
        NodeBody::Apply { op, .. } => match op {
            TransformOp::Follow => "Follow",
            TransformOp::Mask => "Mask",
            TransformOp::Transpose { .. } => "Transpose",
            TransformOp::Velocity { .. } => "Velocity",
            TransformOp::Shape => "Shape",
            TransformOp::Control { .. } => "Control",
            TransformOp::NotesFromValues { .. } => "NotesFromValues",
            TransformOp::TimeScale { .. } => "TimeScale",
            TransformOp::Swing { .. } => "Swing",
            TransformOp::Ratchet { .. } => "Ratchet",
            TransformOp::Shift { .. } => "Shift",
            TransformOp::Reverse => "Reverse",
            TransformOp::Chance { .. } => "Chance",
            TransformOp::Every { .. } => "Every",
            TransformOp::Arp { .. } => "Arp",
            TransformOp::RangeFold { .. } => "RangeFold",
            TransformOp::Concat => "Concat",
            TransformOp::Stack => "Stack",
        },
    }
}

#[test]
fn all_node_kinds_authored_via_drafts_and_edited_in_place() {
    let mut app = empty_app();
    app.press_keys(["2"]).unwrap();

    let mut seen_tags: HashSet<&'static str> = HashSet::new();
    let record_selected = |app: &App, seen: &mut HashSet<&'static str>| {
        let node = app.selected_node_object().expect("selected node");
        seen.insert(node_body_tag(&node.body));
        node.id
    };

    // 1. Notes (`Ctrl+N -> n`)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("nBaseNotes"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let notes_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(notes_id).unwrap().body,
        NodeBody::Notes {
            length_steps: 8,
            ..
        }
    ));
    app.apply(Action::Edit {
        edit: Edit::SetNote {
            node: notes_id,
            step: 0,
            events: vec![NoteEvent::degree(0, 1)
                .with_velocity(0.8)
                .with_gate(1.0)
                .with_chord(vec![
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
                ])],
        },
    })
    .unwrap();

    // Case-insensitive duplicate node name rejection in Draft.
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("nbasenotes"),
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
        "duplicate node name must be rejected case-insensitively"
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Rhythm (`Ctrl+N -> r`)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("rBaseRhy"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let rhy_id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(rhy_id).unwrap().body,
        NodeBody::Rhythm { ref steps } if steps.len() == 8
    ));

    // 3. Degrees (`Ctrl+N -> d`)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("dBaseDeg"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    record_selected(&app, &mut seen_tags);

    // 4. Values Normalized (`Ctrl+N -> v`)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("vBaseVal"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("6"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("h"),
    ])
    .unwrap();
    record_selected(&app, &mut seen_tags);

    // 5. SeededValues Normalized (`Ctrl+N -> s`) + in-place `r` edit (starts on ValueUnit!)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("sSeedNorm"),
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
        app.node(seed_norm_id).unwrap().body,
        NodeBody::SeededValues {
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
        app.node(seed_norm_id).unwrap().body,
        NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            period: 32,
            seed: 99,
            ..
        }
    ));

    // 6. SeededValues Degrees (`Ctrl+N -> g`) + in-place `r` edit (starts on ValueUnit!)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("gSeedDeg"),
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
        app.node(seed_deg_id).unwrap().body,
        NodeBody::SeededValues {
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
        app.node(seed_deg_id).unwrap().body,
        NodeBody::SeededValues {
            unit: ValueUnit::Degrees,
            period: 8,
            seed: 55,
            ..
        }
    ));

    // 7. Euclidean (`Ctrl+N -> e`) + in-place `r` edit (starts on Period -> Pulses -> Rotation!)
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("eEuclid5"),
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
        app.node(euclid_id).unwrap().body,
        NodeBody::Euclidean {
            pulses: 5,
            steps: 16,
            rotation: 2
        }
    ));
    app.press_keys(["r", "1", "2", "Enter", "7", "Enter", "1", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(euclid_id).unwrap().body,
        NodeBody::Euclidean {
            pulses: 7,
            steps: 12,
            rotation: 1
        }
    ));

    // Select BaseNotes before deriving so note-source pickers preselect it cleanly.
    app.apply(Action::SelectNode { node: notes_id }).unwrap();

    // 8. Follow (`Shift+D` -> 'l') + in-place `r` (starts on Operation!)
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerFollow"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("l"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // 9. Mask (`Shift+D` -> 'm') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerMask"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("m"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Mask,
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // 10. Transpose (`Shift+D` -> 't') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerTrans"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("t"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("7"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 7 },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "-", "5", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: -5 },
            ..
        }
    ));

    // 11. Velocity (`Shift+D` -> 'y') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerVel"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("y"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("120%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Velocity { scale },
            ..
        } if (scale - 1.20).abs() < 1e-3
    ));
    app.press_keys([
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("65%"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Velocity { scale },
            ..
        } if (scale - 0.65).abs() < 1e-3
    ));

    // 12. Control (`Shift+D` -> 'u', fields: Notes -> ControlSource -> ControlTarget) + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerCtrl"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("u"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/BaseVal"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("cutoff"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Control { target },
            side,
            ..
        } if target == "cutoff" && side.len() == 1
    ));
    app.press_keys([
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("resonance"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Control { target },
            ..
        } if target == "resonance"
    ));

    // 13. NotesFromValues (`Shift+D` -> 'f') + in-place `r`
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerFromVal"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 2,
                ..
            },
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 4,
                ..
            },
            ..
        }
    ));

    // 14. TimeScale (`Shift+D` -> 'x') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerTime"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 2, den: 1 },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "1", "Enter", "2", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 1, den: 2 },
            ..
        }
    ));

    // 15. Swing (`Shift+D` -> 'w', amount 0..=45%) + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerSwing"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Swing { amount },
            ..
        } if (amount - 0.28).abs() < 1e-3
    ));
    app.press_keys(["r", "Enter", "Enter", "1", "8", "%", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Swing { amount },
            ..
        } if (amount - 0.18).abs() < 1e-3
    ));

    // 16. Ratchet (`Shift+D` -> 'r') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerRatchet"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("3"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 3 },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "4", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Ratchet { count: 4 },
            ..
        }
    ));

    // 17. Shift (`Shift+D` -> 'h') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerShift"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Shift { steps: -2 },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "3", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Shift { steps: 3 },
            ..
        }
    ));

    // 18. Reverse (`Shift+D` -> 'v') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerRev"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("v"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Reverse,
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // 19. Chance (`Shift+D` -> 'c') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerChance"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Chance { seed: 11, probability },
            ..
        } if (probability - 0.70).abs() < 1e-3
    ));
    app.press_keys([
        "r", "Enter", "Enter", "8", "5", "%", "Enter", "1", "9", "Enter",
    ])
    .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Chance { seed: 19, probability },
            ..
        } if (probability - 0.85).abs() < 1e-3
    ));

    // 20. Every (`Shift+D` -> 'e', fields: EveryInterval -> Source -> AltSource) + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerEvery"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("e"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/DerTrans"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Every { interval: 4 },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "2", "Enter", "Enter", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Every { interval: 2 },
            ..
        }
    ));

    // 21. Arp (`Shift+D` -> 'p', ArpMode: u/d/p/r) + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerArp"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Arp {
                mode: ArpMode::Down,
                rate: 2,
            },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "p", "3", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Arp {
                mode: ArpMode::UpDown,
                rate: 3,
            },
            ..
        }
    ));

    // 22. RangeFold (`Shift+D` -> 'o') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerFold"),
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
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::RangeFold {
                low_midi: 48,
                high_midi: 72,
            },
            ..
        }
    ));
    app.press_keys(["r", "Enter", "Enter", "3", "6", "Enter", "6", "0", "Enter"])
        .unwrap();
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 60,
            },
            ..
        }
    ));

    // 23. Concat (`Shift+D` -> 'n') + in-place `r` appending a 3rd node via ExtraNodes picker!
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerConcat"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("n"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/DerTrans"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Concat,
            side,
            ..
        } if side.len() == 1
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
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Concat,
            side,
            ..
        } if side.len() == 2
    ));

    // 24. Stack (`Shift+D` -> 's') + in-place `r`
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerStack"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("s"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/DerTrans"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Stack,
            side,
            ..
        } if side.len() == 1
    ));
    app.press_keys(["r", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert!(!app.is_authoring());

    // 25. Shape (`Ctrl+N -> a` via Create menu -> 'g') + in-place `r` adding optional Gate!
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("aDerShape"),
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
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Shape,
            side,
            ..
        } if side.len() == 1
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
        &app.node(id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Shape,
            side,
            ..
        } if side.len() == 2
    ));

    // 26. Variation (`Shift+D` -> 'a') + in-place `r` (starts on Operation -> Notes, matching Apply)
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("D"),
        cadence_app::KeyStep::text("DerVar"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("a"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let id = record_selected(&app, &mut seen_tags);
    assert!(matches!(
        app.node(id).unwrap().body,
        NodeBody::Variation { base, .. } if base == notes_id
    ));
    app.press_keys(["r", "Enter", "Enter"]).unwrap();
    assert!(!app.is_authoring());

    // Every source kind (7 counting Normalized + Degrees), all 18 TransformOp variants,
    // and Variation (26 total) were authored cleanly via the UI and compile without errors!
    assert_eq!(seen_tags.len(), 26, "seen variants: {seen_tags:?}");
    app.project().validate().unwrap();
    app.project().compile().unwrap();
}

#[test]
fn rhythm_and_values_clipboard_span_paste_unit_guard_and_value_mode() {
    let mut app = empty_app();
    app.press_keys(["2"]).unwrap();

    // 1. Rhythm clipboard: copy 4-step span from Euclidean, paste into literal Rhythm, undo atomically!
    app.apply(Action::CreateNode {
        name: Some("Euc4".into()),
        body: NodeBody::Euclidean {
            pulses: 3,
            steps: 8,
            rotation: 0,
        },
    })
    .unwrap();
    let euc_id = app.selected_node().unwrap();
    let expected_first4: Vec<bool> = (0..4)
        .map(|s| match app.resolve_node(euc_id, s).unwrap() {
            NodeValue::Rhythm(on) => on,
            _ => panic!("expected rhythm"),
        })
        .collect();
    app.set_cursor(0);
    app.copy_span(4).unwrap();

    app.apply(Action::CreateNode {
        name: Some("LitRhy".into()),
        body: NodeBody::Rhythm {
            steps: vec![false; 8],
        },
    })
    .unwrap();
    let lit_rhy_id = app.selected_node().unwrap();
    let before_rev = app.revision();
    app.set_cursor(2);
    app.press_keys(["Ctrl+Shift+V"]).unwrap();
    assert_eq!(
        app.revision(),
        before_rev + 1,
        "4-step rhythm paste must commit ONE atomic undo revision"
    );
    if let NodeBody::Rhythm { steps } = &app.node(lit_rhy_id).unwrap().body {
        assert_eq!(&steps[2..6], expected_first4.as_slice());
    } else {
        panic!("expected literal Rhythm");
    }
    // Single step Ctrl+C/Ctrl+V: empty cell (step 0 is a rest) pastes in place; occupied step pastes after!
    app.set_cursor(2);
    app.press_keys(["Ctrl+c"]).unwrap();
    assert!(
        app.status().contains("Cmd/Ctrl+V pastes"),
        "expected updated copy hint, got: {}",
        app.status()
    );
    app.set_cursor(0);
    app.press_keys(["Ctrl+v"]).unwrap(); // step 0 is empty (rest) -> pastes at step 0
    assert_eq!(app.cursor(), 0);
    assert!(
        app.status().contains("Pasted rhythm hit at step 1"),
        "expected informative rhythm paste status, got: {}",
        app.status()
    );
    if let NodeBody::Rhythm { steps } = &app.node(lit_rhy_id).unwrap().body {
        assert_eq!(steps[0], expected_first4[0]);
        assert!(!steps[1]);
    }
    // Step 0 is now occupied (hit), so pressing `Ctrl+v` again pastes after at step 1.
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(app.cursor(), 1);
    if let NodeBody::Rhythm { steps } = &app.node(lit_rhy_id).unwrap().body {
        assert_eq!(steps[1], expected_first4[0]);
    }
    // Undo three times returns LitRhy to all false.
    app.press_keys(["Ctrl+z", "Ctrl+z", "Ctrl+z"]).unwrap();
    if let NodeBody::Rhythm { steps } = &app.node(lit_rhy_id).unwrap().body {
        assert!(steps.iter().all(|&b| !b));
    }

    // 2. Values clipboard: span copy & paste clears stale points inside span + atomic undo + unit guard.
    app.apply(Action::CreateNode {
        name: Some("Env".into()),
        body: NodeBody::Values {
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
    let env_id = app.selected_node().unwrap();
    app.set_cursor(0);
    app.copy_span(4).unwrap(); // captures offsets 0 (0.2) and 2 (0.9) across span=4
    let rev_before_val_paste = app.revision();
    app.set_cursor(8);
    app.press_keys(["Ctrl+Shift+V"]).unwrap(); // writes 8:0.2, 10:0.9 and clears stale 9:0.7!
    assert_eq!(app.revision(), rev_before_val_paste + 1);
    assert!(
        app.status().contains("Pasted 2 value points at step 9"),
        "expected informative value paste status, got: {}",
        app.status()
    );
    if let NodeBody::Values { points, .. } = &app.node(env_id).unwrap().body {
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
    app.press_keys(["Ctrl+z"]).unwrap();
    if let NodeBody::Values { points, .. } = &app.node(env_id).unwrap().body {
        assert!(points.contains(&ValuePoint {
            step: 9,
            value: 0.7
        }));
    }

    // Values `Ctrl+v` empty-cell vs occupied-cell: step 4 has no explicit point -> lands at step 4;
    // pressing `Ctrl+v` again while step 4 now has an explicit point advances to step 5.
    app.set_cursor(0);
    app.press_keys(["Ctrl+c"]).unwrap();
    app.set_cursor(4);
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(app.cursor(), 4);
    if let NodeBody::Values { points, .. } = &app.node(env_id).unwrap().body {
        assert!(points
            .iter()
            .any(|p| p.step == 4 && (p.value - 0.2).abs() < 1e-4));
        assert!(!points.iter().any(|p| p.step == 5));
    }
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(app.cursor(), 5);
    if let NodeBody::Values { points, .. } = &app.node(env_id).unwrap().body {
        assert!(points
            .iter()
            .any(|p| p.step == 5 && (p.value - 0.2).abs() < 1e-4));
    }

    // Unit mismatch guard: pasting Normalized clipboard into Degrees node fails cleanly.
    app.apply(Action::CreateNode {
        name: Some("Degs".into()),
        body: NodeBody::Values {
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
    let deg_id = app.selected_node().unwrap();
    assert!(app.press_keys(["Ctrl+Shift+V"]).is_err());

    // 3. Action::SetValueMode + UI `V` Lens Pie (`v->w` Hold, `v->e` Ramp) + undo!
    assert!(app
        .apply(Action::SetValueMode {
            node: deg_id,
            mode: ValueMode::Ramp,
        })
        .is_err());

    // Set value mode on Env while focused on another node (`Degs`).
    assert_eq!(app.selected_node(), Some(deg_id));
    app.apply(Action::SetValueMode {
        node: env_id,
        mode: ValueMode::Ramp,
    })
    .unwrap();
    assert!(matches!(
        app.node(env_id).unwrap().body,
        NodeBody::Values {
            mode: ValueMode::Ramp,
            ..
        }
    ));
    app.apply(Action::SelectNode { node: env_id }).unwrap();
    app.apply(Action::SetValueMode {
        node: env_id,
        mode: ValueMode::Hold,
    })
    .unwrap();
    assert!(matches!(
        app.node(env_id).unwrap().body,
        NodeBody::Values {
            mode: ValueMode::Hold,
            ..
        }
    ));
    app.apply(Action::SetValueMode {
        node: env_id,
        mode: ValueMode::Ramp,
    })
    .unwrap();
    assert!(matches!(
        app.node(env_id).unwrap().body,
        NodeBody::Values {
            mode: ValueMode::Ramp,
            ..
        }
    ));
    // UI `V` Lens Pie switches Hold (`v -> w`) and Ramp (`v -> e`), and Undo restores Hold in STUDIO mode!
    app.press_keys(["v", "w"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(matches!(
        app.node(env_id).unwrap().body,
        NodeBody::Values {
            mode: ValueMode::Hold,
            ..
        }
    ));
    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(matches!(
        app.node(env_id).unwrap().body,
        NodeBody::Values {
            mode: ValueMode::Ramp,
            ..
        }
    ));
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(matches!(
        app.node(env_id).unwrap().body,
        NodeBody::Values {
            mode: ValueMode::Hold,
            ..
        }
    ));
}

#[test]
fn mixer_workflows_channel_effect_send_duck_and_case_insensitive_delete() {
    let mut app = demo_app();
    app.press_keys(["4"]).unwrap();

    // 1. Create Group & Return channels from Mixer (`c -> 4`) and Audio channel via `Ctrl+N -> c`.
    app.press_keys([
        cadence_app::KeyStep::stroke("c"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::text("gDrumBus"),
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
    app.press_keys(["4"]).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("c"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::text("rHallRet"),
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
    app.press_keys(["4"]).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("cuExtraCh"),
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

    // 3. Add all 8 EffectKinds via UI `c -> 1` (`WorkflowKind::Effect`) across channels & verify Return auto-100% Mix.
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(ret_id),
    })
    .unwrap();
    app.press_keys(["c", "1", "r", "Enter"]).unwrap(); // Reverb on HallRet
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

    // Add remaining 7 FX kinds across group_id (`e`/`f`/`c`/`l`) and extra_ch_id (`d`/`t`/`h`) via UI `c -> 1`.
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(group_id),
    })
    .unwrap();
    for key in ["e", "f", "c", "l"] {
        app.press_keys(["c", "1", key, "Enter"]).unwrap();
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
        app.press_keys(["c", "1", key, "Enter"]).unwrap();
        app.apply(Action::SelectChannel {
            channel: ChannelRef::Channel(extra_ch_id),
        })
        .unwrap();
    }
    assert_eq!(app.channel(extra_ch_id).unwrap().inserts.len(), 3);

    // 4. Reorder Effect within channel via Target Pie (`q -> c -> d` / `q -> c -> w`) in Detail::Channel (cursor tracks moved effect!).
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
    app.set_control_cursor(fx0_ctrl_idx);
    app.press_keys(["q", "c", "d"]).unwrap();
    assert_eq!(app.channel(extra_ch_id).unwrap().inserts[1].id, fx0);
    assert!(matches!(
        app.control_descriptors()[app.control_cursor()].target,
        ControlTarget::Effect(id) if id == fx0
    ));
    app.press_keys(["q", "c", "w"]).unwrap();
    assert_eq!(app.channel(extra_ch_id).unwrap().inserts[0].id, fx0);

    // 5. Move Effect across channels via Target Pie (`q -> c -> r`) AND via `Detail::Effect` `EffectChannel`!
    app.press_keys([
        cadence_app::KeyStep::stroke("q"),
        cadence_app::KeyStep::stroke("c"),
        cadence_app::KeyStep::stroke("r"),
        cadence_app::KeyStep::text("/Master"),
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

    // Open Detail::Effect(fx0) and cycle `ControlTarget::EffectChannel` directly via modeless nudge + delete via `Shift+X`.
    app.open_effect(fx0).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx0));
    let ch_ctrl = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::EffectChannel(id) if id == fx0))
        .expect("EffectChannel control in Detail::Effect");
    app.set_control_cursor(ch_ctrl);
    let owner_before = app.effect(fx0).unwrap().0;
    app.apply_pointer_op(PointerOp::NudgeControlRow {
        row: ch_ctrl,
        delta: 1,
    })
    .unwrap();
    assert_ne!(app.effect(fx0).unwrap().0, owner_before);

    // Attach a modulation to fx0, then press `Shift+X` in Detail::Effect — must prune modulation cleanly!
    let val_node = app
        .project()
        .nodes
        .iter()
        .find(|n| {
            app.project()
                .node_type(n.id)
                .is_ok_and(|t| t == NodeType::Values(ValueUnit::Normalized))
        })
        .unwrap()
        .id;
    app.apply(Action::AddModulation {
        name: "FxDriveMod".into(),
        target: ParamAddress::Effect {
            device: fx0,
            param: EffectParam::Drive,
        },
        node: val_node,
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

    // 6. On Detail::Channel, `w` toggles channel mute while `c` opens the Mixer Add picker (`2` -> Send) + delete Send via `x` (even when modulated!).
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(extra_ch_id),
    })
    .unwrap();
    app.set_control_cursor(0);
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    app.press_keys(["w"]).unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("c"),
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
    app.apply(Action::AddModulation {
        name: "SendMod".into(),
        target: ParamAddress::Send {
            channel: ChannelRef::Channel(extra_ch_id),
            target: ret_id,
        },
        node: val_node,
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
    app.set_control_cursor(send_ctrl);
    app.press_keys(["x"]).unwrap();
    assert!(app.channel(extra_ch_id).unwrap().sends.is_empty());
    assert!(!app
        .project()
        .modulations
        .iter()
        .any(|m| m.name == "SendMod"));

    // 7. Duck workflow (`c -> 3` -> WorkflowKind::Duck), coalesced drag nudges, `r` EditDuck, and `x` delete!
    app.press_keys([
        cadence_app::KeyStep::stroke("c"),
        cadence_app::KeyStep::stroke("3"),
        cadence_app::KeyStep::text("SidePump"),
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
    app.set_control_cursor(depth_idx);
    let rev_before_duck_nudge = app.revision();
    app.begin_pointer_drag();
    for _ in 0..3 {
        app.apply_pointer_op(PointerOp::NudgeControlRow {
            row: depth_idx,
            delta: 1,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    let depth_after = app
        .project()
        .ducks
        .iter()
        .find(|d| d.id == duck_id)
        .unwrap()
        .depth;
    assert!((depth_after - 0.63).abs() < 1e-3);
    app.press_keys(["Ctrl+z"]).unwrap();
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
        "deleting a channel with inserts & routed child must open Confirm overlay"
    );
    app.press_keys(["y"]).unwrap();
    assert!(app.channel(group_id).is_none());
    assert_eq!(
        app.channel(extra_ch_id).unwrap().output,
        ChannelRef::Master,
        "child channel output must be rerouted to Master atomically"
    );
    app.press_keys(["Ctrl+z"]).unwrap();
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
fn section_lane_placement_and_live_timing_cycle_workflows() {
    let mut app = demo_app();

    // 1. Section UI workflows: end the demo's Motion at bar 8 so bar 9 is free, then
    // create via `n→t` (7 fields: Name, Start, Duration, Key, Harmony, Tempo, Feel),
    // edit via `r` in Arrange, delete via `X` + Undo!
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
    app.press_keys(["1"]).unwrap();
    let sec_count_before = app.project().sections.len();
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("tBridge"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("9"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"), // Key: Inherit
        cadence_app::KeyStep::stroke("Enter"), // Harmony: None (Song)
        cadence_app::KeyStep::stroke("Enter"), // Tempo: Inherit
        cadence_app::KeyStep::stroke("Enter"), // Feel: Inherit
        cadence_app::KeyStep::stroke("Enter"), // Meter: Inherit -> Submit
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
    app.arrange_ui_mut().step = 8 * 16;
    app.press_keys([
        cadence_app::KeyStep::text("rBridgeOut"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("1"),
        cadence_app::KeyStep::stroke("0"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"), // Key
        cadence_app::KeyStep::stroke("Enter"), // Harmony
        cadence_app::KeyStep::stroke("Enter"), // Tempo
        cadence_app::KeyStep::stroke("Enter"), // Feel
        cadence_app::KeyStep::stroke("Enter"), // Meter -> Submit
    ])
    .unwrap();
    let edited = app.project().section(bridge.id).unwrap().clone();
    assert_eq!(edited.name, "BridgeOut");
    assert_eq!(placed_at(&app), [9 * 16]);
    assert_eq!(edited.length_steps, 2 * 16);
    // Delete via `Shift+X` in Arrange (Confirm guarded) + undo!
    app.arrange_ui_mut().step = 9 * 16;
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    app.press_keys(["y"]).unwrap();
    assert!(!app.project().sections.iter().any(|s| s.id == bridge.id));
    app.press_keys(["Ctrl+z"]).unwrap();
    assert!(app.project().sections.iter().any(|s| s.id == bridge.id));

    // 2. Lane creation exposes `voice.transpose` and `voice.dynamics` in drafts (`Ctrl+N -> l`).
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::text("lSubLane"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"), // Instrument: Saw (existing)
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
    let sub_lane = app
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "SubLane")
        .expect("SubLane created");
    assert_eq!(sub_lane.voice.transpose, Some(-12));
    assert!((sub_lane.voice.dynamics.unwrap() - 0.75).abs() < 1e-4);

    // 3. Placement `phase` & `offset_steps` direct editing in `Detail::Placement` with undo coalescing!
    let pl_id = app.project().lanes[0].placements[0].id;
    app.apply(Action::SelectPlacement { placement: pl_id })
        .unwrap();
    assert_eq!(app.detail(), Detail::Placement(pl_id));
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
    app.apply_pointer_op(PointerOp::NudgeControlRow {
        row: phase_idx,
        delta: 1,
    })
    .unwrap();
    assert_ne!(app.placement(pl_id).unwrap().1.phase, phase_before);

    let offset_before = app.placement(pl_id).unwrap().1.offset_steps;
    app.set_control_cursor(offset_idx);
    app.begin_pointer_drag();
    for _ in 0..3 {
        app.apply_pointer_op(PointerOp::NudgeControlRow {
            row: offset_idx,
            delta: 1,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    assert_eq!(
        app.placement(pl_id).unwrap().1.offset_steps,
        offset_before + 3
    );
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.placement(pl_id).unwrap().1.offset_steps,
        offset_before,
        "coalesced PlacementOffset nudges must revert in ONE undo"
    );
    // Enter on PlacementOffset opens unified ValueInput for signed step offset directly from STUDIO.
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    assert!(app
        .value_input_view()
        .unwrap()
        .subtitle
        .contains("PLACEMENT"));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");

    // 4. LiveTiming / Boundary::Cycle selector (`t->q`, `t->s->q`, `t->s->e`, Settings `Ctrl+,`) + Chrome projection!
    let first_node_id = app.project().nodes[0].id;
    let first_node_name = app.project().nodes[0].display_name();
    assert_eq!(app.project().timing.launch, Boundary::Bar);
    app.press_keys(["t", "q"]).unwrap();
    assert_eq!(app.project().timing.launch, Boundary::Bars { count: 2 });

    // `t -> s -> q` opens Cycle node picker -> Enter selects node 0!
    app.press_keys(["t", "s", "q"]).unwrap();
    assert!(app.picker_view().is_some());
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.project().timing.launch,
        Boundary::Cycle {
            node: first_node_id
        }
    );

    // `t -> s -> e` toggles Live Edit Timing (`Now` -> `Launch`).
    assert_eq!(app.project().timing.edits, EditTiming::Now);
    app.press_keys(["t", "s", "e"]).unwrap();
    assert_eq!(app.project().timing.edits, EditTiming::Launch);

    // ChromeView projects LiveTiming label & flags cleanly.
    let fv = app.frame_view(&AudioSnapshot::default(), "silent");
    assert_eq!(
        fv.chrome.live_timing_label,
        format!("cycle {first_node_name}")
    );
    assert!(fv.chrome.live_timing_cycle);
    assert!(fv.chrome.live_edits_on_launch);

    // Settings overlay (`Ctrl+,`) exposes Appearance rows (0..=2), Contextual Key Hints (4),
    // Monitoring rows (5..=8), Auto-Record Takes (10), Default Scale (13), and LiveTiming
    // rows 14, 15, 16 without marking global `config_dirty`!
    app.settings_ui_mut().config_dirty = false;
    app.press_keys(["Ctrl+,"]).unwrap();
    let fv_settings = app.frame_view(&AudioSnapshot::default(), "silent");
    let Some(OverlayView::Settings(sv)) = fv_settings.overlay else {
        panic!("expected Settings overlay");
    };
    assert_eq!(sv.rows.len(), 19);
    assert_eq!(sv.rows[0].group, "APPEARANCE");
    assert_eq!(sv.rows[1].label, "GPU Font");
    assert_eq!(sv.rows[2].label, "UI Scale");
    assert_eq!(sv.rows[4].group, "WORKSPACE");
    assert_eq!(sv.rows[4].label, "Contextual Key Hints");
    assert_eq!(sv.rows[5].group, "MONITORING");
    assert_eq!(sv.rows[5].label, "Output Monitor");
    assert_eq!(sv.rows[6].label, "Top-Bar DSP CPU");
    assert_eq!(sv.rows[7].label, "Top-Bar Stereo Meter");
    assert_eq!(sv.rows[8].label, "Arrange Lane Meters");
    assert_eq!(sv.rows[10].group, "TRANSPORT");
    assert_eq!(sv.rows[10].label, "Auto-Record Takes");
    assert_eq!(sv.rows[13].group, "NEW PROJECT");
    assert_eq!(sv.rows[13].label, "Default Scale");
    assert_eq!(sv.rows[14].group, "LIVE TIMING (PROJECT)");
    assert_eq!(sv.rows[14].label, "Launch Quantize");
    assert_eq!(sv.rows[15].label, "Live Edit Timing");
    assert_eq!(sv.rows[16].label, "Late Tolerance");
    assert_eq!(sv.rows[17].group, "ASSET DIRECTORIES");
    assert_eq!(sv.rows[18].group, "ASSET DIRECTORIES");

    // Navigate to row 16 (Late Tolerance) and nudge +1 -> 2 steps via `Right`.
    for _ in 0..16 {
        app.press_keys(["Down"]).unwrap();
    }
    app.press_keys(["Right"]).unwrap();
    assert_eq!(app.project().timing.late_tolerance_steps, 2);
    assert!(
        !app.settings_ui().config_dirty,
        "Project LiveTiming edits in Settings must NOT dirty global config.json"
    );
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
}

#[test]
fn seeded_degrees_view_and_resize_nodes() {
    let mut app = empty_app();

    // 1. Action::ResizeNode works on literal Notes (preserving authored events) and Euclidean (clamping pulses/rotation).
    app.apply(Action::CreateNode {
        name: Some("ArpNotes".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: note_events(&[Some(1), None, Some(3), None]),
        },
    })
    .unwrap();
    let notes_id = app.selected_node().unwrap();

    app.apply(Action::ResizeNode {
        node: notes_id,
        length: 32,
    })
    .unwrap();
    assert_eq!(
        app.node(notes_id).unwrap().body,
        NodeBody::Notes {
            length_steps: 32,
            events: note_events(&[Some(1), None, Some(3), None]),
        }
    );

    app.apply(Action::CreateNode {
        name: Some("EucBeat".into()),
        body: NodeBody::Euclidean {
            pulses: 11,
            steps: 16,
            rotation: 12,
        },
    })
    .unwrap();
    let euc_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("EucBeat"))
        .unwrap()
        .id;
    app.apply(Action::ResizeNode {
        node: euc_id,
        length: 8,
    })
    .unwrap();
    assert_eq!(
        app.node(euc_id).unwrap().body,
        NodeBody::Euclidean {
            pulses: 8,
            steps: 8,
            rotation: 7,
        }
    );

    // 2. PatternDeckView projects SeededValues(Degrees) and derived Values(Degrees) as Degrees.
    app.apply(Action::CreateNode {
        name: Some("SeedDeg".into()),
        body: NodeBody::SeededValues {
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
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("SeedDeg"))
        .unwrap()
        .id;
    app.set_selected_node(Some(seed_id));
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

    app.apply(Action::CreateNode {
        name: Some("ShiftedDeg".into()),
        body: NodeBody::Apply {
            op: TransformOp::Shift { steps: 2 },
            bypassed: false,
            main: seed_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    let shifted_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ShiftedDeg"))
        .unwrap()
        .id;
    app.set_selected_node(Some(shifted_id));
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

    // 2. AddDuck + UpdateDuck edits an existing duck in-place cleanly.
    let src_lane = app.project().lanes[0].id;
    let dst_ch = ChannelRef::Channel(app.project().mixer.channels[1].id);
    let ducks_before = app.project().ducks.len();
    app.apply(Action::AddDuck {
        name: "PumpA".into(),
        source_lane: src_lane,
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
        source_lane: None,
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
    app.press_keys(["4"]).unwrap();
    let ch0 = app.selected_channel();

    // 1. Target Pie (`q -> r -> c`) in Mixer clears focused channel's peak/clip hold.
    let out = app.press_keys(["q", "r", "c"]).unwrap();
    assert_eq!(out.last().unwrap().clear_mixer_meters, Some(Some(ch0)));

    // 2. Target Pie (`q -> r -> e`) opens `Detail::Channel` and `q -> r -> c` clears that channel's peak/clip hold.
    app.press_keys(["q", "r", "e"]).unwrap();
    assert_eq!(app.detail(), Detail::Channel(ch0));
    let out_detail = app.press_keys(["q", "r", "c"]).unwrap();
    assert_eq!(
        out_detail.last().unwrap().clear_mixer_meters,
        Some(Some(ch0))
    );

    // 3. Transport Pie (`t -> s -> f`) globally clears all clipped meters from any deck.
    app.press_keys(["1"]).unwrap();
    let out_global = app.press_keys(["t", "s", "f"]).unwrap();
    assert_eq!(out_global.last().unwrap().clear_mixer_meters, Some(None));

    // 4. Fuzzy Action Palette exposes "Clear Clipped Meters" and executes global clear.
    app.press_keys([cadence_app::KeyStep::text("`Clear Clipped Meters")])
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

    // 3. `r` on focused MixerSlot::Insert in Mixer (`4`) renames that effect.
    app.apply(Action::SelectChannel { channel: ch0 }).unwrap();
    app.press_keys(["4"]).unwrap();
    let insert_idx = app
        .channel(ch0_id)
        .unwrap()
        .inserts
        .iter()
        .position(|d| d.id == fx_id)
        .unwrap();
    app.view_state_mut().mixer_slot = cadence_app::MixerSlot::Insert(insert_idx);
    app.press_keys([
        cadence_app::KeyStep::text("rPunch EQ"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.effect(fx_id).unwrap().1.name, "Punch EQ");

    // 4. `r` on focused ControlTarget::Effect in Detail::Channel renames that effect.
    app.open_channel(ch0).unwrap();
    let fx_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx_id))
        .expect("Effect row in Detail::Channel");
    app.set_control_cursor(fx_row);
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

    // 1. Mixer (`4`): `w` toggles bypass (and ignores repeat); `q -> c -> r` opens MoveEffect.
    app.apply(Action::SelectChannel { channel: ch0 }).unwrap();
    app.press_keys(["4"]).unwrap();
    app.view_state_mut().mixer_slot = cadence_app::MixerSlot::Insert(insert_idx);
    assert!(!app.effect(fx_id).unwrap().1.bypassed);
    app.press_keys(["w"]).unwrap();
    assert!(app.effect(fx_id).unwrap().1.bypassed);
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('w'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    assert!(
        app.effect(fx_id).unwrap().1.bypassed,
        "key repeat on `w` must not flutter bypass state"
    );
    app.press_keys(["q", "c", "r"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // 2. Detail::Channel: `w` toggles bypass on focused ControlTarget::Effect, `q -> c -> r` opens MoveEffect picker,
    //    and `w` toggles channel mute on non-Effect rows!
    app.open_channel(ch0).unwrap();
    assert_eq!(app.detail(), Detail::Channel(ch0));
    let fx_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx_id))
        .expect("Effect row");
    app.set_control_cursor(fx_row);
    app.press_keys(["w"]).unwrap();
    assert!(!app.effect(fx_id).unwrap().1.bypassed);
    app.press_keys(["q", "c", "r"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    let routing_row = app
        .control_descriptors()
        .iter()
        .position(|c| c.group == "ROUTING")
        .expect("ROUTING row");
    app.set_control_cursor(routing_row);
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().channel_muted(ch0));
}

#[test]
fn synthetic_macro_and_mod_sends_are_focusable_learnable_and_materialize() {
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::Modulation;
    use cadence_core::midi_map::MidiTarget;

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

    // Bind song-clock Modulation to ch0 -> ModDelay (synthetic Mod-only send).
    let node_id = project.max_id() + 3;
    project.nodes.push(Node::named(
        node_id,
        "DelayThrow",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    let mod_id = project.max_id() + 4;
    project.modulations.push(Modulation {
        id: mod_id,
        name: "ThrowMod".into(),
        node: node_id,
        target: ParamAddress::Send {
            channel: ch0_ref,
            target: ret_mod_id,
        },
    });

    let mut app = App::new_in_memory(project, "synthetic-sends.json".into()).unwrap();
    app.apply(Action::SelectChannel { channel: ch0_ref })
        .unwrap();
    app.press_keys(["4"]).unwrap();

    // 1. Both synthetic sends appear in `mixer_slots_for` (Return channel still omits Output).
    let slots = app.mixer_slots_for(ch0_ref);
    assert!(slots.contains(&cadence_app::MixerSlot::Send(0)));
    assert!(slots.contains(&cadence_app::MixerSlot::Send(1)));
    assert!(!app
        .mixer_slots_for(ChannelRef::Channel(ret_macro_id))
        .contains(&cadence_app::MixerSlot::Output));

    // 2. Focus synthetic Mod-only send (index 1) in Mixer: MIDI-learnable!
    app.view_state_mut().mixer_slot = cadence_app::MixerSlot::Send(1);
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

    // 3. A curve drives the Mod-only send, so dragging it rides it with a live value:
    //    no ChannelSend is written and the focus stays where it is. `0` resets/releases it.
    let throw = ParamAddress::Send {
        channel: ch0_ref,
        target: ret_mod_id,
    };
    let revision = app.revision();
    assert!(app.channel(ch0_id).unwrap().sends.is_empty());
    app.apply_pointer_op(PointerOp::SetParamNormalized {
        address: throw,
        norm: 0.51,
    })
    .unwrap();
    assert_eq!(app.live().live_value(throw), Some(0.51));
    assert!(app.channel(ch0_id).unwrap().sends.is_empty());
    assert_eq!(app.revision(), revision);
    assert_eq!(app.view_state().mixer_slot, cadence_app::MixerSlot::Send(1));
    app.press_keys(["0"]).unwrap();
    assert_eq!(app.live().live_value(throw), None);

    //    Writing that send materializes an explicit ChannelSend AND re-anchors `mixer_slot`
    //    to the newly materialized send (which moved to index 0)!
    app.apply(Action::SetParam {
        address: throw,
        value: 0.01,
    })
    .unwrap();
    let sends = &app.channel(ch0_id).unwrap().sends;
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].target, ret_mod_id);
    assert!((sends[0].amount - 0.01).abs() < 1e-4);
    assert_eq!(
        app.view_state().mixer_slot,
        cadence_app::MixerSlot::Send(0),
        "focus must follow materialized send when it shifts into explicit sends"
    );

    // 4. Open Detail::Channel: synthetic Macro-only send is visible, MIDI-learnable, and materializes via Enter!
    app.open_channel(ch0_ref).unwrap();
    let macro_send_addr = ParamAddress::Send {
        channel: ch0_ref,
        target: ret_macro_id,
    };
    let send_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Param(a) if a == macro_send_addr))
        .expect("Macro-only synthetic send in Detail::Channel");
    app.set_control_cursor(send_row);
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
fn filter_env_source_picker_includes_long_nodes_and_gs_jumps_to_node() {
    use cadence_core::mixer::{EffectKind, FilterPatch};

    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("HarmDeg".into()),
        body: NodeBody::Values {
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
    app.apply(Action::CreateNode {
        name: Some("LongSweep".into()),
        body: NodeBody::Values {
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
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("LongSweep"))
        .unwrap()
        .id;

    app.apply(Action::AddEffect {
        channel: ChannelRef::Master,
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.project().mixer.master.inserts[0].id;
    assert_eq!(app.detail(), Detail::Effect(fx_id));

    let src_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::FilterEnvSource(id) if id == fx_id))
        .expect("FilterEnvSource row");
    app.set_control_cursor(src_row);

    // 1. Pressing `g -> e -> s` while on Groove Bank keeps us on Filter with an informative status.
    app.press_keys(["g", "e", "s"]).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx_id));
    assert!(app.status().contains("Groove Bank"));

    // 2. Pressing `Enter` opens searchable Picker containing LongSweep (period 128) and excluding HarmDeg.
    app.press_keys(["Enter"]).unwrap();
    let pv = app.picker_view().expect("Filter env source picker open");
    assert!(pv.items.iter().any(|(name, _, _)| name == "Groove Bank"));
    assert!(
        pv.items.iter().any(|(name, _, _)| name == "LongSweep"),
        "Filter env picker must include period > 64 nodes"
    );
    assert!(
        !pv.items.iter().any(|(name, _, _)| name == "HarmDeg"),
        "Filter env picker must exclude Values(Degrees) nodes"
    );

    // Filter with `/Long<Enter>` then select with `<Enter>`.
    app.press_keys([
        cadence_app::KeyStep::text("/Long"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let EffectKind::Filter(FilterPatch { env_node_id, .. }) = app.effect(fx_id).unwrap().1.kind
    else {
        panic!("expected Filter");
    };
    assert_eq!(env_node_id, Some(long_id));

    // 3. Pressing `g -> e -> s` from Detail::Effect jumps directly to the linked LongSweep node!
    app.press_keys(["g", "e", "s"]).unwrap();
    assert_eq!(app.selected_node(), Some(long_id));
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
    app.press_keys(["4"]).unwrap();
    app.apply(Action::SelectChannel { channel: ch0_ref })
        .unwrap();
    app.open_channel(ch0_ref).unwrap();
    let out_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::ChannelOutput(id) if id == ch0_id))
        .expect("ChannelOutput control");
    app.set_control_cursor(out_row);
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
    let src_lane = app.project().lanes[0].id;
    app.apply(Action::AddDuck {
        name: "Pump".into(),
        source_lane: src_lane,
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
    app.set_control_cursor(depth_row);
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
    app.set_control_cursor(rec_row);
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

    // 3. In Mixer (`4`), `Enter` on MixerSlot::Duck opens exact DuckDepth ValueInput, and `r` opens EditDuck!
    app.apply(Action::SelectChannel { channel: ch0_ref })
        .unwrap();
    app.press_keys(["4"]).unwrap();
    let duck_idx = app
        .project()
        .ducks
        .iter()
        .filter(|d| d.target == ch0_ref)
        .position(|d| d.id == duck_id)
        .unwrap();
    app.view_state_mut().mixer_slot = cadence_app::MixerSlot::Duck(duck_idx);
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
    app.apply(Action::CreateNode {
        name: Some("Hats".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: note_events(&[Some(1), None, Some(1), None]),
        },
    })
    .unwrap();
    let hats = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Loose".into()),
        body: NodeBody::Apply {
            op: TransformOp::Chance {
                probability: 0.70,
                seed: 1,
            },
            bypassed: false,
            main: hats,
            side: Vec::new(),
        },
    })
    .unwrap();
    let loose = app.selected_node().unwrap();

    // The header names the parameter, and modeless drags coalesce into a single undo entry.
    assert_eq!(pattern_view(&mut app).kind_label, "Chance 70%");
    assert!(app
        .frame_view(&AudioSnapshot::default(), "ready")
        .chrome
        .hints
        .iter()
        .any(|(keys, what)| keys == "Q" && what == "pie"));

    let prob_addr = ParamAddress::Node {
        node: loose,
        param: cadence_core::params::NodeParam::ChanceProb,
    };
    app.begin_pointer_drag();
    for norm in [0.65, 0.60, 0.55] {
        app.apply_pointer_op(PointerOp::SetParamNormalized {
            address: prob_addr,
            norm,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    let probability = |app: &App| match app.node(loose).unwrap().body {
        NodeBody::Apply {
            op: TransformOp::Chance { probability, .. },
            ..
        } => probability,
        ref other => panic!("expected Chance, got {other:?}"),
    };
    assert!((probability(&app) - 0.55).abs() < 1e-6);
    assert_eq!(pattern_view(&mut app).kind_label, "Chance 55%");
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!((probability(&app) - 0.70).abs() < 1e-6);

    // Dragging up to 100% clamps at 1.0 and further drags at the bound change nothing.
    app.apply_pointer_op(PointerOp::SetParamNormalized {
        address: prob_addr,
        norm: 0.85,
    })
    .unwrap();
    assert!((probability(&app) - 0.85).abs() < 1e-6);
    app.apply_pointer_op(PointerOp::SetParamNormalized {
        address: prob_addr,
        norm: 1.0,
    })
    .unwrap();
    assert!((probability(&app) - 1.0).abs() < 1e-6);
    let revision = app.revision();
    app.apply_pointer_op(PointerOp::SetParamNormalized {
        address: prob_addr,
        norm: 1.0,
    })
    .unwrap();
    assert_eq!(
        app.revision(),
        revision,
        "a write at the bound changes nothing"
    );

    // A node that uses it shows the parameter on its source chip.
    app.apply(Action::CreateNode {
        name: Some("Kit".into()),
        body: NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: loose,
            side: vec![hats],
        },
    })
    .unwrap();
    let kit = pattern_view(&mut app);
    assert_eq!(kit.kind_label, "Stack");
    assert_eq!(kit.sources[0].name, "Loose");
    assert_eq!(kit.sources[0].kind_label, "Chance 100%");
    assert_eq!(kit.sources[1].kind_label, "Notes");
}

#[test]
fn derived_node_redefinition_updates_in_place_with_undo_and_cycle_rejection() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Hats".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: note_events(&[Some(1), None, Some(1), None]),
        },
    })
    .unwrap();
    let hats = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Fast".into()),
        body: NodeBody::Apply {
            op: TransformOp::TimeScale { num: 2, den: 1 },
            bypassed: false,
            main: hats,
            side: Vec::new(),
        },
    })
    .unwrap();
    let fast = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Kit".into()),
        body: NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: fast,
            side: vec![hats],
        },
    })
    .unwrap();
    let kit = app.selected_node().unwrap();
    let count = app.project().nodes.len();

    // Redefining a derived node in place via Edit::PutNode preserves ID and downstream consumers.
    let mut updated = app.node(fast).unwrap().clone();
    updated.body = NodeBody::Apply {
        op: TransformOp::TimeScale { num: 3, den: 1 },
        bypassed: false,
        main: hats,
        side: Vec::new(),
    };
    app.apply(Action::Edit {
        edit: Edit::PutNode { node: updated },
    })
    .unwrap();
    assert_eq!(app.project().nodes.len(), count);
    assert_eq!(
        app.node(fast).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 3, den: 1 },
            bypassed: false,
            main: hats,
            side: Vec::new(),
        }
    );
    assert_eq!(
        app.node(kit).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: fast,
            side: vec![hats],
        }
    );

    // The operation itself may change and undo cleanly.
    let mut chance = app.node(fast).unwrap().clone();
    chance.body = NodeBody::Apply {
        op: TransformOp::Chance {
            probability: 0.5,
            seed: 1,
        },
        bypassed: false,
        main: hats,
        side: Vec::new(),
    };
    app.apply(Action::Edit {
        edit: Edit::PutNode { node: chance },
    })
    .unwrap();
    assert!(matches!(
        app.node(fast).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Chance { .. },
            main,
            ..
        } if main == hats
    ));
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        app.node(fast).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 3, .. },
            ..
        }
    ));

    // A redefinition that would make the node depend on itself is refused and changes nothing.
    let mut cyclic = app.node(fast).unwrap().clone();
    cyclic.body = NodeBody::Apply {
        op: TransformOp::Stack,
        bypassed: false,
        main: kit,
        side: vec![hats],
    };
    assert!(app
        .apply(Action::Edit {
            edit: Edit::PutNode { node: cyclic },
        })
        .is_err());
    assert!(matches!(
        app.node(fast).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 3, .. },
            ..
        }
    ));
}

#[test]
fn rebind_picker_lists_related_nodes_first_and_the_bank_marks_unused_material() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Other".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: note_events(&[Some(1), None, None, None]),
        },
    })
    .unwrap();
    app.apply(Action::PlacedLane {
        name: "Pad".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 4,
        events: note_events(&[Some(1), None, Some(3), None]),
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let pad_motif = app.project().lanes[0].placements[0].node;
    app.apply(Action::RenameNode {
        node: pad_motif,
        name: Some("Pad motif".into()),
    })
    .unwrap();
    app.apply(Action::CreateNode {
        name: Some("PadSwing".into()),
        body: NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.30 },
            bypassed: false,
            main: pad_motif,
            side: Vec::new(),
        },
    })
    .unwrap();

    // Nothing points at the new derivation yet, and the Bank says so.
    app.press_keys(["g", "w"]).unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    let bank = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Bank(b) => Some(b),
            _ => None,
        })
        .expect("Bank deck visible after gw");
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

    // Rebinding the placement: the node it plays comes first, then what derives from it.
    app.press_keys(["1", "Enter", "r"]).unwrap();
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
    app.press_keys(["Down", "Enter"]).unwrap();
    let placement = &app.project().lanes[0].placements[0];
    assert_ne!(placement.node, pad_motif);
    assert_eq!(app.project().consumers(placement.node).len(), 1);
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
    app.apply(Action::PlacedLane {
        name: "Pad".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 32,
        events: note_events(&bar1_notes),
        start_step: 0,
        duration_steps: Some(32),
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let node_id = app.project().lanes[0].placements[0].node;
    app.apply(Action::SelectNode { node: node_id }).unwrap();
    app.set_cursor(0);
    app.copy_span(4).unwrap();
    // Moving to empty bar-2 downbeat (0-based step 16 = step 17) and pressing `Ctrl+v` lands at step 17!
    app.set_cursor(16);
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(app.cursor(), 16);
    assert_eq!(app.status(), "Pasted 4 note steps at step 17");
    if let NodeBody::Notes { events, .. } = &app.node(node_id).unwrap().body {
        assert!(events
            .iter()
            .any(|e| e.step == 16 && e.pitch == Pitch::degree(1)));
        assert!(events
            .iter()
            .any(|e| e.step == 18 && e.pitch == Pitch::degree(3)));
        assert!(!events.iter().any(|e| e.step == 17));
    } else {
        panic!("expected Notes node");
    }
    // Pressing `Ctrl+v` while on occupied step 16 advances to step 17 and pastes after.
    app.set_cursor(0);
    app.press_keys(["Ctrl+c"]).unwrap();
    app.set_cursor(16);
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(app.cursor(), 17);
    assert_eq!(app.status(), "Pasted note step at step 18");
    if let NodeBody::Notes { events, .. } = &app.node(node_id).unwrap().body {
        assert!(events
            .iter()
            .any(|e| e.step == 17 && e.pitch == Pitch::degree(1)));
    }
    // `Ctrl+Shift+V` always overwrites at the cursor even when occupied.
    app.set_cursor(2);
    app.press_keys(["Ctrl+c"]).unwrap();
    app.set_cursor(16);
    app.press_keys(["Ctrl+Shift+V"]).unwrap();
    assert_eq!(app.cursor(), 16);
    if let NodeBody::Notes { events, .. } = &app.node(node_id).unwrap().body {
        assert!(events
            .iter()
            .any(|e| e.step == 16 && e.pitch == Pitch::degree(3)));
    }

    // 2. Arrange placement paste sets an informative label rather than "Committed musical transaction".
    app.press_keys(["1"]).unwrap();
    app.press_keys(["Ctrl+c", "Ctrl+v"]).unwrap();
    assert_eq!(app.status(), "Pasted 'Notes' at bar 3");

    // 3. Mixer Fader status formats gain with a single `"dB"` unit (never `"dB dB"`).
    app.press_keys(["4"]).unwrap();
    let ch_sel = app.selected_channel();
    app.apply_pointer_op(PointerOp::SelectMixerChannel(ch_sel))
        .unwrap();
    assert!(
        app.status().contains("Fader")
            && app.status().contains("dB")
            && !app.status().contains("dB dB"),
        "Mixer Fader status must not duplicate dB unit: {}",
        app.status()
    );

    // 4. Dynamic Link Menu picker count (`1–{count}`, never hardcoded `1–9` when fewer items exist).
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    let link_items = app.picker_view().expect("link menu picker").items.len();
    assert!(
        (2..9).contains(&link_items),
        "expected 2..9 link menu items on Fader to exercise dynamic count, got {link_items}"
    );
    let expected_token = format!("1–{link_items} / Enter");
    assert!(
        app.status().contains(&expected_token),
        "Link menu status must report dynamic count '{expected_token}' for {link_items} items, got: {}",
        app.status()
    );
    app.press_keys(["Esc"]).unwrap();

    // 5. `Esc` out of Confirm overlay clears stale confirmation prompt to `"Cancelled"`.
    app.press_keys(["1", "X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert_eq!(app.status(), "Cancelled");

    // 7. `PlacementStart` ValueInput preserves bar-1 negative pickup and shows section/pickup preview.
    let mut project = Project::demo();
    project.sections.clear();
    project.instances.clear();
    let lane_id = project.lanes[0].id;
    let first_node_id = project.nodes[0].id;
    let base_id = project.max_id() + 1;
    let section_id = base_id;
    let instance_id = base_id + 1;
    let pickup_id = base_id + 2;
    let mut section = Section::new(section_id, "Chorus", 32);
    section.items.push(Item::Play {
        lane: lane_id,
        placement: Placement::new(pickup_id, first_node_id, -4, 24),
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
    pickup_app.set_control_cursor(start_idx);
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
