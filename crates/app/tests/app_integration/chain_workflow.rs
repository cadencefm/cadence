//! Integration tests for a part's chain: the `CHAIN` rows on the Part deck, adding and removing
//! transforms in place by key and by typed `Wrap` / `Unwrap` actions, and automatic derivation names.
use crate::common::empty_app;
use cadence_app::authoring::DraftField;
use cadence_app::{
    workflow::SoundChoice, Action, App, ChainSite, ControlTarget, Detail, PlacedSound, Request,
};
use cadence_core::material::{Id, PatternKind, ValuePoint, ValueUnit};
use cadence_core::music::{Pitch, Step};
use cadence_core::params::ValueMode;
use cadence_core::rack::RackTemplate;

fn step_deg(degree: i16) -> Step {
    Step {
        active: true,
        pitch: Pitch::degree(degree),
        ..Step::default()
    }
}

/// An empty project with one part, `Pad`, playing the literal pattern `Pad motif`.
fn pad_app() -> (App, Id, Id) {
    let mut app = empty_app();
    app.apply(Action::PlacedPart {
        name: "Pad".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        notes: vec![step_deg(1), Step::default(), step_deg(3), Step::default()],
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let part = app.project().parts[0].id;
    let motif = app.project().parts[0].pattern;
    (app, part, motif)
}

fn chain_names(app: &App, part: Id) -> Vec<String> {
    let project = app.project();
    let pattern = project.parts.iter().find(|p| p.id == part).unwrap().pattern;
    project
        .chain(pattern)
        .into_iter()
        .map(|id| project.pattern(id).unwrap().name.clone())
        .collect()
}

fn chain_rows(app: &App) -> Vec<(String, String)> {
    app.control_descriptors()
        .into_iter()
        .filter(|c| matches!(c.target, ControlTarget::Chain { .. }))
        .map(|c| (c.label, c.display))
        .collect()
}

#[test]
fn wrap_adds_a_named_transform_and_rebinds_the_part_in_one_undo_step() {
    let (mut app, part, motif) = pad_app();
    let revision = app.revision();

    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Swing {
            source: 0,
            amount: 0.3,
        },
        name: None,
    })
    .unwrap();
    assert_eq!(app.revision(), revision + 1);
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    let swing = app.project().parts[0].pattern;
    assert_eq!(
        app.project().pattern(swing).unwrap().kind,
        PatternKind::Swing {
            source: motif,
            amount: 0.3
        }
    );

    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Chance {
            source: 0,
            probability: 0.5,
            seed: 1,
        },
        name: None,
    })
    .unwrap();
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif swing", "Pad motif chance"]
    );

    app.apply(Action::Undo).unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    assert_eq!(
        app.project().patterns.len(),
        2,
        "the transform went with the undo"
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif"]);
    assert_eq!(app.project().patterns.len(), 1);
}

#[test]
fn wrap_replaces_main_input_for_mask_and_every() {
    let (mut app, part, motif) = pad_app();
    app.apply(Action::CreatePattern {
        name: "Gate".into(),
        kind: PatternKind::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let gate = app.selected_pattern.unwrap();
    app.apply(Action::CreatePattern {
        name: "Answer".into(),
        kind: PatternKind::Notes {
            steps: vec![
                step_deg(5),
                Step::default(),
                Step::default(),
                Step::default(),
            ],
        },
    })
    .unwrap();
    let answer = app.selected_pattern.unwrap();

    // Typed Action::Wrap replaces the main input for multi-source transforms (`Mask`, `Every`).
    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Mask {
            notes: 0,
            rhythm: gate,
        },
        name: None,
    })
    .unwrap();
    let mask = app.project().parts[0].pattern;
    assert_eq!(
        app.project().pattern(mask).unwrap().kind,
        PatternKind::Mask {
            notes: motif,
            rhythm: gate
        }
    );

    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Every {
            interval: 4,
            base: 0,
            alt: answer,
        },
        name: None,
    })
    .unwrap();
    let every = app.project().parts[0].pattern;
    assert_eq!(
        app.project().pattern(every).unwrap().kind,
        PatternKind::Every {
            interval: 4,
            base: mask,
            alt: answer
        }
    );
    assert_eq!(chain_names(&app, part).len(), 3);
}

#[test]
fn unwrap_removes_the_transform_and_deletes_it_only_when_nothing_else_reads_it() {
    let (mut app, part, motif) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Swing {
            source: 0,
            amount: 0.3,
        },
        name: None,
    })
    .unwrap();
    let swing = app.project().parts[0].pattern;

    // A second part plays the same transform.
    app.apply(Action::PlacedPart {
        name: "Echo".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        notes: vec![
            step_deg(1),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let echo = app.project().parts[1].id;
    app.apply(Action::UpdatePart {
        part: echo,
        pattern: Some(swing),
        instrument: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();

    app.apply(Action::Unwrap {
        site: ChainSite::Part(part),
    })
    .unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif"]);
    assert!(
        app.project().pattern(swing).is_some(),
        "Echo still plays the transform"
    );
    assert!(app.status.contains("still used elsewhere"));

    app.apply(Action::Unwrap {
        site: ChainSite::Part(echo),
    })
    .unwrap();
    assert_eq!(chain_names(&app, echo), ["Pad motif"]);
    assert!(
        app.project().pattern(swing).is_none(),
        "nothing reads it any more"
    );

    let source = app
        .apply(Action::Unwrap {
            site: ChainSite::Part(part),
        })
        .unwrap_err();
    assert!(
        source
            .to_string()
            .contains("is the source, not a transform"),
        "{source}"
    );
    assert_eq!(app.project().parts[0].pattern, motif);
}

#[test]
fn unwrap_refuses_a_transform_that_changes_the_type_of_its_input() {
    let (mut app, part, _) = pad_app();
    app.apply(Action::CreatePattern {
        name: "Line".into(),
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
    let line = app.selected_pattern.unwrap();
    app.apply(Action::CreatePattern {
        name: "Gate".into(),
        kind: PatternKind::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let gate = app.selected_pattern.unwrap();
    app.apply(Action::CreatePattern {
        name: "Played".into(),
        kind: PatternKind::NotesFromValues {
            values: line,
            rhythm: gate,
            degree_offset: 0,
            velocity: 0.8,
            gate: 0.75,
        },
    })
    .unwrap();
    let played = app.selected_pattern.unwrap();
    app.apply(Action::UpdatePart {
        part,
        pattern: Some(played),
        instrument: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let before = app.project().clone();

    let refused = app
        .apply(Action::Unwrap {
            site: ChainSite::Part(part),
        })
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "'Played' turns degree values into notes, so Pad cannot read its input directly"
    );
    assert_eq!(app.project(), &before);
}

#[test]
fn the_part_deck_lists_the_chain_and_edits_it_in_place() {
    let (mut app, part, _) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Swing {
            source: 0,
            amount: 0.3,
        },
        name: None,
    })
    .unwrap();
    app.open_part(part).unwrap();
    assert_eq!(app.detail, Detail::Part(part));
    assert_eq!(
        chain_rows(&app),
        [
            ("Pad motif".to_string(), "Notes".to_string()),
            ("Pad motif swing".to_string(), "Swing 30%".to_string()),
        ]
    );

    // `d` asks only for the transform: its input and its name are given.
    app.press_keys(["d"]).unwrap();
    let form = app.authoring_view().unwrap();
    assert_eq!(form.title, "ADD TRANSFORM · Pad ← Pad motif swing");
    assert_eq!(form.field, DraftField::Operation);
    assert!(
        form.fields
            .iter()
            .all(|f| f.label != DraftField::Name.label() && f.label != DraftField::Notes.label()),
        "no name and no main input to fill in"
    );
    // `c` picks Chance and moves on to its probability; the seed keeps its default.
    app.press_keys([
        cadence_app::KeyStep::text("c25%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.authoring_view().is_none(), "{:?}", app.status);
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif swing", "Pad motif chance"]
    );
    assert_eq!(app.detail, Detail::Part(part), "still on the Part deck");

    // The cursor is on the new row: nudge it, then remove it.
    let focused = app.control_descriptors()[app.control_cursor].clone();
    assert_eq!(focused.label, "Pad motif chance");
    assert_eq!(focused.display, "Chance 25%");
    app.press_keys(["e", "l", "Esc"]).unwrap();
    assert_eq!(chain_rows(&app)[2].1, "Chance 30%");
    assert!(app
        .hints()
        .iter()
        .any(|(keys, label)| keys == "d/x" && label == "add/remove transform"));
    app.press_keys(["x"]).unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    assert_eq!(
        app.control_descriptors()[app.control_cursor].label,
        "Pad motif swing"
    );

    // On a lower row `d` adds between that row and the one above it.
    app.press_keys(["k"]).unwrap();
    assert_eq!(
        app.control_descriptors()[app.control_cursor].label,
        "Pad motif"
    );
    app.press_keys(["d", "r", "3", "Enter"]).unwrap();
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif ratchet", "Pad motif swing"]
    );
    assert_eq!(chain_rows(&app)[1].1, "Ratchet ×3");
}

#[test]
fn a_shared_chain_row_says_how_many_things_read_it() {
    let (mut app, part, _) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Swing {
            source: 0,
            amount: 0.3,
        },
        name: None,
    })
    .unwrap();
    let swing = app.project().parts[0].pattern;
    app.apply(Action::PlacedPart {
        name: "Echo".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        notes: vec![
            step_deg(1),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let echo = app.project().parts[1].id;
    app.apply(Action::UpdatePart {
        part: echo,
        pattern: Some(swing),
        instrument: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    app.open_part(part).unwrap();
    let rows = chain_rows(&app);
    assert_eq!(rows[1].1, "Swing 30% · 2 readers");
    assert_eq!(rows[0].1, "Notes");
}

#[test]
fn the_typed_wrap_action_takes_a_site_and_replaces_the_main_input() {
    let (mut app, part, motif) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Swing {
            source: 0,
            amount: 0.3,
        },
        name: None,
    })
    .unwrap();
    let swing = app.project().parts[0].pattern;

    // Between the swing and the motif, written the way the control socket sends it. The
    // `source` in the kind is replaced by what the site reads.
    let request: Request = serde_json::from_str(&format!(
        r#"{{"id":"w","action":{{"op":"wrap","site":{{"pattern":{swing}}},
            "kind":{{"type":"chance","source":0,"probability":0.5,"seed":7}}}}}}"#
    ))
    .unwrap();
    app.apply(request.action).unwrap();
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif chance", "Pad motif swing"]
    );
    let chance = app
        .project()
        .pattern(swing)
        .unwrap()
        .kind
        .main_source()
        .unwrap();
    assert_eq!(
        app.project().pattern(chance).unwrap().kind,
        PatternKind::Chance {
            source: motif,
            probability: 0.5,
            seed: 7
        }
    );

    app.apply(Action::Unwrap {
        site: ChainSite::Pattern(swing),
    })
    .unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    assert!(app.project().pattern(chance).is_none());

    let named = Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Reverse { source: 0 },
        name: Some("Backwards".into()),
    };
    app.apply(named).unwrap();
    assert_eq!(chain_names(&app, part).last().unwrap(), "Backwards");
}

#[test]
fn a_new_derivation_left_without_a_name_is_named_after_its_input() {
    let (mut app, _, motif) = pad_app();
    app.apply(Action::SelectPattern { pattern: motif }).unwrap();
    app.press_keys(["d"]).unwrap();
    let form = app.authoring_view().unwrap();
    assert_eq!(form.field, DraftField::Name);
    assert_eq!(form.fields[0].value, "automatic");
    assert!(form
        .hints
        .iter()
        .any(|(_, label)| *label == "name it automatically"));
    // Empty name, Transpose, the selected pattern as its notes, +12.
    app.press_keys(["Enter", "t", "Enter", "1", "2", "Enter"])
        .unwrap();
    assert!(app.authoring_view().is_none(), "{:?}", app.status);
    let created = app.selected_pattern.unwrap();
    let pattern = app.project().pattern(created).unwrap();
    assert_eq!(pattern.name, "Pad motif transpose");
    assert_eq!(
        pattern.kind,
        PatternKind::Transpose {
            source: motif,
            semitones: 12
        }
    );

    // A second one takes the next free name.
    app.apply(Action::SelectPattern { pattern: motif }).unwrap();
    app.press_keys(["d", "Enter", "t", "Enter", "7", "Enter"])
        .unwrap();
    let second = app.selected_pattern.unwrap();
    assert_eq!(
        app.project().pattern(second).unwrap().name,
        "Pad motif transpose 2"
    );
}
