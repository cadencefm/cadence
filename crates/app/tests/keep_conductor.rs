//! A placement is editable only where its conductor can reproduce the take.

use cadence_app::App;
use cadence_core::{
    domain::BarCount,
    material::{
        Boundary, Lane, Launchable, Node, NodeBody, Placement, Project, ValuePoint, ValueUnit,
    },
    mixer::Rack,
    music::NoteEvent,
    params::ValueMode,
    rack::RackPatch,
};

fn song(note: NoteEvent) -> Project {
    let mut project = Project::empty();
    project.root_midi = 60;
    project.bars = BarCount::new(2).unwrap();
    project
        .racks
        .push(Rack::voice(1, "Keys", RackPatch::default_synth()));
    project.nodes.push(Node::named(
        2,
        "Phrase",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note],
        },
    ));
    let mut lane = Lane::new(3, "Lead", 1);
    lane.placements.push(Placement::new(4, 2, 0, 16));
    project.lanes.push(lane);
    project
}

fn record(project: Project, steps: u64, launch: bool) -> App {
    let mut app = App::new_in_memory(project, "harmony.json".into()).unwrap();
    app.live(cadence_app::LoopChange::Span {
        start: 0,
        length: 16,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    if launch {
        app.live(cadence_app::LiveOp::Launch {
            lane: 3,
            entry: Launchable::new(2),
            at: Some(Boundary::Now),
        })
        .unwrap();
    }
    app.live(cadence_app::LiveOp::Advance { steps }).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(false))
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    app
}

fn assert_rejected(app: &mut App, bars: usize) {
    let before = app.document().project().clone();
    let revision = app.document().revision();
    let journal =
        cadence_formats::take::write_take_jsonl(&app.playback().current_take().unwrap()).unwrap();
    let error = app
        .author(cadence_app::ParamOp::KeepRange {
            start_bar: 1,
            end_bar: bars,
        })
        .unwrap_err();
    assert!(error.to_string().contains("conductor"));
    assert_eq!(app.document().revision(), revision);
    assert_eq!(app.document().project(), &before);
    assert_eq!(
        cadence_formats::take::write_take_jsonl(&app.playback().current_take().unwrap()).unwrap(),
        journal
    );
}

fn changing_harmony(note: NoteEvent) -> Project {
    let mut project = song(note);
    project.nodes.push(Node::named(
        5,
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
                    step: 20,
                    value: 2.0,
                },
            ],
        },
    ));
    project.harmony = Some(5);
    project
}

#[test]
fn unfolding_a_loop_across_a_harmony_change_cannot_retune_the_second_pass() {
    for launch in [false, true] {
        let mut app = record(changing_harmony(NoteEvent::degree(0, 1)), 32, launch);
        let replay = app.playback().current_take().unwrap().compile(0).unwrap();
        assert_eq!(replay[0].1.step_events(20)[0].midi, 60);
        assert_rejected(&mut app, 2);
    }
}

#[test]
fn fixed_notes_can_cross_the_same_harmony_change() {
    for launch in [false, true] {
        let mut app = record(changing_harmony(NoteEvent::midi(0, 60)), 32, launch);
        let before = app.document().project().clone();
        app.author(cadence_app::ParamOp::KeepRange {
            start_bar: 1,
            end_bar: 2,
        })
        .unwrap();
        let score = app.document().project().compile().unwrap();
        let replay = app.playback().current_take().unwrap().compile(0).unwrap();
        for step in 0..32 {
            assert_eq!(score.step_events(step), replay[0].1.step_events(step));
        }
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &before);
    }
}

#[test]
fn transposed_song_cannot_claim_its_unchanged_placement_matches_the_take() {
    let mut app = record(song(NoteEvent::degree(0, 1)), 16, false);
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 67,
        scale: app.document().project().scale.clone(),
    })
    .unwrap();
    assert_rejected(&mut app, 1);
}
