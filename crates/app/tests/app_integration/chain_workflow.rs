//! Integration tests for placement and lane transform chains: the `CHAIN` rows on the Lane deck,
//! adding and removing transforms in place by key and by typed `Wrap` / `Unwrap` actions,
//! inline unnamed node GC vs named Bank retention, and automatic derivation names.
use crate::common::empty_app;
use cadence_app::authoring::DraftField;
use cadence_app::StudioCommand;
use cadence_app::{workflow::SoundChoice, App, ChainSite, PlacedSound};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{
    Id, NodeBody, PhaseMode, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::music::NoteEvent;
use cadence_core::params::ValueMode;
use cadence_core::rack::RackTemplate;

/// An empty project with one lane, `Pad`, playing an inline 4-step `Notes` node on its placement.
fn pad_app() -> (App, Id, Id, Id) {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::PlacedLane {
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
    let lane = app.document().project().lanes[0].id;
    let placement = app.document().project().lanes[0].placements[0].id;
    let motif = app.document().project().lanes[0].placements[0].node;
    (app, lane, placement, motif)
}

fn chain_names(app: &App, placement: Id) -> Vec<String> {
    let project = app.document().project();
    let (_, pl) = app.document().project().placement(placement).unwrap();
    project
        .chain(pl.node)
        .into_iter()
        .map(|id| project.node(id).unwrap().display_name())
        .collect()
}

#[test]
fn wrap_adds_inline_transforms_and_rebinds_the_placement_in_one_undo_step() {
    let (mut app, _, placement, motif) = pad_app();
    let revision = app.document().revision();

    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert_eq!(app.document().revision(), revision + 1);
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    let swing = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    assert!(
        !app.document().project().node(swing).unwrap().is_named(),
        "unnamed wrap creates an inline 1-pointer transform"
    );
    assert_eq!(
        app.document().project().node(swing).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.3 },
            bypassed: false,
            main: motif,
            side: Vec::new(),
        }
    );

    app.author(cadence_app::MaterialEdit::Wrap {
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

    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    assert_eq!(
        app.document().project().nodes.len(),
        2,
        "the transform went with the undo"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes"]);
    assert_eq!(app.document().project().nodes.len(), 1);
}

#[test]
fn wrap_replaces_main_input_for_mask_and_every() {
    let (mut app, _, placement, motif) = pad_app();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Gate".into()),
        body: NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let gate = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Answer".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 5)],
        },
    })
    .unwrap();
    let answer = app.editor().workspace().selection().node().unwrap();

    // Typed Action::Wrap connects the site's current node as main input for multi-source transforms (`Mask`, `Every`).
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Mask,
        side: vec![gate],
        name: None,
    })
    .unwrap();
    let mask = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    assert_eq!(
        app.document().project().node(mask).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Mask,
            bypassed: false,
            main: motif,
            side: vec![gate],
        }
    );

    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Every { interval: 4 },
        side: vec![answer],
        name: None,
    })
    .unwrap();
    let every = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    assert_eq!(
        app.document().project().node(every).unwrap().body,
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
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let swing = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;

    // A second lane's placement plays the same transform.
    app.author(cadence_app::ScoreEdit::PlacedLane {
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
    let echo_pl = app.document().project().lanes[1].placements[0].id;
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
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

    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Placement(placement),
        stage: swing,
    })
    .unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes"]);
    assert!(
        app.document().project().node(swing).is_some(),
        "Echo still plays the transform"
    );
    assert!(app.status().contains("still used elsewhere"));

    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Placement(echo_pl),
        stage: swing,
    })
    .unwrap();
    assert_eq!(chain_names(&app, echo_pl), ["Notes"]);
    assert!(
        app.document().project().node(swing).is_none(),
        "unnamed transform with zero incoming pointers is collected automatically"
    );

    // A named transform stays unused in the Bank when unwrapped from its sole reader.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.25 },
        side: Vec::new(),
        name: Some("Saved swing".into()),
    })
    .unwrap();
    let saved_swing = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Placement(placement),
        stage: saved_swing,
    })
    .unwrap();
    assert!(
        app.document().project().node(saved_swing).is_some(),
        "named transform remains unused in the Bank after unwrap"
    );
    assert!(app.status().contains("kept unused in Bank"));

    let source = app
        .author(cadence_app::MaterialEdit::Unwrap {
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
    assert_eq!(
        app.document()
            .project()
            .placement(placement)
            .unwrap()
            .1
            .node,
        motif
    );
}

#[test]
fn unwrap_refuses_a_transform_that_changes_the_type_of_its_input() {
    let (mut app, _, placement, _) = pad_app();
    app.author(cadence_app::MaterialEdit::CreateNode {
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
    let line = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Gate".into()),
        body: NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let gate = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Played".into()),
        body: NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::DEFAULT,
            },
            bypassed: false,
            main: line,
            side: vec![gate],
        },
    })
    .unwrap();
    let played = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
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
    let before = app.document().project().clone();

    let refused = app
        .author(cadence_app::MaterialEdit::Unwrap {
            site: ChainSite::Placement(placement),
            stage: played,
        })
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "'Played' turns degree values into notes, so Pad cannot read its input directly"
    );
    assert_eq!(app.document().project(), &before);
}

#[test]
fn the_material_rack_lists_the_chain_and_edits_it_in_place() {
    let (mut app, _lane, placement, _) = pad_app();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    app.studio(StudioCommand::OpenPlacement(placement)).unwrap();
    let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "test");
    let mr = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Pattern(p) => p.material_rack.as_ref(),
            _ => None,
        })
        .expect("Material Rack view");
    let stage_names: Vec<&str> = mr.stages.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(stage_names, ["Notes", "Swing 30%"]);

    // Wrapping a new Chance stage onto the placement appends cleanly and updates chain order.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Chance {
            probability: 0.25,
            seed: 0,
        },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Swing 30%", "Chance 25%"]
    );

    // Editing the Chance stage parameter updates it in-place, and Unwrap removes it cleanly.
    let chance_node = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    app.author(cadence_app::ParamOp::SetParam {
        address: cadence_core::params::ParamRef::Node {
            node: chance_node,
            param: cadence_core::params::NodeParam::ChanceProb,
        },
        value: 0.30,
    })
    .unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Swing 30%", "Chance 30%"]
    );
    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Placement(placement),
        stage: chance_node,
    })
    .unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);

    // Wrapping an intermediate node inserts between Notes and Swing.
    let swing_node = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Node(swing_node),
        transform: TransformOp::Ratchet { count: 3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Ratchet ×3", "Swing 30%"]
    );
}

#[test]
fn a_shared_chain_row_says_how_many_pointers_read_it() {
    let (mut app, _lane, placement, _) = pad_app();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let swing = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;
    app.author(cadence_app::ScoreEdit::PlacedLane {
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
    let echo_pl = app.document().project().lanes[1].placements[0].id;
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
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
    app.studio(StudioCommand::OpenPlacement(placement)).unwrap();
    let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "test");
    let mr = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Pattern(p) => p.material_rack.as_ref(),
            _ => None,
        })
        .expect("Material Rack view");
    assert_eq!(mr.stages[0].name, "Notes");
    assert_eq!(mr.stages[1].name, "Swing 30%");
    assert_eq!(mr.stages[1].pointer_count, 2);
}

#[test]
fn the_typed_wrap_action_takes_a_site_and_replaces_the_main_input() {
    let (mut app, _, placement, motif) = pad_app();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Swing { amount: 0.3 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    let swing = app
        .document()
        .project()
        .placement(placement)
        .unwrap()
        .1
        .node;

    // Between the swing and the motif, targeting the intermediate node directly.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Node(swing),
        transform: TransformOp::Chance {
            probability: 0.5,
            seed: 7,
        },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert_eq!(
        chain_names(&app, placement),
        ["Notes", "Chance 50%", "Swing 30%"]
    );
    let chance = app
        .document()
        .project()
        .node(swing)
        .unwrap()
        .body
        .main_source()
        .unwrap();
    assert_eq!(
        app.document().project().node(chance).unwrap().body,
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

    app.author(cadence_app::MaterialEdit::Unwrap {
        site: ChainSite::Node(swing),
        stage: chance,
    })
    .unwrap();
    assert_eq!(chain_names(&app, placement), ["Notes", "Swing 30%"]);
    assert!(app.document().project().node(chance).is_none());

    let named = cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(placement),
        transform: TransformOp::Reverse,
        side: Vec::new(),
        name: Some("Backwards".into()),
    };
    app.author(named).unwrap();
    assert_eq!(chain_names(&app, placement).last().unwrap(), "Backwards");
}

#[test]
fn a_new_derivation_left_without_a_name_is_named_after_its_input() {
    let (mut app, _, _, motif) = pad_app();
    app.author(cadence_app::MaterialEdit::RenameNode {
        node: motif,
        name: Some("Pad motif".into()),
    })
    .unwrap();
    app.view(cadence_app::ViewOp::SelectNode { node: motif })
        .unwrap();
    app.press_keys(["D"]).unwrap();
    let form = app.projection(&Default::default()).authoring().unwrap();
    assert_eq!(form.field, DraftField::Name);
    assert_eq!(form.fields[0].value, "automatic");
    assert!(form.can_commit && form.text.is_empty());
    // Empty name, Transpose, the selected node as its notes, +12.
    app.press_keys(["Enter", "t", "Enter", "1", "2", "Enter"])
        .unwrap();
    assert!(
        app.projection(&Default::default()).authoring().is_none(),
        "{:?}",
        app.status()
    );
    let created = app.editor().workspace().selection().node().unwrap();
    let node = app.document().project().node(created).unwrap();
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
    app.view(cadence_app::ViewOp::SelectNode { node: motif })
        .unwrap();
    app.press_keys(["D", "Enter", "t", "Enter", "7", "Enter"])
        .unwrap();
    let second = app.editor().workspace().selection().node().unwrap();
    assert_eq!(
        app.document().project().node(second).unwrap().name_str(),
        Some("Pad motif transpose 2")
    );
}
