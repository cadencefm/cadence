//! Sibling notes as seen from one upstream Material Rack editor.
use cadence_app::{
    layout::DeckKind,
    pointer::{MaterialOp, ScoreOp, WorkspaceOp},
    view::{DeckView, PatternContentView},
    App,
};
use cadence_core::{
    domain::NoteGate,
    material::{Lane, Node, NodeBody, Placement, Project, TransformOp},
    mixer::Rack,
    music::NoteEvent,
    rack::RackPatch,
    runtime::AudioSnapshot,
};

fn note(step: u32, offset: f32, gate: f32) -> NoteEvent {
    // Each pitch identifies its original song step, even after clock reversal.
    NoteEvent::midi(step, 80 + step as u8)
        .with_offset(offset)
        .unwrap()
        .with_gate(NoteGate::new(gate).unwrap())
}

fn song(op: TransformOp, siblings: Vec<NoteEvent>) -> Project {
    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(2).unwrap();
    project
        .racks
        .push(Rack::voice(10, "Keyboard", RackPatch::default_synth()));
    project.nodes.extend([
        Node::named(
            1,
            "Seed",
            NodeBody::Notes {
                length_steps: 8,
                events: (0..8)
                    .map(|step| NoteEvent::midi(step, 48 + step as u8))
                    .collect(),
            },
        ),
        Node::named(
            2,
            "Reference",
            NodeBody::Notes {
                length_steps: 32,
                events: siblings,
            },
        ),
        Node::named(
            3,
            "Derived",
            NodeBody::Apply {
                op,
                main: 1,
                side: Vec::new(),
                bypassed: false,
            },
        ),
    ]);
    for (lane, name, node) in [(11, "Lead", 3), (12, "Sibling", 2)] {
        let mut part = Lane::new(lane, name, 10);
        part.placements.push(Placement::new(lane + 10, node, 0, 32));
        project.lanes.push(part);
    }
    project
}

fn inspect(project: Project) -> App {
    let mut app = App::new_in_memory(project, "ghosts.json".into()).unwrap();
    app.pointer_score(ScoreOp::OpenArrangePlacement {
        lane_id: 11,
        placement_id: 21,
        start_step: 0,
    })
    .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.pointer_material(MaterialOp::SelectMaterialStage {
        tile,
        node_id: 1,
        step: Some(0),
    })
    .unwrap();
    if matches!(
        notes(&app),
        PatternContentView::Notes {
            ghosts_visible: false,
            ..
        }
    ) {
        app.pointer_material(cadence_app::pointer::MaterialOp::TogglePatternGhosts)
            .unwrap();
    }
    app
}

fn notes(app: &App) -> PatternContentView {
    let pattern = app
        .frame_view(&AudioSnapshot::default(), "")
        .decks
        .into_iter()
        .find_map(|deck| match deck.view {
            DeckView::Pattern(pattern) => Some(pattern),
            _ => None,
        })
        .unwrap();
    assert_eq!(pattern.node_id, Some(1));
    assert_eq!((pattern.page_start, pattern.page_steps), (0, 8));
    pattern.content
}

/// (Sibling MIDI pitch, onset in the source editor, duration in source steps).
fn ghosts(app: &App) -> Vec<(u8, f32, f32)> {
    let PatternContentView::Notes {
        ghost_notes,
        ghosts_visible: true,
        ..
    } = notes(app)
    else {
        panic!("Expected a Notes editor with sibling ghosts enabled")
    };
    let mut events: Vec<_> = ghost_notes
        .into_iter()
        .filter(|g| g.lane_id == 12)
        .map(|g| (g.midi, g.step_rel as f32 + g.offset, g.gate))
        .collect();
    events.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    events
}

#[test]
fn reverse_preserves_fractional_onsets_and_stops_gates_at_step_jumps() {
    let app = inspect(song(
        TransformOp::Reverse,
        vec![
            note(0, 0.0, 0.5),
            note(2, 0.25, 1.5),
            note(7, 0.5, 0.25),
            note(8, 0.0, 0.5),
        ],
    ));
    assert_eq!(
        ghosts(&app),
        [(80, 7.0, 0.5), (82, 5.25, 0.75), (87, 0.5, 0.25)]
    );
}

#[test]
fn double_speed_shows_one_pass_including_the_second_source_step_of_each_song_step() {
    let app = inspect(song(
        TransformOp::TimeScale { num: 2, den: 1 },
        vec![
            note(0, 0.75, 0.5),
            note(1, 0.25, 0.75),
            note(3, 0.75, 0.5),
            note(4, 0.0, 0.5),
        ],
    ));
    assert_eq!(
        ghosts(&app),
        [(80, 1.5, 1.0), (81, 2.5, 1.5), (83, 7.5, 0.5)]
    );
}

#[test]
fn half_speed_includes_later_siblings_with_fractional_positions_and_gates() {
    let app = inspect(song(
        TransformOp::TimeScale { num: 1, den: 2 },
        vec![
            note(1, 0.5, 1.0),
            note(2, 0.25, 1.5),
            note(15, 0.5, 1.0),
            note(16, 0.0, 1.0),
        ],
    ));
    assert_eq!(
        ghosts(&app),
        [(81, 0.75, 0.5), (82, 1.125, 0.75), (95, 7.75, 0.25)]
    );
}

fn stacked(shift: i32, main: u64, side: u64) -> App {
    let mut project = song(
        TransformOp::Shift { steps: shift },
        vec![
            note(0, 0.25, 0.5),
            note(1, 0.25, 0.5),
            note(2, 0.25, 0.5),
            note(7, 0.25, 0.5),
            note(8, 0.25, 0.5),
        ],
    );
    project.nodes.push(Node::named(
        4,
        "Together",
        NodeBody::Apply {
            op: TransformOp::Stack,
            main,
            side: vec![side],
            bypassed: false,
        },
    ));
    project.lanes[0].placements[0].node = 4;
    inspect(project)
}

#[test]
fn each_stack_reader_contributes_only_its_anchored_pass_in_either_input_order() {
    // At song zero the direct reader is in pass 0. The shifted reader is
    // in pass -1, with just two steps left before crossing its own boundary.
    for (main, side) in [(1, 3), (3, 1)] {
        assert_eq!(
            ghosts(&stacked(2, main, side)),
            [
                (80, 0.25, 0.5),
                (80, 6.25, 0.5),
                (81, 1.25, 0.5),
                (81, 7.25, 0.5),
                (82, 2.25, 0.5),
                (87, 7.25, 0.5),
            ]
        );
    }
}

#[test]
fn coincident_stack_readers_draw_each_sibling_once() {
    assert_eq!(
        ghosts(&stacked(0, 1, 3)),
        [
            (80, 0.25, 0.5),
            (81, 1.25, 0.5),
            (82, 2.25, 0.5),
            (87, 7.25, 0.5),
        ]
    );
}

#[test]
fn pinned_occurrence_ignores_a_parallel_placement_reading_the_same_source() {
    let mut project = song(TransformOp::Shift { steps: 0 }, vec![note(1, 0.25, 0.5)]);
    let mut reader = Lane::new(13, "Parallel", 10);
    let mut other = Placement::new(23, 1, 0, 32);
    other.offset_steps = 2;
    reader.placements.push(other);
    project.lanes.push(reader);
    let mut app = inspect(project);
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.view(WorkspaceOp::ToggleTilePin(tile)).unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.view(WorkspaceOp::FocusTile(score)).unwrap();
    app.pointer_score(ScoreOp::SelectArrangePlacement {
        lane_id: 13,
        placement_id: 23,
        start_step: 0,
    })
    .unwrap();
    assert_eq!(
        app.layout()
            .deck(tile)
            .unwrap()
            .state
            .material
            .occurrence
            .unwrap()
            .placement,
        21
    );
    assert_eq!(ghosts(&app), [(81, 1.25, 0.5)]);
}

#[test]
fn concat_reusing_the_same_seed_does_not_superimpose_the_next_visit() {
    let mut project = song(
        TransformOp::Concat,
        vec![note(2, 0.5, 0.5), note(10, 0.5, 0.5)],
    );
    if let NodeBody::Apply { side, .. } = &mut project.nodes[2].body {
        side.push(1);
    }
    assert_eq!(ghosts(&inspect(project)), [(82, 2.5, 0.5)]);
}

#[test]
fn accelerated_reverse_changes_cells_inside_a_song_step() {
    let mut project = song(
        TransformOp::Reverse,
        vec![note(0, 0.75, 0.75), note(1, 0.5, 1.0), note(4, 0.75, 0.5)],
    );
    project.nodes.push(Node::named(
        4,
        "Faster",
        NodeBody::Apply {
            op: TransformOp::TimeScale { num: 3, den: 2 },
            main: 3,
            side: Vec::new(),
            bypassed: false,
        },
    ));
    project.lanes[0].placements[0].node = 4;
    assert_eq!(
        ghosts(&inspect(project)),
        [(80, 6.125, 0.875), (81, 5.25, 0.75), (84, 0.125, 0.75)]
    );
}
