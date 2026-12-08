//! Integration tests for placement and lane transform chains: the `CHAIN` rows on the Lane deck,
//! adding and removing transforms in place by key and by typed `Wrap` / `Unwrap` actions,
//! inline unnamed node GC vs named Bank retention, and automatic derivation names.
use crate::common::empty_app;
use cadence_app::authoring::DraftField;
use cadence_app::{
    workflow::SoundChoice, Action, App, ChainSite, ControlTarget, Detail, PlacedSound, Request,
};
use cadence_core::material::{
    Id, NodeBody, PhaseMode, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::music::NoteEvent;
use cadence_core::params::ValueMode;
use cadence_core::rack::RackTemplate;

/// An empty project with one lane, `Pad`, playing an inline 4-step `Notes` node on its placement.
fn pad_app() -> (App, Id, Id, Id) {
    let mut app = empty_app();
    app.apply(Action::PlacedLane {
        name: "Pad".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 1), NoteEvent::degree(2, 3)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let lane = app.project().lanes[0].id;
    let placement = app.project().lanes[0].placements[0].id;
    let motif = app.project().lanes[0].placements[0].node;
    (app, lane, placement, motif)
}

fn chain_names(app: &App, placement: Id) -> Vec<String> {
    let project = app.project();
    let (_, pl) = app.placement(placement).unwrap();
    project
        .chain(pl.node)
        .into_iter()
        .map(|id| project.node(id).unwrap().display_name())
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
fn wrap_adds_inline_transforms_and_rebinds_the_placement_in_one_undo_step() {
    let (mut app, _, placement, motif) = pad_app();
    let revision = app.revision();

    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert_eq!(app.revision(), revision + 1);
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    let swing = app.placement(placement).unwrap().1.node;
    assert!(
        !app.project().node(swing).unwrap().is_named(),
        "unnamed wrap creates an inline 1-pointer transform"
    );
    assert_eq!(
        app.project().node(swing).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.3 },
            bypassed: false,
            main: motif,
            side: Vec::new(),
        }
    );

    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Chance {
            probability: 0.5,
            seed: 1,
        },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Swing 30%", "Chance 50%"]
    );

    app.apply(Action::Undo).unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    assert_eq!(
        app.project().nodes.len(),
        2,
        "the transform went with the undo"
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes"]);
    assert_eq!(app.project().nodes.len(), 1);
}

#[test]
fn wrap_replaces_main_input_for_mask_and_every() {
    let (mut app, _, placement, motif) = pad_app();
    app.apply(Action::CreateNode {
        name: Some("Gate".into()),
        body: NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let gate = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Answer".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 5)],
        },
    })
    .unwrap();
    let answer = app.selected_node().unwrap();

    // Typed Action::Wrap connects the site's current node as main input for multi-source transforms (`Mask`, `Every`).
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Mask,
        side: vec![gate],
        name: None,
    })
    .unwrap();
    let mask = app.placement(placement).unwrap().1.node;
    assert_eq!(
        app.project().node(mask).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: motif,
            side: vec![gate],
        }
    );

    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Every { interval: 4 },
        side: vec![answer],
        name: None,
    })
    .unwrap();
    let every = app.placement(placement).unwrap().1.node;
    assert_eq!(
        app.project().node(every).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Every { interval: 4 },
            bypassed: false,
            main: mask,
            side: vec![answer],
        }
    );
    assert_eq!(chain_names(&app, placement).len(), 3);
}

#[test]
fn unwrap_collects_unnamed_transforms_only_when_unreferenced_and_keeps_named_ones() {
    let (mut app, _, placement, motif) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let swing = app.placement(placement).unwrap().1.node;

    // A second lane's placement plays the same transform.
    app.apply(Action::PlacedLane {
        name: "Echo".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 1)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let echo_pl = app.project().lanes[1].placements[0].id;
    app.apply(Action::UpdatePlacement {
        placement: echo_pl,
        node: Some(swing),
        start_step: None,
        length_steps: None,
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();

    app.apply(Action::Unwrap {
        site: ChainSite::Placement(placement),
        stage: swing,
    })
    .unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes"]);
    assert!(
        app.project().node(swing).is_some(),
        "Echo still plays the transform"
    );
    assert!(app.status().contains("still used elsewhere"));

    app.apply(Action::Unwrap {
        site: ChainSite::Placement(echo_pl),
        stage: swing,
    })
    .unwrap();
    assert_eq!(chain_names(&app, echo_pl), ["Notes"]);
    assert!(
        app.project().node(swing).is_none(),
        "unnamed transform with zero incoming pointers is collected automatically"
    );

    // A named transform stays unused in the Bank when unwrapped from its sole reader.
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.25 },
        side: Vec::new(),
        name: Some("Saved swing".into()),
    })
    .unwrap();
    let saved_swing = app.placement(placement).unwrap().1.node;
    app.apply(Action::Unwrap {
        site: ChainSite::Placement(placement),
        stage: saved_swing,
    })
    .unwrap();
    assert!(
        app.project().node(saved_swing).is_some(),
        "named transform remains unused in the Bank after unwrap"
    );
    assert!(app.status().contains("kept unused in Bank"));

    let source = app
        .apply(Action::Unwrap {
            site: ChainSite::Placement(placement),
            stage: motif,
        })
        .unwrap_err();
    assert!(
        source
            .to_string()
            .contains("is the source, not a transform"),
        "{source}"
    );
    assert_eq!(app.placement(placement).unwrap().1.node, motif);
}

#[test]
fn unwrap_refuses_a_transform_that_changes_the_type_of_its_input() {
    let (mut app, _, placement, _) = pad_app();
    app.apply(Action::CreateNode {
        name: Some("Line".into()),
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
    let line = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Gate".into()),
        body: NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let gate = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Played".into()),
        body: NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: 0.8,
                gate: 0.75,
            },
            bypassed: false,
            main: line,
            side: vec![gate],
        },
    })
    .unwrap();
    let played = app.selected_node().unwrap();
    app.apply(Action::UpdatePlacement {
        placement,
        node: Some(played),
        start_step: None,
        length_steps: None,
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();
    let before = app.project().clone();

    let refused = app
        .apply(Action::Unwrap {
            site: ChainSite::Placement(placement),
            stage: played,
        })
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "'Played' turns degree values into notes, so Pad cannot read its input directly"
    );
    assert_eq!(app.project(), &before);
}

#[test]
fn the_lane_deck_lists_the_chain_and_edits_it_in_place() {
    let (mut app, lane, placement, _) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    app.open_lane(lane).unwrap();
    assert_eq!(app.detail(), Detail::Lane(lane));
    assert_eq!(
        chain_rows(&app),
        [
            ("Notes".to_string(), "Notes".to_string()),
            ("Swing 30%".to_string(), "Swing 30%".to_string()),
        ]
    );

    // `c` asks only for the transform: its main input is given and the new stage is unnamed inline.
    app.press_keys(["c"]).unwrap();
    let form = app.authoring_view().unwrap();
    assert_eq!(form.title, "ADD TRANSFORM · Pad ← Swing 30%");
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
    assert!(app.authoring_view().is_none(), "{:?}", app.status());
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Swing 30%", "Chance 25%"]
    );
    assert_eq!(app.detail(), Detail::Lane(lane), "still on the Lane deck");

    // The cursor is on the new row: nudge it via pointer op, then remove it via `x`.
    let chance_row = app.control_cursor();
    let focused = app.control_descriptors()[chance_row].clone();
    assert_eq!(focused.label, "Chance 25%");
    assert_eq!(focused.display, "Chance 25%");
    app.apply_pointer_op(cadence_app::PointerOp::NudgeControlRow {
        row: chance_row,
        delta: 1,
    })
    .unwrap();
    assert_eq!(chain_rows(&app)[2].1, "Chance 30%");
    assert!(app
        .hints()
        .iter()
        .any(|(keys, label)| keys.contains('C') && label.contains("wrap")));
    app.press_keys(["x"]).unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    assert_eq!(
        app.control_descriptors()[app.control_cursor()].label,
        "Swing 30%"
    );

    // On a lower row `c` adds between that row and the one above it.
    let notes_row = app
        .control_descriptors()
        .iter()
        .position(|c| c.label == "Notes")
        .unwrap();
    app.select_control(notes_row);
    assert_eq!(
        app.control_descriptors()[app.control_cursor()].label,
        "Notes"
    );
    app.press_keys(["c", "r", "3", "Enter"]).unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Ratchet ×3", "Swing 30%"]
    );
    assert_eq!(chain_rows(&app)[1].1, "Ratchet ×3");
}

#[test]
fn a_shared_chain_row_says_how_many_pointers_read_it() {
    let (mut app, lane, placement, _) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let swing = app.placement(placement).unwrap().1.node;
    app.apply(Action::PlacedLane {
        name: "Echo".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 1)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let echo_pl = app.project().lanes[1].placements[0].id;
    app.apply(Action::UpdatePlacement {
        placement: echo_pl,
        node: Some(swing),
        start_step: None,
        length_steps: None,
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();
    app.open_lane(lane).unwrap();
    let rows = chain_rows(&app);
    assert_eq!(rows[1].1, "Swing 30% · 2 pointers");
    assert_eq!(rows[0].1, "Notes");
}

#[test]
fn the_typed_wrap_action_takes_a_site_and_replaces_the_main_input() {
    let (mut app, _, placement, motif) = pad_app();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let swing = app.placement(placement).unwrap().1.node;

    // Between the swing and the motif, written the way the control socket sends it.
    let request: Request = serde_json::from_str(&format!(
        r#"{{"id":"w","action":{{"op":"wrap","site":{{"node":{swing}}},
            "transform":{{"op":"chance","probability":0.5,"seed":7}}}}}}"#
    ))
    .unwrap();
    app.apply(request.action).unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Chance 50%", "Swing 30%"]
    );
    let chance = app
        .project()
        .node(swing)
        .unwrap()
        .body
        .main_source()
        .unwrap();
    assert_eq!(
        app.project().node(chance).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Chance {
                probability: 0.5,
                seed: 7,
            },
            bypassed: false,
            main: motif,
            side: Vec::new(),
        }
    );

    app.apply(Action::Unwrap {
        site: ChainSite::Node(swing),
        stage: chance,
    })
    .unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    assert!(app.project().node(chance).is_none());

    let named = Action::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Reverse,
        side: Vec::new(),
        name: Some("Backwards".into()),
    };
    app.apply(named).unwrap();
    assert_eq!(chain_names(&app, placement).last().unwrap(), "Backwards");
}

#[test]
fn a_new_derivation_left_without_a_name_is_named_after_its_input() {
    let (mut app, _, _, motif) = pad_app();
    app.apply(Action::RenameNode {
        node: motif,
        name: Some("Pad motif".into()),
    })
    .unwrap();
    app.apply(Action::SelectNode { node: motif }).unwrap();
    app.press_keys(["D"]).unwrap();
    let form = app.authoring_view().unwrap();
    assert_eq!(form.field, DraftField::Name);
    assert_eq!(form.fields[0].value, "automatic");
    assert!(form
        .hints
        .iter()
        .any(|(_, label)| *label == "name automatically"));
    // Empty name, Transpose, the selected node as its notes, +12.
    app.press_keys(["Enter", "t", "Enter", "1", "2", "Enter"])
        .unwrap();
    assert!(app.authoring_view().is_none(), "{:?}", app.status());
    let created = app.selected_node().unwrap();
    let node = app.project().node(created).unwrap();
    assert_eq!(node.name_str(), Some("Pad motif transpose"));
    assert_eq!(
        node.body,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 12 },
            bypassed: false,
            main: motif,
            side: Vec::new(),
        }
    );

    // A second one takes the next free name.
    app.apply(Action::SelectNode { node: motif }).unwrap();
    app.press_keys(["D", "Enter", "t", "Enter", "7", "Enter"])
        .unwrap();
    let second = app.selected_node().unwrap();
    assert_eq!(
        app.project().node(second).unwrap().name_str(),
        Some("Pad motif transpose 2")
    );
}
