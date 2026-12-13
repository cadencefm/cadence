use crate::common::{demo_app, empty_app};
use cadence_app::StudioCommand;
use cadence_app::{
    workflow::SoundChoice, App, ArrangeView, ChainSite, DeckKind, EditScope, Focus,
    InspectionReport, PlacedSound, Workspace,
};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::{
    arrangement_view::EventKey,
    follow::FollowMode,
    material::{
        ContextMode, Edit, Id, Key, Lane, Launchable, Node, NodeBody, NodeValue, PhaseMode,
        Placement, Project, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
    },
    mixer::Rack,
    music::{named_scale, ChordTone, NoteEvent, Pitch, StepChange},
    params::ValueMode,
    rack::{RackPatch, RackTemplate},
};

fn step(degree: i16, gate: f32) -> Option<NoteEvent> {
    Some(NoteEvent::degree(0, degree + 1).with_gate(NoteGate::new(gate).unwrap()))
}
fn step_deg(degree: i16) -> Option<NoteEvent> {
    step(degree, 0.75)
}
fn step_midi(midi: u8) -> Option<NoteEvent> {
    Some(NoteEvent::midi(0, midi))
}
fn rest() -> Option<NoteEvent> {
    None
}
fn slots_to_events(slots: Vec<Option<NoteEvent>>) -> (u32, Vec<NoteEvent>) {
    let length_steps = slots.len().max(1) as u32;
    let events = slots
        .into_iter()
        .enumerate()
        .filter_map(|(idx, ev)| {
            ev.map(|mut e| {
                e.step = idx as u32;
                e
            })
        })
        .collect();
    (length_steps, events)
}
fn placed_synth(app: &mut App, name: &str, notes: Vec<Option<NoteEvent>>) {
    let (length_steps, events) = slots_to_events(notes);
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: name.into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps,
        events,
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
}
fn placed_kit(app: &mut App, name: &str, notes: Vec<Option<NoteEvent>>) {
    let (length_steps, events) = slots_to_events(notes);
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: name.into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Kit)),
        length_steps,
        events,
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
}
fn placed_on_rack(app: &mut App, name: &str, rack: Id, notes: Vec<Option<NoteEvent>>) {
    let (length_steps, events) = slots_to_events(notes);
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: name.into(),
        sound: PlacedSound::Rack(rack),
        length_steps,
        events,
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
}
fn project() -> Project {
    let mut p = Project::empty();
    p.bars = cadence_core::domain::BarCount::new(8).unwrap();
    let (motif_len, motif_events) =
        slots_to_events([0, 2, 4, 7, 6].into_iter().map(|d| step(d, 0.75)).collect());
    p.nodes = vec![
        Node::named(
            1,
            "Motif",
            NodeBody::Notes {
                length_steps: motif_len,
                events: motif_events,
            },
        ),
        Node::named(
            2,
            "Harmony",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 64,
                mode: ValueMode::Hold,
                points: [(0, 0.0), (24, -2.0), (32, 2.0), (56, -1.0)]
                    .into_iter()
                    .map(|(step, value)| ValuePoint { step, value })
                    .collect(),
            },
        ),
        Node::named(
            3,
            "Moving",
            NodeBody::Apply {
                op: TransformOp::Follow,
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        ),
    ];
    for (rack, lane, placement, node) in [(21, 23, 24, 3), (31, 33, 34, 1)] {
        p.racks.push(Rack::voice(
            rack,
            format!("Sound{rack}"),
            RackPatch::default_synth(),
        ));
        p.lanes.push(Lane {
            id: lane,
            name: format!("Lane{lane}"),
            rack,
            voice: VoiceSlots::default(),
            launch: vec![Launchable::new(node)],
            placements: vec![Placement::new(placement, node, 0, 128)],
        });
    }
    p.lanes[0].voice.transpose = Some(12);
    let place = &mut p.lanes[0].placements[0];
    place.start_step = 16;
    place.length_steps = 48;
    place.phase = PhaseMode::Restart;
    place.offset_steps = -3;
    p
}
fn app(p: Project) -> App {
    App::new_in_memory(p, "unused.json".into()).unwrap()
}
fn select(a: &mut App, key: EventKey) {
    a.view(cadence_app::ViewOp::SelectArrangementEvent { event: key })
        .unwrap();
}
fn key(step: u32, tone: u8) -> EventKey {
    EventKey {
        placement: 24,
        song_step: step,
        sub_step: 0,
        tone,
    }
}

#[test]
fn view_menu_commands_and_typed_queries_are_observational() {
    let mut a = app(project());
    let original = a.document().project().clone();
    a.view(cadence_app::Cursor::Score(None, 41)).unwrap();
    a.view(cadence_app::Cursor::Step(3)).unwrap();
    for (keys, view) in [
        (["v", "e"], ArrangeView::Overview),
        (["v", "r"], ArrangeView::Roll),
        (["v", "w"], ArrangeView::Placements),
    ] {
        a.press_keys(keys).unwrap();
        assert_eq!(a.editor().workspace().arrange().view, view);
        assert_eq!(
            (
                a.editor().workspace().arrange().step,
                a.editor().workspace().material_position().step()
            ),
            (41, 3)
        );
    }
    a.press_keys(["v", "Esc"]).unwrap();
    assert_eq!(
        a.editor().workspace().arrange().view,
        ArrangeView::Placements
    );
    a.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    assert_eq!(a.editor().workspace().arrange().view, ArrangeView::Roll);
    a.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Overview,
    })
    .unwrap();
    a.check_revision(Some(0)).unwrap();
    let outcome = a
        .view(cadence_app::ViewOp::InspectArrangementEvent {
            event: Some(key(43, 0)),
        })
        .unwrap();
    let Some(InspectionReport::ArrangementEvent(insp)) = outcome.inspection else {
        panic!("expected ArrangementEvent inspection");
    };
    assert_eq!(insp.note.pattern_time, 24);
    assert_eq!(a.editor().workspace().arrange().view, ArrangeView::Overview);
    assert_eq!(a.document().project(), &original);
    assert_eq!(a.document().revision(), 0);
    assert!(!a.document().dirty());
    assert!(!a.author(cadence_app::HistoryStep::Undo).unwrap().changed);
}

#[test]
fn evaluated_navigation_has_step_chord_lane_and_page_semantics() {
    let mut p = project();
    let NodeBody::Notes { events, .. } = &mut p.nodes[0].body else {
        panic!()
    };
    events[0].chord = vec![
        ChordTone {
            pitch: cadence_core::music::Pitch::Degree {
                degree: 3,
                accidental: 0,
            },
            velocity: Velocity::new(0.7).unwrap(),
            gate: NoteGate::new(1.0).unwrap(),
        },
        ChordTone {
            pitch: cadence_core::music::Pitch::Degree {
                degree: 5,
                accidental: 0,
            },
            velocity: Velocity::new(0.6).unwrap(),
            gate: NoteGate::new(2.0).unwrap(),
        },
    ];
    let mut a = app(p);
    a.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    a.view(cadence_app::Cursor::Score(Some(33), 0)).unwrap();
    let ev_key = |placement: Id, step: u32, tone: u8| EventKey {
        placement,
        song_step: step,
        sub_step: 0,
        tone,
    };
    select(&mut a, ev_key(34, 0, 1));
    assert_eq!(
        (
            a.editor().workspace().arrange().step,
            a.editor().workspace().arrange().event.unwrap().tone
        ),
        (0, 1)
    );
    select(&mut a, ev_key(34, 0, 2));
    assert_eq!(
        (
            a.editor().workspace().arrange().step,
            a.editor().workspace().arrange().event.unwrap().tone
        ),
        (0, 2)
    );
    select(&mut a, ev_key(34, 1, 0));
    assert_eq!(
        (
            a.editor().workspace().arrange().step,
            a.editor().workspace().arrange().event.unwrap().tone
        ),
        (1, 0)
    );
    a.view(cadence_app::Cursor::Score(Some(33), 3)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 3);
    assert!(a.editor().workspace().arrange().event.is_none());
    a.view(cadence_app::Cursor::Score(Some(23), 3)).unwrap();
    assert_eq!(a.editor().workspace().selection().lane(), Some(23));
    assert_eq!(a.editor().workspace().arrange().step, 3);
    a.view(cadence_app::Cursor::Score(Some(33), 3)).unwrap();
    assert_eq!(a.editor().workspace().selection().lane(), Some(33));
    assert_eq!(a.editor().workspace().arrange().step, 3);
    a.view(cadence_app::Cursor::Score(None, 35)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 35);
    a.view(cadence_app::Cursor::Score(None, 127)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 127);
    a.view(cadence_app::Cursor::Score(None, 0)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 0);
    a.press_keys(["v", "w"]).unwrap();
    a.view(cadence_app::Cursor::Score(None, 16)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 16);
    assert_eq!(a.document().revision(), 0);
}

#[test]
fn provenance_follows_each_source_clock_then_restores_the_exact_inspector() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    a.press_keys(["Enter"]).unwrap();
    let inspector = a
        .projection(&Default::default())
        .arrangement_inspection()
        .unwrap();
    assert_eq!(inspector.event.unwrap().midi, 81); // A4 plus lane voice octave.
    assert_eq!(
        (
            inspector.sources[0].node,
            inspector.sources[0].step,
            inspector.sources[0].period
        ),
        (3, 24, 320)
    );
    a.press_keys(["Down"]).unwrap();
    let selected = a
        .projection(&Default::default())
        .arrangement_inspection()
        .unwrap();
    assert_eq!(
        (
            selected.sources[selected.selected].node,
            selected.sources[selected.selected].step
        ),
        (1, 4)
    );
    a.press_keys(["s"]).unwrap();
    assert_eq!(
        (
            a.editor().workspace().workspace(),
            a.editor().workspace().selection().node(),
            a.editor().workspace().material_position().step(),
            a.editor().workspace().pattern_scope()
        ),
        (Workspace::Pattern, Some(1), 4, EditScope::Definition)
    );
    assert_eq!(a.editor().workspace().arrange().step, 43);
    a.press_keys(["Esc"]).unwrap();
    assert!(a
        .projection(&Default::default())
        .is_arrangement_inspection());
    assert_eq!(
        a.projection(&Default::default())
            .arrangement_inspection()
            .unwrap()
            .selected,
        1
    );
    assert_eq!(a.editor().workspace().arrange().event, Some(key(43, 0)));
    a.press_keys(["Down", "Enter"]).unwrap();
    assert_eq!(
        (
            a.editor().workspace().selection().node(),
            a.editor().workspace().material_position().step()
        ),
        (Some(2), 24)
    );
    a.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(
        (
            a.editor().workspace().workspace(),
            a.editor().workspace().focus()
        ),
        (Workspace::Arrange, Focus::Canvas)
    );
    assert!(!a
        .projection(&Default::default())
        .is_arrangement_inspection());
    assert_eq!(a.editor().workspace().arrange().step, 43);
    assert_eq!(a.document().revision(), 0);
}

#[test]
fn local_follow_uses_occurrence_coordinates_and_pre_voice_note_values() {
    let mut p = project();
    p.lanes[0].placements[0].exceptions.push(StepChange {
        step: 27,
        events: vec![NoteEvent::degree(27, 1).with_gate(NoteGate::new(3.0).unwrap())],
    });
    let mut a = app(p);
    select(&mut a, key(43, 0));
    a.press_keys(["Enter"]).unwrap();
    let v = a
        .projection(&Default::default())
        .arrangement_inspection()
        .unwrap();
    assert_eq!(v.event.unwrap().midi, 74); // D4 local intent plus lane voice +12.
    assert!(v
        .sources
        .iter()
        .all(|s| s.role.contains("replaced locally")));
    a.press_keys(["o"]).unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Placement(24)
    );
    assert_eq!(a.editor().workspace().material_position().step(), 27);
    let NodeValue::Notes(notes) = a
        .editor()
        .workspace()
        .material_context(a.document().project())
        .value_at(a.editor().workspace().material_position().step())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        notes[0].pitch,
        cadence_core::music::Pitch::degree(1),
        "local editor stores D4 intent, not the octave-shifted event"
    );
    a.press_keys(["x"]).unwrap();
    assert_eq!(a.document().revision(), 1);
    a.press_keys(["Esc"]).unwrap();
    assert!(a
        .projection(&Default::default())
        .is_arrangement_inspection());
    assert!(
        a.projection(&Default::default())
            .arrangement_inspection()
            .unwrap()
            .error
            .is_some(),
        "removed event does not silently retarget"
    );
    a.press_keys(["Esc", "Ctrl+z"]).unwrap();
    assert!(a
        .editor()
        .workspace()
        .arrange()
        .selected_event(a.document())
        .is_some());
}

#[test]
fn incoming_tail_inspects_and_edits_its_owner_across_a_different_placement() {
    let mut p = project();
    p.lanes[0].voice.transpose = None;
    p.nodes[0].body = NodeBody::Notes {
        length_steps: 16,
        events: vec![NoteEvent::degree(15, 1).with_gate(NoteGate::new(8.0).unwrap())],
    };
    p.nodes.push(Node::named(
        5,
        "Silence",
        NodeBody::Notes {
            length_steps: 16,
            events: Vec::new(),
        },
    ));
    p.lanes[0].placements = vec![Placement::new(24, 1, 0, 16), Placement::new(25, 5, 16, 16)];
    let mut a = app(p);
    a.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    a.view(cadence_app::Cursor::Score(Some(23), 17)).unwrap();
    assert_eq!(a.editor().workspace().selection().placement(), Some(25));
    assert_eq!(a.editor().workspace().arrange().step, 17);
    let note = a
        .editor()
        .workspace()
        .arrange()
        .selected_event(a.document())
        .unwrap();
    assert_eq!(note.key, key(15, 0));
    a.press_keys(["Enter", "o"]).unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Placement(24)
    );
    assert_eq!(a.editor().workspace().material_position().step(), 15);
    assert_eq!(a.editor().workspace().arrange().step, 17);
    a.press_keys(["Esc"]).unwrap();
    assert!(a
        .projection(&Default::default())
        .is_arrangement_inspection());
    assert_eq!(
        a.projection(&Default::default())
            .arrangement_inspection()
            .unwrap()
            .event
            .unwrap()
            .key,
        key(15, 0)
    );
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.editor().workspace().selection().placement(), Some(25));
    assert_eq!(a.editor().workspace().arrange().step, 17);
}

#[test]
fn follow_home_and_instrument_controls_preserve_parked_event_selection() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    a.press_keys(["t", "w"]).unwrap();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 100,
        next_step: 100 + 1,
        playing: true,
        pending: false,
        ..Default::default()
    });
    assert_eq!(
        a.editor()
            .workspace()
            .score_state()
            .page_at(a.playback(), 100, 4)
            .start,
        64
    );
    assert_eq!(a.editor().workspace().arrange().step, 43);
    a.press_keys(["Enter", "i"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
    a.press_keys(["Backspace"]).unwrap();
    assert!(a
        .projection(&Default::default())
        .is_arrangement_inspection());
    assert_eq!(a.editor().workspace().arrange().event, Some(key(43, 0)));
    assert_eq!(a.editor().workspace().arrange().step, 43);
    a.press_keys(["Home"]).unwrap();
    assert_eq!(a.playback().transport_step(), 0);
    assert_eq!(a.editor().workspace().arrange().step, 43);
    assert!(a
        .projection(&Default::default())
        .is_arrangement_inspection());
    a.press_keys(["Esc"]).unwrap();
    a.view(cadence_app::Cursor::Score(None, 44)).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Suspended);
    a.press_keys(["t", "w"]).unwrap();
    assert_eq!(a.playback().follow_mode(), FollowMode::Active);
}

#[test]
fn deleted_or_replaced_objects_cannot_reuse_an_old_event_selection() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    a.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::RemovePlacement { id: 24 },
    })
    .unwrap();
    assert!(a.editor().workspace().arrange().event.is_none());
    assert!(a
        .editor()
        .workspace()
        .arrange()
        .selected_event(a.document())
        .is_none());
    assert!(a
        .view(cadence_app::ViewOp::SelectArrangementEvent { event: key(43, 0) })
        .is_err());
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    select(&mut a, key(43, 0));
    a.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert!(a.editor().workspace().arrange().event.is_none());
    a.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        a.editor().workspace().arrange().event.is_none(),
        "document changes clear ephemeral note identities"
    );
}

#[test]
fn pitch_bank_anchor_stays_parked_through_rests_and_resets_for_another_lane() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    let pitch = a
        .editor()
        .workspace()
        .arrange()
        .selected_event(a.document())
        .unwrap()
        .midi;
    assert_eq!(a.editor().workspace().arrange().pitch_anchor, Some(pitch));
    let original = a.document().project().clone();
    a.press_keys(["v", "r"]).unwrap();
    a.view(cadence_app::Cursor::Score(None, 65)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 65);
    assert!(a
        .editor()
        .workspace()
        .arrange()
        .selected_event(a.document())
        .is_none());
    assert_eq!(a.editor().workspace().arrange().pitch_anchor, Some(pitch));
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 20,
        next_step: 20 + 1,
        playing: true,
        pending: false,
        ..Default::default()
    });
    assert_eq!(
        a.editor().workspace().arrange().pitch_anchor,
        Some(pitch),
        "playback cannot drag the pitch bank"
    );
    a.view(cadence_app::Cursor::Score(Some(33), 65)).unwrap();
    assert_eq!(
        a.editor().workspace().arrange().pitch_anchor,
        Some(
            a.editor()
                .workspace()
                .arrange()
                .selected_event(a.document())
                .unwrap()
                .midi
        )
    );
    a.view(cadence_app::ViewOp::SelectLane { lane: 23 })
        .unwrap();
    assert!(
        a.editor().workspace().arrange().pitch_anchor.is_none(),
        "empty new lane does not inherit another lane's pitch"
    );
    select(&mut a, key(43, 0));
    a.press_keys(["Enter", "Down", "s", "Esc"]).unwrap();
    assert_eq!(a.editor().workspace().arrange().pitch_anchor, Some(pitch));
    assert!(a
        .projection(&Default::default())
        .is_arrangement_inspection());
    assert_eq!(a.document().project(), &original);
    assert_eq!(a.document().revision(), 0);
    a.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert!(a.editor().workspace().arrange().pitch_anchor.is_none());
}

#[test]
fn a_new_lane_can_play_an_instrument_that_another_lane_already_plays() {
    let mut app = empty_app();
    placed_kit(
        &mut app,
        "Kick",
        vec![
            step_midi(36),
            rest(),
            rest(),
            rest(),
            step_midi(36),
            rest(),
            rest(),
            rest(),
        ],
    );
    let kit = app.document().project().racks[0].id;
    placed_synth(
        &mut app,
        "Bass",
        vec![
            step_deg(0),
            rest(),
            rest(),
            rest(),
            step_deg(0),
            rest(),
            rest(),
            rest(),
        ],
    );
    let racks = app.document().project().racks.len();
    let revision = app.document().revision();

    // `PlacedSound::Rack(kit)` shares the existing kit and gives the lane its own row.
    placed_on_rack(
        &mut app,
        "Hats",
        kit,
        vec![
            rest(),
            rest(),
            step_midi(42),
            rest(),
            rest(),
            rest(),
            step_midi(42),
            rest(),
        ],
    );
    assert_eq!(app.document().revision(), revision + 1, "one transaction");
    assert_eq!(app.document().project().racks.len(), racks);
    let hats = app
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "Hats")
        .unwrap();
    assert_eq!(hats.rack, kit);
    // The new lane sits directly below the lane it shares the kit with, above Bass, and
    // Arrange joins the two with a bracket.
    let names: Vec<_> = app
        .document()
        .project()
        .lanes
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Kick", "Hats", "Bass"]);
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    let arrange = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(view) => Some(view),
            _ => None,
        })
        .expect("Arrange is visible");
    let joined: Vec<_> = arrange
        .lanes
        .iter()
        .map(|l| (l.shares_rack_above, l.shares_rack_below))
        .collect();
    assert_eq!(joined, [(false, true), (true, false), (false, false)]);

    // Both lanes reach the kit over the same bars.
    let score = app.document().project().compile().unwrap();
    let kit_index = score.rack_index(kit).unwrap();
    let lanes_heard = |score: &cadence_core::score::ScoreWindow| {
        let mut lanes: Vec<_> = (0..8_u64)
            .flat_map(|step| score.step_events(step).to_vec())
            .filter(|event| usize::from(event.rack_idx) == kit_index)
            .filter_map(|event| event.lane_id)
            .collect();
        lanes.sort_unstable();
        lanes.dedup();
        lanes
    };
    assert_eq!(lanes_heard(&score).len(), 2);

    // The same thing through the typed action targeting an existing rack.
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Clap".into(),
        sound: PlacedSound::Rack(kit),
        length_steps: 1,
        events: vec![NoteEvent::degree(0, 1)
            .with_velocity(Velocity::new(0.8).unwrap())
            .with_gate(NoteGate::new(0.75).unwrap())],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let names: Vec<_> = app
        .document()
        .project()
        .lanes
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Kick", "Hats", "Clap", "Bass"]);
    assert_eq!(app.document().project().racks.len(), racks);

    let missing = app
        .author(cadence_app::ScoreEdit::PlacedLane {
            name: "Ride".into(),
            sound: PlacedSound::Rack(9999),
            length_steps: 1,
            events: vec![NoteEvent::degree(0, 1)],
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap_err();
    assert!(
        missing.to_string().contains("Voice Rack"),
        "expected missing voice rack error, got: {missing}"
    );
}

#[test]
fn loop_region_sets_start_and_length_and_rejects_empty_ranges() {
    let mut app = demo_app();
    app.live(cadence_app::LoopChange::Span {
        start: 64,
        length: 64,
    })
    .unwrap();
    assert_eq!(app.status(), "Looping bars 5–8");
    app.live(cadence_app::LoopChange::Span {
        start: 0,
        length: 16,
    })
    .unwrap();
    assert_eq!(app.status(), "Looping bars 1–1");
    let empty = app
        .live(cadence_app::LoopChange::Span {
            start: 32,
            length: 0,
        })
        .unwrap_err();
    assert_eq!(empty.to_string(), "A loop is at least 1 bar long");
}

#[test]
fn a_placement_local_edit_says_it_changed_only_that_placement() {
    let mut app = demo_app();
    let lane = app.document().project().lanes[0].clone();
    let placement = lane.placements[0].id;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetException {
            placement,
            step: 2,
            events: Some(vec![
                NoteEvent::degree(2, 4).with_gate(NoteGate::new(0.5).unwrap())
            ]),
        },
    })
    .unwrap();
    assert_eq!(
        app.status(),
        format!("{} step 3 changed in this placement only", lane.name)
    );
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetException {
            placement,
            step: 2,
            events: None,
        },
    })
    .unwrap();
    assert_eq!(
        app.status(),
        format!("{} step 3 follows its node again", lane.name)
    );
}

#[test]
fn the_add_launchable_picker_lists_unused_nodes_first() {
    let mut app = demo_app();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Spare".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let spare = app.document().project().nodes.last().unwrap().id;
    assert!(app.document().project().consumers(spare).is_empty());
    assert!(!app
        .document()
        .project()
        .consumers(app.document().project().lanes[0].placements[0].node)
        .is_empty());

    app.press_keys(["g", "w", "c"]).unwrap();
    let picker = app.projection(&Default::default()).picker().unwrap();
    assert_eq!(picker.items[0].0, "Spare");
    assert!(
        picker.items[0].1.ends_with("· unused"),
        "{:?}",
        picker.items[0]
    );
    assert!(picker.items[1..]
        .iter()
        .all(|(_, detail, _)| !detail.ends_with("· unused")));
}

#[test]
fn notes_written_for_a_kit_are_fixed_and_do_not_move_with_the_key() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    placed_kit(
        &mut app,
        "Kick",
        vec![
            step_midi(36),
            rest(),
            rest(),
            rest(),
            step_midi(36),
            rest(),
            rest(),
            rest(),
        ],
    );
    let kit = app.document().project().racks[0].id;
    placed_synth(
        &mut app,
        "Lead",
        vec![
            step_deg(0),
            rest(),
            step_deg(2),
            rest(),
            step_deg(4),
            rest(),
            rest(),
            rest(),
        ],
    );
    let lane_note = |app: &App, lane_name: &str, step_idx: u32| -> NoteEvent {
        let lane = app
            .document()
            .project()
            .lanes
            .iter()
            .find(|l| l.name == lane_name)
            .unwrap();
        let node = app
            .document()
            .project()
            .node(lane.placements[0].node)
            .unwrap();
        match &node.body {
            NodeBody::Notes { events, .. } => {
                events.iter().find(|e| e.step == step_idx).cloned().unwrap()
            }
            other => panic!("expected notes, got {other:?}"),
        }
    };
    assert_eq!(lane_note(&app, "Kick", 0).pitch, Pitch::Midi(36));
    assert_eq!(
        lane_note(&app, "Lead", 0).pitch,
        Pitch::degree(1),
        "a note for a pitched instrument is a degree of the key"
    );
    let sounding = |app: &App, lane_name: &str| {
        let project = app.document().project();
        project.midi_of(lane_note(app, lane_name, 0).pitch)
    };
    assert_eq!((sounding(&app, "Kick"), sounding(&app, "Lead")), (36, 62));

    // The key moves the melody and leaves the kick on its pad.
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 64,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    assert_eq!((sounding(&app, "Kick"), sounding(&app, "Lead")), (36, 64));

    // Fixed MIDI notes and scale degrees coexist in the same node.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Mixed".into()),
        body: NodeBody::Notes {
            length_steps: 2,
            events: vec![NoteEvent::midi(0, 33), NoteEvent::degree(1, 1)],
        },
    })
    .unwrap();
    let mixed = match &app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Mixed"))
        .unwrap()
        .body
    {
        NodeBody::Notes { events, .. } => events.clone(),
        other => panic!("expected notes, got {other:?}"),
    };
    assert_eq!(mixed[0].pitch, Pitch::Midi(33));
    assert_eq!(mixed[1].pitch, Pitch::degree(1));

    // On a new lane of the same kit, fixed MIDI notes stay anchored to their pads too.
    placed_on_rack(
        &mut app,
        "Hats",
        kit,
        vec![rest(), rest(), step_midi(42), rest()],
    );
    assert_eq!(lane_note(&app, "Hats", 2).pitch, Pitch::Midi(42));
}

#[test]
fn editing_a_fixed_note_moves_it_by_semitones_and_shows_it_as_typed() {
    let mut app = empty_app();
    placed_kit(
        &mut app,
        "Kick",
        vec![step_midi(36), rest(), rest(), rest()],
    );
    let node_id = app.document().project().nodes[0].id;
    app.view(cadence_app::ViewOp::SelectNode { node: node_id })
        .unwrap();
    let note_at = |app: &App, step_idx: u32| -> NoteEvent {
        match &app.document().project().node(node_id).unwrap().body {
            NodeBody::Notes { events, .. } => {
                events.iter().find(|e| e.step == step_idx).cloned().unwrap()
            }
            other => panic!("expected notes, got {other:?}"),
        }
    };

    app.press_keys(["2"]).unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: 36,
            voice: 0,
        },
        to_step: 0,
        to_midi: 37,
    })
    .unwrap();
    assert_eq!(note_at(&app, 0).pitch, Pitch::Midi(37), "one semitone up");
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: 37,
            voice: 0,
        },
        to_step: 0,
        to_midi: 49,
    })
    .unwrap();
    assert_eq!(note_at(&app, 0).pitch, Pitch::Midi(49), "an octave up");
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: 49,
            voice: 0,
        },
        to_step: 0,
        to_midi: 48,
    })
    .unwrap();
    assert_eq!(note_at(&app, 0).pitch, Pitch::Midi(48));

    // A new note on an empty step starts on the kit's first pad (`q -> a` Insert Note), and a
    // stacked voice takes the next key up via `q` Note Radial -> Chord & Triad -> Stack Voice.
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 1 })
        .unwrap();
    app.press_keys(["q", "a"]).unwrap();
    let kit_low = app.document().project().racks[0]
        .voice_patch()
        .unwrap()
        .lowest_key()
        .unwrap();
    assert_eq!(note_at(&app, 1).pitch, Pitch::Midi(kit_low));
    app.press_keys(["q", "c", "s"]).unwrap();
    assert_eq!(note_at(&app, 1).chord[0].pitch, Pitch::Midi(kit_low + 1));

    // Direct note painting writes a fixed MIDI note for a kit.
    app.pointer_drag(cadence_app::pointer::DragOp::PaintPatternNote {
        step: 2,
        midi: kit_low,
        gate: 0.9,
    })
    .unwrap();
    assert_eq!(note_at(&app, 2).pitch, Pitch::Midi(kit_low));
}

#[test]
fn every_lane_follows_the_song_harmony_and_feel_unless_its_chain_sets_its_own() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 2 })
        .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Harmony".into()),
        body: NodeBody::Values {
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
    })
    .unwrap();
    let harmony_id = app.editor().workspace().selection().node().unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    let lead_lane = app.document().project().lanes[0].id;
    let lead_node = app.document().project().lanes[0].placements[0].node;
    placed_synth(&mut app, "Bass", vec![step_deg(0); 4]);
    let bass_lane = app.document().project().lanes[1].id;
    let bass_pl = app.document().project().lanes[1].placements[0].id;
    placed_kit(
        &mut app,
        "Kick",
        vec![step_midi(36), rest(), step_midi(36), rest()],
    );

    let heard = |app: &App, lane: usize, step: u64| -> Vec<(f32, u8)> {
        let project = app.document().project();
        let lane_id = project.lanes[lane].id;
        let score = project.compile().unwrap();
        let origins: Vec<_> = score
            .provenance
            .iter()
            .filter(|o| o.lane == lane_id && u64::from(o.song_step) == step)
            .map(|o| o.rack)
            .collect();
        score
            .step_events(step)
            .iter()
            .filter(|event| {
                origins
                    .iter()
                    .any(|rack| score.rack_index(*rack) == Some(usize::from(event.rack_idx)))
            })
            .map(|event| (event.offset, event.midi))
            .collect()
    };
    let tonic = heard(&app, 0, 16)[0].1;

    // One action and every lane follows: no transform is wired into any chain.
    app.author(cadence_app::ScoreEdit::SetSongHarmony {
        node: Some(harmony_id),
    })
    .unwrap();
    assert_eq!(app.status(), "Every lane follows Harmony");
    assert_eq!(heard(&app, 0, 0)[0].1, tonic);
    assert_eq!(
        heard(&app, 0, 16)[0].1,
        tonic + 5,
        "the lead is up a fourth in bar 2"
    );
    assert_eq!(heard(&app, 1, 16)[0].1, tonic + 5, "so is the bass");
    assert_eq!(heard(&app, 2, 16)[0].1, 36, "the kick stays on its pad");
    assert_eq!(
        app.document().project().nodes.len(),
        4,
        "nothing was derived"
    );

    // Swing is set once, on the song.
    app.author(cadence_app::ScoreEdit::SetSongFeel { amount: Some(0.20) })
        .unwrap();
    assert_eq!(app.status(), "Every lane swings 20%");
    assert!((heard(&app, 0, 1)[0].0 - 0.2).abs() < 1e-4);
    assert!((heard(&app, 1, 1)[0].0 - 0.2).abs() < 1e-4);
    assert!(heard(&app, 0, 0)[0].0.abs() < 1e-4);

    // The chrome says where the song harmony and feel come from.
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    assert_eq!(
        frame.chrome.song_context.as_deref(),
        Some("follows Harmony · swing 20%")
    );

    // A lane with a swing of its own keeps it; it still follows the harmony.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(bass_pl),
        transform: TransformOp::Swing { amount: 0.05 },
        side: Vec::new(),
        name: None,
    })
    .unwrap();
    assert!((heard(&app, 1, 1)[0].0 - 0.05).abs() < 1e-4);
    assert_eq!(heard(&app, 1, 16)[0].1, tonic + 5);
    let _ = (lead_lane, bass_lane);

    // Both are single undo steps, and both can be switched off.
    app.author(cadence_app::ScoreEdit::SetSongFeel { amount: None })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetSongHarmony { node: None })
        .unwrap();
    assert_eq!(heard(&app, 0, 16)[0].1, tonic);
    assert!(heard(&app, 0, 1)[0].0.abs() < 1e-4);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(heard(&app, 0, 16)[0].1, tonic + 5);

    let wrong = app
        .author(cadence_app::ScoreEdit::SetSongHarmony {
            node: Some(lead_node),
        })
        .unwrap_err();
    assert!(wrong.to_string().contains("degree curve"), "{wrong}");
    let too_much = app
        .author(cadence_app::ScoreEdit::SetSongFeel { amount: Some(0.60) })
        .unwrap_err();
    assert!(too_much.to_string().contains("0..=0.45"), "{too_much}");
}

#[test]
fn song_properties_cycles_the_harmony_and_nudges_the_feel() {
    let mut app = empty_app();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Verse".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Chorus".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 2.0,
            }],
        },
    })
    .unwrap();
    app.press_keys(["Ctrl+i"]).unwrap();
    let row = |app: &App, label: &str| -> String {
        app.projection(&Default::default())
            .song_properties()
            .unwrap()
            .rows
            .into_iter()
            .find(|r| r.label == label)
            .map(|r| r.value)
            .unwrap()
    };
    assert_eq!(row(&app, "Harmony"), "none");
    assert_eq!(row(&app, "Feel"), "straight");

    // Rows: Title (0), Tempo (1), Bars (2), Time Signature (3), End Rule (4), Key Root (5), Scale (6), Harmony (7), Feel (8).
    let harmony_row_idx = app
        .projection(&Default::default())
        .song_properties()
        .unwrap()
        .rows
        .iter()
        .position(|r| r.label == "Harmony")
        .expect("Harmony row");
    for _ in 0..harmony_row_idx {
        app.press_keys(["Down"]).unwrap();
    }
    app.press_keys(["Right"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "Verse");
    app.press_keys(["Right"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "Chorus");
    app.press_keys(["Right"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "none", "the cycle includes none");
    app.press_keys(["Left"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "Chorus");

    app.press_keys(["Down", "Right", "Right", "Right", "Shift+Right"])
        .unwrap();
    assert_eq!(row(&app, "Feel"), "swing 8%");
    assert_eq!(app.document().project().feel, Some(0.08));
    app.press_keys(["Shift+Left", "Left", "Left", "Left"])
        .unwrap();
    assert_eq!(row(&app, "Feel"), "straight");
    assert_eq!(app.document().project().feel, None);
}

#[test]
fn a_section_can_set_its_own_key_and_harmony() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 4 })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Lift".into()),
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
    let lift_id = app.editor().workspace().selection().node().unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    let lead_node = app.document().project().lanes[0].placements[0].node;
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.document().project().sections[1].id;

    let midi_at = |app: &App, step: u64| {
        app.document()
            .project()
            .compile()
            .unwrap()
            .step_events(step)[0]
            .midi
    };
    assert_eq!((midi_at(&app, 0), midi_at(&app, 32)), (62, 62));

    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: chorus,
        key: Some(Key {
            root_midi: 65,
            scale: named_scale("major").unwrap(),
        }),
    })
    .unwrap();
    assert_eq!(midi_at(&app, 0), 62, "the verse stays in D minor");
    assert_eq!(midi_at(&app, 32), 65, "the chorus is in F major");

    // The chorus harmony runs from the chorus's first step.
    app.author(cadence_app::ScoreEdit::SetSectionHarmony {
        section: chorus,
        harmony: Some(lift_id),
    })
    .unwrap();
    assert_eq!(midi_at(&app, 32), 65);
    assert_eq!(
        midi_at(&app, 40),
        69,
        "two degrees up from step 8 of the chorus"
    );
    assert_eq!(midi_at(&app, 8), 62, "the verse has no harmony");

    // Arrange names what the section sets, and the chrome shows the key at the playhead.
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    let arrange = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(view) => Some(view),
            _ => None,
        })
        .unwrap();
    assert_eq!(arrange.sections[0].context, None);
    assert_eq!(
        arrange.sections[1].context.as_deref(),
        Some("F4 Major · follows Lift")
    );
    assert_eq!(frame.chrome.root_note, "D4");

    // Renaming or resizing the section keeps what it sets.
    app.author(cadence_app::ScoreEdit::RenameSection {
        section: chorus,
        name: "Refrain".into(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::ResizeSection {
        section: chorus,
        length_steps: 16,
    })
    .unwrap();
    let refrain = &app.document().project().sections[1];
    assert!(refrain.conductor.key.is_some() && refrain.conductor.harmony.is_some());

    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: chorus,
        key: None,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetSectionHarmony {
        section: chorus,
        harmony: None,
    })
    .unwrap();
    assert_eq!(midi_at(&app, 32), 62);
    let wrong = app
        .author(cadence_app::ScoreEdit::SetSectionHarmony {
            section: chorus,
            harmony: Some(lead_node),
        })
        .unwrap_err();
    assert!(wrong.to_string().contains("degree curve"), "{wrong}");
}

#[test]
fn a_note_recorded_while_the_song_plays_plays_back_as_it_was_played() {
    use cadence_core::runtime::MidiMessage;
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 4 })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Harmony".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 64,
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
    })
    .unwrap();
    let harmony_id = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::SetSongHarmony {
        node: Some(harmony_id),
    })
    .unwrap();
    placed_synth(&mut app, "Lead", vec![rest(); 16]);
    let lead_lane = app.document().project().lanes[0].id;
    let lead_node = app.document().project().lanes[0].placements[0].node;
    app.author(cadence_app::ScoreEdit::UpdateLane {
        lane: lead_lane,
        rack: None,
        voice: Some(VoiceSlots {
            transpose: Some(12),
            ..Default::default()
        }),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: chorus,
        key: Some(Key {
            root_midi: 65,
            scale: named_scale("major").unwrap(),
        }),
    })
    .unwrap();
    app.view(cadence_app::ViewOp::SelectNode { node: lead_node })
        .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleMidiRecord)
        .unwrap();

    // Play A4 (MIDI 69) at three places: under the plain song, under the harmony, and in
    // the chorus key. Each time the lane is heard an octave up.
    let heard_at = |app: &App, step: u64| -> Vec<u8> {
        app.document()
            .project()
            .compile()
            .unwrap()
            .step_events(step)
            .iter()
            .map(|event| event.midi)
            .collect()
    };
    for (step, pattern_step) in [(2_u64, 2_u32), (19, 3), (37, 5)] {
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.hardware(MidiMessage::NoteOn {
            channel: 0,
            note: 69,
            velocity: 100,
        })
        .unwrap();
        app.hardware(MidiMessage::NoteOff {
            channel: 0,
            note: 69,
        })
        .unwrap();
        assert_eq!(
            heard_at(&app, step),
            [69],
            "step {step} plays back the A that was played"
        );
        let written = match &app.document().project().node(lead_node).unwrap().body {
            NodeBody::Notes { events, .. } => {
                events
                    .iter()
                    .find(|e| e.step == pattern_step)
                    .unwrap()
                    .pitch
            }
            other => panic!("expected notes, got {other:?}"),
        };
        assert!(
            matches!(written, Pitch::Degree { .. }),
            "a pitched lane records degrees"
        );
    }

    // Entering a note while stopped spells it in the song key, as the Pattern deck shows it.
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 0,
        next_step: 0,
        playing: false,
        pending: false,
        ..Default::default()
    });
    app.view(cadence_app::Cursor::Step(8)).unwrap();
    app.hardware(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 100,
    })
    .unwrap();
    let written = match &app.document().project().node(lead_node).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 8).unwrap().pitch,
        other => panic!("expected notes, got {other:?}"),
    };
    assert_eq!(written, Pitch::degree(1));
}

fn arrange_bands(app: &App) -> Vec<(String, u32, bool)> {
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(view) => Some(
                view.sections
                    .iter()
                    .map(|band| (band.name.clone(), band.start_step / 16 + 1, band.active))
                    .collect(),
            ),
            _ => None,
        })
        .expect("the Arrange deck")
}

#[test]
fn a_section_is_defined_once_and_placed_as_instances() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.document().project().sections[1].id;
    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: chorus,
        key: Some(Key {
            root_midi: 65,
            scale: named_scale("major").unwrap(),
        }),
    })
    .unwrap();
    let midi_at = |app: &App, step: u64| {
        app.document()
            .project()
            .compile()
            .unwrap()
            .step_events(step)[0]
            .midi
    };

    // Placed again, the chorus brings its key to the new place. One definition, two instances.
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    let verse_inst2 = app.document().project().instances.last().unwrap().id;
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: chorus,
        start_step: 96,
    })
    .unwrap();
    let chorus_inst2 = app.document().project().instances.last().unwrap().id;
    assert_eq!(app.document().project().sections.len(), 2);
    assert_eq!(app.document().project().instances_of(chorus).len(), 2);
    assert_eq!(
        [0, 32, 64, 96].map(|step| midi_at(&app, step)),
        [62, 65, 62, 65]
    );
    assert_eq!(
        arrange_bands(&app)
            .iter()
            .map(|(name, bar, _)| (name.as_str(), *bar))
            .collect::<Vec<_>>(),
        [("Verse", 1), ("Chorus", 3), ("Verse", 5), ("Chorus", 7)]
    );

    // Changing the definition changes every instance.
    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: chorus,
        key: None,
    })
    .unwrap();
    assert_eq!((midi_at(&app, 32), midi_at(&app, 96)), (62, 62));
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!((midi_at(&app, 32), midi_at(&app, 96)), (65, 65));

    // Instances do not lie over one another.
    let over = app
        .author(cadence_app::ScoreEdit::PlaceSection {
            section: chorus,
            start_step: 48,
        })
        .unwrap_err();
    assert!(over.to_string().contains("over one another"), "{over}");

    // Unplacing and moving individual instances by ID.
    app.author(cadence_app::ScoreEdit::UnplaceSection {
        instance: verse_inst2,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::MoveSectionInstance {
        instance: chorus_inst2,
        start_step: 64,
    })
    .unwrap();
    assert_eq!(
        arrange_bands(&app)
            .iter()
            .map(|(name, bar, _)| (name.as_str(), *bar))
            .collect::<Vec<_>>(),
        [("Verse", 1), ("Chorus", 3), ("Chorus", 5)]
    );
    let verse_inst1 = app.document().project().instances_of(verse)[0].id;
    app.author(cadence_app::ScoreEdit::MoveSectionInstance {
        instance: verse_inst1,
        start_step: 96,
    })
    .unwrap();
    assert_eq!(
        app.document().project().instances_of(verse)[0].start_step,
        96
    );

    // Placing past the end makes the song longer.
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse,
        start_step: 160,
    })
    .unwrap();
    assert_eq!(app.document().project().bars.get(), 12);

    // Deleting the section takes its instances with it; undo brings both back.
    app.author(cadence_app::ScoreEdit::DeleteSection { section: chorus })
        .unwrap();
    assert!(app
        .document()
        .project()
        .instances
        .iter()
        .all(|i| i.section != chorus));
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().instances_of(chorus).len(), 2);
}

#[test]
fn a_section_key_goes_to_its_next_instance_and_wraps_to_the_first() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.document().project().sections[1].id;
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: chorus,
        start_step: 96,
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();

    // Stopped: the Chorus key steps through its instances from the cursor and wraps.
    assert_eq!(app.editor().workspace().arrange().step, 0);
    app.press_keys(["Alt+2"]).unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 32);
    app.press_keys(["Alt+2"]).unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 96);
    app.press_keys(["Alt+2"]).unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 32);

    // The band under the playhead is the one that is lit, not every instance of it.
    let bands = arrange_bands(&app);
    assert_eq!(
        bands
            .iter()
            .map(|(_, _, active)| *active)
            .collect::<Vec<_>>(),
        [false, true, false, false]
    );

    // Playing in the first verse, the Verse key queues the second one at the end of this one.
    app.live(cadence_app::LiveOp::CueSong {
        step: 4,
        play: true,
    })
    .unwrap();
    app.press_keys(["Alt+1"]).unwrap();
    let (at, segment) = app
        .playback()
        .performance()
        .pending_timeline()
        .expect("a queued jump");
    assert_eq!(segment.song, 64, "the next verse");
    assert_eq!(
        app.playback().song_position(at - 1),
        31,
        "it lands after the last step of the verse being heard"
    );

    // Moving the cursor into a section instance lets `LoopSection` (`t -> e`) target that instance.
    app.live(cadence_app::LiveOp::Stop).unwrap();
    app.view(cadence_app::Cursor::Score(None, 70)).unwrap();
    app.press_keys(["t", "e"]).unwrap();
    assert_eq!(
        app.playback()
            .playing_loop()
            .or(app.playback().loop_region()),
        Some((64, 96))
    );
}

/// Every note the song plays, as `(step, midi)`.
fn song_notes(app: &App) -> Vec<(u64, u8)> {
    let score = app.document().project().compile().unwrap();
    (0..app.document().project().arrangement_steps() as u64)
        .flat_map(|step| {
            score
                .step_events(step)
                .iter()
                .map(move |event| (step, event.midi))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn arrange_blocks(app: &App, lane: usize) -> Vec<(String, u32, u32, Option<String>)> {
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(view) => Some(
                view.lanes[lane]
                    .placements
                    .iter()
                    .map(|block| {
                        (
                            block.node_name.clone(),
                            block.start_step / 16 + 1,
                            block.length_steps / 16,
                            block.section.clone(),
                        )
                    })
                    .collect(),
            ),
            _ => None,
        })
        .expect("the Arrange deck")
}

#[test]
fn a_section_captures_what_the_song_plays_and_every_instance_plays_it() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    // Five steps against a sixteen-step bar, so the song's clock lands it differently in
    // every bar; and a second lane that stays on the song.
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    placed_synth(&mut app, "Bass", vec![step_deg(7)]);
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.document().project().sections[0].id;
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let before = song_notes(&app);
    let at = |notes: &[(u64, u8)], from: u64, len: u64| -> Vec<(u64, u8)> {
        notes
            .iter()
            .filter(|(step, _)| (from..from + len).contains(step))
            .map(|(step, midi)| (step - from, *midi))
            .collect()
    };

    // Capturing changes nothing that is heard: the Verse now owns bars 1–2 of both lanes.
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    assert_eq!(song_notes(&app), before);
    assert_eq!(app.document().project().sections[0].items.len(), 2);
    assert_eq!(
        arrange_blocks(&app, 0),
        [
            ("Notes".to_string(), 1, 2, Some("Verse".to_string())),
            ("Notes".to_string(), 3, 6, None)
        ]
    );
    assert!(app.status().contains("on 2 lanes"), "{}", app.status());
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    assert!(app.status().contains("already owns"), "{}", app.status());

    // Placed again, the Verse plays there what it plays in bars 1–2, over the song.
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    let placed = song_notes(&app);
    assert_eq!(at(&placed, 64, 32), at(&before, 0, 32));
    assert_ne!(
        at(&before, 64, 32),
        at(&before, 0, 32),
        "the song had other notes there"
    );
    assert_eq!(
        at(&placed, 32, 32),
        at(&before, 32, 32),
        "between them the song is as it was"
    );
    assert_eq!(
        arrange_blocks(&app, 0),
        [
            ("Notes".to_string(), 1, 2, Some("Verse".to_string())),
            ("Notes".to_string(), 3, 2, None),
            ("Notes".to_string(), 5, 2, Some("Verse".to_string())),
            ("Notes".to_string(), 7, 2, None)
        ]
    );

    // The cursor on a section's block selects it, like a placement of the song.
    let lead_lane_id = app.document().project().lanes[0].id;
    app.view(cadence_app::Cursor::Score(Some(lead_lane_id), 64))
        .unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(app.document().project().sections[0].items[0].id())
    );
    assert_eq!(
        app.editor().workspace().selection().node(),
        app.document().project().sections[0].items[0]
            .as_play()
            .map(|p| p.node)
    );
    assert_eq!(
        app.editor().workspace().selection().lane(),
        Some(lead_lane_id)
    );
    // Enter opens the block's Material Rack and says whose block it is.
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(
        app.status()
            .contains("This block is Verse's · changes reach every Verse"),
        "{}",
        app.status()
    );
    assert!(app.editor().workspace().pattern_canvas_focused());
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    // One bar to the left is bar 4, which the song plays itself.
    app.view(cadence_app::Cursor::Score(Some(lead_lane_id), 48))
        .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 48);
    assert!(
        app.editor().workspace().selection().placement().is_some(),
        "a placement of the song is selected"
    );

    // Detaching writes an instance back to the song without changing what is heard.
    app.author(cadence_app::ScoreEdit::DetachSection {
        section: verse,
        at_step: Some(64),
    })
    .unwrap();
    assert_eq!(song_notes(&app), placed);
    assert_eq!(app.document().project().instances.len(), 1);
    assert_eq!(
        arrange_blocks(&app, 0)[2].3,
        None,
        "bars 5–6 are the song's own"
    );
    assert!(
        app.status().contains("Bars 5–6 are the song's own again"),
        "{}",
        app.status()
    );

    // Capturing somewhere the section is not placed makes the section what is heard
    // there, places it there, and the first instance follows.
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse,
        at_step: Some(96),
    })
    .unwrap();
    let recaptured = song_notes(&app);
    assert_eq!(
        at(&recaptured, 96, 32),
        at(&placed, 96, 32),
        "bars 7–8 sound as they did"
    );
    assert_eq!(
        at(&recaptured, 0, 32),
        at(&placed, 96, 32),
        "and bars 1–2 now play the same"
    );
    assert_eq!(app.document().project().instances.len(), 2);

    // Each step is one undo.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(song_notes(&app), placed);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(song_notes(&app), before);
    assert!(app.document().project().sections[0].items.is_empty());
}

#[test]
fn an_override_kept_over_a_sections_block_becomes_that_instances_own() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    // A second Notes node that the Lead lane can launch.
    let lane = app.document().project().lanes[0].id;
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Fill".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 10), NoteEvent::degree(2, 10)],
        },
    })
    .unwrap();
    let fill = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane,
        entry: Launchable::new(fill),
    })
    .unwrap();
    let song_before = app.document().project().lanes[0].placements.clone();
    let notes_before = song_notes(&app);
    let in_bars = |notes: &[(u64, u8)], from: u64, len: u64| -> Vec<(u64, u8)> {
        notes
            .iter()
            .filter(|(step, _)| (from..from + len).contains(step))
            .map(|(step, midi)| (step - from, *midi))
            .collect()
    };

    // Launched over the first Verse and kept: the Verse plays that lane there, so what
    // was heard is kept as that instance's own, above the section's block.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane,
        entry: Launchable::new(fill),
        at: Some(cadence_core::material::Boundary::Now),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap();
    app.press_keys(["Alt+c"]).unwrap();
    let own = |app: &App| app.document().project().instances[0].overrides.clone();
    assert_eq!(own(&app).len(), 1);
    assert_eq!(
        (
            own(&app)[0].lane(),
            own(&app)[0].as_play().unwrap().node,
            own(&app)[0].start_step()
        ),
        (lane, fill, 0)
    );
    assert_eq!(
        app.document().project().lanes[0].placements,
        song_before,
        "nothing is left on the song under the Verse"
    );
    assert!(app.document().project().instances[1].overrides.is_empty());

    // It keeps growing with the playhead, still as the instance's own.
    let first_length = own(&app)[0].length_steps();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    assert!(own(&app)[0].length_steps() > first_length);
    assert_eq!(app.document().project().lanes[0].placements, song_before);
    app.live(cadence_app::LiveOp::Stop).unwrap();

    // The first Verse plays the fill where it was kept; the second is as it was.
    let kept = own(&app)[0].length_steps() as u64;
    let notes = song_notes(&app);
    assert_ne!(in_bars(&notes, 0, kept), in_bars(&notes_before, 0, kept));
    assert_eq!(in_bars(&notes, 64, 32), in_bars(&notes_before, 64, 32));
    assert_eq!(
        in_bars(&notes, kept, 32 - kept),
        in_bars(&notes_before, kept, 32 - kept)
    );

    // Arrange marks the block as this instance's own, and the keys edit it here only.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lane), 0)).unwrap();
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    let arrange = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(view) => Some(view),
            _ => None,
        })
        .unwrap();
    let first = &arrange.lanes[0].placements[0];
    assert!(first.own && first.selected && first.section.as_deref() == Some("Verse"));
    assert!(arrange.lanes[0]
        .placements
        .iter()
        .all(|block| !block.linked));
    app.press_keys(["x"]).unwrap();
    assert!(own(&app).is_empty());
    assert!(
        app.status().contains("the section's plays here again"),
        "{}",
        app.status()
    );
    assert_eq!(song_notes(&app), notes_before);
}

#[test]
fn a_sections_block_can_be_made_one_instances_own() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    let second_inst = app.document().project().instances[1].id;
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let notes_before = song_notes(&app);

    // In the second Verse, make the block that Verse's own. Nothing changes in sound.
    app.view(cadence_app::Cursor::Score(None, 64)).unwrap();
    app.author(cadence_app::ScoreEdit::OwnSectionBlock { placement: None })
        .unwrap();
    assert_eq!(app.document().project().instances[1].overrides.len(), 1);
    assert_eq!(song_notes(&app), notes_before);
    assert!(
        app.author(cadence_app::ScoreEdit::OwnSectionBlock { placement: None })
            .is_err(),
        "already its own"
    );

    // Now pointer resizing changes the second Verse only.
    let lead_lane_id = app.document().project().lanes[0].id;
    let own_block_id = app.document().project().instances[1].overrides[0].id();
    app.pointer_drag(cadence_app::pointer::DragOp::ResizeArrangePlacement {
        lane_id: lead_lane_id,
        placement_id: own_block_id,
        new_length_steps: 16,
    })
    .unwrap();
    assert!(app.status().contains("in this Verse"), "{}", app.status());
    assert_eq!(
        app.document().project().instances[1].overrides[0].length_steps(),
        16
    );
    assert_eq!(
        app.document().project().sections[0].items[0].length_steps(),
        32
    );
    let notes = song_notes(&app);
    let first: Vec<_> = notes.iter().filter(|(step, _)| *step < 32).collect();
    let before_first: Vec<_> = notes_before.iter().filter(|(step, _)| *step < 32).collect();
    assert_eq!(first, before_first, "the first Verse is untouched");

    // Detaching the instance writes back what it plays, its own block included, so the
    // bars sound as they did.
    let with_own = song_notes(&app);
    app.author(cadence_app::ScoreEdit::DetachSection {
        section: verse,
        at_step: Some(64),
    })
    .unwrap();
    assert_eq!(song_notes(&app), with_own);
    assert_eq!(app.document().project().instances.len(), 1);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().instances[1].overrides.len(), 1);

    // Moving the instance takes what is its own along; removing it gives the section's back.
    app.author(cadence_app::ScoreEdit::MoveSectionInstance {
        instance: second_inst,
        start_step: 96,
    })
    .unwrap();
    assert_eq!(app.document().project().instances[1].start_step, 96);
    assert_eq!(app.document().project().instances[1].overrides.len(), 1);
    app.view(cadence_app::Cursor::Score(None, 96)).unwrap();
    app.press_keys(["x"]).unwrap();
    assert!(app.document().project().instances[1].overrides.is_empty());
}

#[test]
fn the_palette_places_captures_and_detaches_a_section_at_the_cursor() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let verse = app.document().project().sections[0].id;

    // With the cursor inside the Verse, the palette offers to capture and to detach.
    app.view(cadence_app::Cursor::Score(None, 4)).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("`capture verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.document().project().sections[0].items.len(), 1);

    // Elsewhere it offers to place the section there.
    app.view(cadence_app::Cursor::Score(None, 4 * 16 + 3))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("`verse here"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .instances_of(verse)
            .iter()
            .map(|instance| instance.start_step)
            .collect::<Vec<_>>(),
        [0, 64]
    );

    // Detaching at the cursor writes that instance back to the song.
    app.press_keys([
        cadence_app::KeyStep::text("`detach verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.document().project().instances_of(verse).len(), 1);
    assert!(
        app.status().contains("the song's own again"),
        "{}",
        app.status()
    );

    // Away from every instance, the section can be redefined from the cursor's bar.
    app.view(cadence_app::Cursor::Score(None, 6 * 16)).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("`redefine verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .instances_of(verse)
            .iter()
            .map(|instance| instance.start_step)
            .collect::<Vec<_>>(),
        [0, 96]
    );
}

#[test]
fn the_placement_keys_edit_a_sections_block_in_every_instance() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse_id,
        at_step: None,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse_id,
        start_step: 64,
    })
    .unwrap();
    // The song's own Lead in bars 5–8 lies under the second verse; take it away so that
    // the two verses have nothing but the section to play.
    let under = app.document().project().lanes[0].placements[0].id;
    app.author(cadence_app::ScoreEdit::DeletePlacement { placement: under })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let verse = |app: &App| app.document().project().sections[0].clone();
    let blocks = |app: &App, lane: usize| -> Vec<(u32, u32, bool)> {
        arrange_blocks(app, lane)
            .into_iter()
            .map(|(_, bar, bars, section)| (bar, bars, section.is_some()))
            .collect()
    };
    // The two instances always play the same notes.
    let instances_agree = |app: &App| {
        let notes = song_notes(app);
        let in_bars = |from: u64| -> Vec<(u64, u8)> {
            notes
                .iter()
                .filter(|(step, _)| (from..from + 64).contains(step))
                .map(|(step, midi)| (step - from, *midi))
                .collect()
        };
        let (second, first) = (in_bars(64), in_bars(0));
        let differ = first
            .iter()
            .zip(&second)
            .position(|(a, b)| a != b)
            .or((first.len() != second.len()).then_some(first.len().min(second.len())));
        assert_eq!(
            differ.map(|at| (first.get(at), second.get(at), first.len(), second.len())),
            None,
            "the two verses differ"
        );
    };
    assert_eq!(blocks(&app, 0), [(1, 4, true), (5, 4, true)]);

    // Resizing the block via pointer resizes it in both verses.
    let lead_lane0 = app.document().project().lanes[0].id;
    let first_item_id = verse(&app).items[0].id();
    app.pointer_drag(cadence_app::pointer::DragOp::ResizeArrangePlacement {
        lane_id: lead_lane0,
        placement_id: first_item_id,
        new_length_steps: 32,
    })
    .unwrap();
    assert_eq!(verse(&app).items[0].length_steps(), 32);
    assert_eq!(blocks(&app, 0), [(1, 2, true), (5, 2, true)]);
    assert!(app.status().contains("in every Verse"), "{}", app.status());
    instances_agree(&app);

    // Duplicating (`d`) puts a second block after it in the section, and so in both verses.
    app.press_keys(["d"]).unwrap();
    assert_eq!(verse(&app).items.len(), 2);
    assert_eq!(
        app.editor().workspace().arrange().step,
        32,
        "the cursor is on the copy"
    );
    assert_eq!(
        blocks(&app, 0),
        [(1, 2, true), (3, 2, true), (5, 2, true), (7, 2, true)]
    );
    instances_agree(&app);

    // A block cannot lie over another of its section's blocks, while dragging right past
    // the section end creates an overhanging tail (and dragging left brings it back).
    let copy_item_id = verse(&app).items[1].id();
    assert!(
        app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
            lane_id: lead_lane0,
            placement_id: copy_item_id,
            new_start_step: 28,
        })
        .is_err(),
        "the first block is there"
    );
    assert_eq!(verse(&app).items[1].start_step(), 32);
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        lane_id: lead_lane0,
        placement_id: copy_item_id,
        new_start_step: 36,
    })
    .unwrap();
    assert_eq!(verse(&app).items[1].start_step(), 36);
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        lane_id: lead_lane0,
        placement_id: copy_item_id,
        new_start_step: 32,
    })
    .unwrap();
    assert_eq!(verse(&app).items[1].start_step(), 32);

    // Deleting it (`x`) removes it from both verses; undo brings it back.
    app.press_keys(["x"]).unwrap();
    assert_eq!(verse(&app).items.len(), 1);
    assert!(
        app.status().contains("from every Verse"),
        "{}",
        app.status()
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(verse(&app).items.len(), 2);
    app.author(cadence_app::HistoryStep::Redo).unwrap();

    // Moving the remaining block along in the second verse moves it in both verses, and the cursor with it.
    app.view(cadence_app::Cursor::Score(None, 64)).unwrap();
    let rem_item_id = verse(&app).items[0].id();
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        lane_id: lead_lane0,
        placement_id: rem_item_id,
        new_start_step: 68,
    })
    .unwrap();
    assert_eq!(verse(&app).items[0].start_step(), 4);
    assert_eq!(
        app.editor().workspace().arrange().step,
        68,
        "still in the second verse"
    );
    instances_agree(&app);

    // Moving it to another lane moves it there in both verses.
    // Place Bass from step 0 so it runs under both verses.
    placed_synth(&mut app, "Bass", vec![step_deg(7)]);
    let lead_lane = app.document().project().lanes[0].id;
    let bass_lane = app.document().project().lanes[1].id;
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 8))
        .unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(lead_lane));
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(verse(&app).items[0].id()),
        "on the Verse's block"
    );
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        lane_id: bass_lane,
        placement_id: rem_item_id,
        new_start_step: 4,
    })
    .unwrap();
    assert_eq!(verse(&app).items[0].lane(), bass_lane);
    assert_eq!(app.editor().workspace().selection().lane(), Some(bass_lane));
    assert!(blocks(&app, 0).iter().all(|(_, _, in_section)| !in_section));
    assert_eq!(
        blocks(&app, 1)
            .iter()
            .filter(|(_, _, in_section)| *in_section)
            .count(),
        2
    );
    instances_agree(&app);
}

#[test]
fn a_sections_block_has_everything_a_placement_of_the_song_has() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    let lead_rack = app.document().project().racks[0].id;
    placed_on_rack(
        &mut app,
        "Answer",
        lead_rack,
        [7, 6, 5, 4].into_iter().map(step_deg).collect(),
    );
    let answer_node = app.document().project().lanes[1].placements[0].node;
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse_id,
        at_step: None,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse_id,
        start_step: 64,
    })
    .unwrap();
    for lane in 0..app.document().project().lanes.len() {
        while let Some(under) = app.document().project().lanes[lane]
            .placements
            .first()
            .map(|p| p.id)
        {
            app.author(cadence_app::ScoreEdit::DeletePlacement { placement: under })
                .unwrap();
        }
    }
    let verse = |app: &App| app.document().project().sections[0].clone();
    let lead_lane = app.document().project().lanes[0].id;
    let block = verse(&app)
        .items
        .iter()
        .find(|item| item.lane() == lead_lane)
        .expect("the Verse plays Lead")
        .id();
    let item = |app: &App| {
        verse(app)
            .items
            .iter()
            .find(|item| item.id() == block)
            .unwrap()
            .as_play()
            .unwrap()
            .clone()
    };
    let heard = |app: &App, from: u64| -> Vec<(u64, u8)> {
        song_notes(app)
            .into_iter()
            .filter(|(step, _)| (from..from + 64).contains(step))
            .map(|(step, midi)| (step - from, midi))
            .collect()
    };

    // In the second verse, Enter opens the block in Material Rack and projects B05 in Score's inline bar.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 64))
        .unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(block)
    );
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(block)
    );
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), block)
            .unwrap()
            .start_step(),
        64
    );
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    let inline_bar = frame
        .decks
        .iter()
        .find_map(|deck| match &deck.view {
            cadence_app::view::DeckView::Arrange(view) => view.inline_bar.clone(),
            _ => None,
        })
        .expect("Score inline bar for selected placement");
    match inline_bar.kind {
        cadence_app::view::ScoreInlineBarKind::Placement {
            start_label,
            scope_label,
            ..
        } => {
            assert_eq!(start_label, "5.1");
            assert_eq!(scope_label, "Section");
        }
        other => panic!("expected Placement inline bar, got {other:?}"),
    }

    // Its phase steps through the three clocks a section's block can read; its offset is
    // the one written in the section.
    app.view(cadence_app::ViewOp::SelectPlacement { placement: block })
        .unwrap();
    assert_eq!(
        app.editor().workspace().arrange().step,
        64,
        "still in the second verse"
    );
    assert_eq!(item(&app).phase, PhaseMode::Section);
    app.pointer_score(cadence_app::pointer::ScoreOp::CyclePlacementPhase {
        placement_id: block,
    })
    .unwrap();
    assert_eq!(item(&app).phase, PhaseMode::Restart);
    app.pointer_score(cadence_app::pointer::ScoreOp::CyclePlacementPhase {
        placement_id: block,
    })
    .unwrap();
    assert_eq!(item(&app).phase, PhaseMode::Song);
    assert_ne!(
        heard(&app, 0),
        heard(&app, 64),
        "on the song's clock the verses differ"
    );
    app.pointer_score(cadence_app::pointer::ScoreOp::CyclePlacementPhase {
        placement_id: block,
    })
    .unwrap();
    assert_eq!(item(&app).phase, PhaseMode::Section);
    assert_eq!(heard(&app, 0), heard(&app, 64));
    app.pointer_drag(cadence_app::pointer::DragOp::SetPlacementOffset {
        placement_id: block,
        offset_steps: 1,
    })
    .unwrap();
    assert_eq!(item(&app).offset_steps, 1);
    assert_eq!(heard(&app, 0), heard(&app, 64));
    app.pointer_drag(cadence_app::pointer::DragOp::SetPlacementOffset {
        placement_id: block,
        offset_steps: 0,
    })
    .unwrap();
    assert_eq!(item(&app).offset_steps, 0);

    // A local exception written on the block is the section's: both verses play it.
    let before = heard(&app, 0);
    app.view(cadence_app::ViewOp::OpenLocalScope {
        placement: Some(block),
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().pattern_scope(),
        EditScope::Placement(block)
    );
    let midi_step0 = before[0].1;
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: midi_step0,
            voice: 0,
        },
        to_step: 0,
        to_midi: midi_step0 + 2,
    })
    .unwrap();
    assert_eq!(item(&app).exceptions.len(), 1);
    assert_ne!(heard(&app, 0), before);
    assert_eq!(heard(&app, 0), heard(&app, 64));
    app.press_keys(["Esc"]).unwrap();

    // Action::UpdatePlacement reaches a section block by its ID too.
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: block,
        node: None,
        start_step: None,
        length_steps: Some(32),
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();
    assert_eq!(item(&app).length_steps, 32);
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: block,
        node: None,
        start_step: None,
        length_steps: None,
        phase: Some(PhaseMode::Section),
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();

    // Copy and paste put a copy after it in the section, so in both verses.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 64))
        .unwrap();
    app.press_keys(["Ctrl+c", "Ctrl+v"]).unwrap();
    let on_lead: Vec<_> = verse(&app)
        .items
        .iter()
        .filter(|item| item.lane() == lead_lane)
        .filter_map(|item| item.as_play())
        .map(|pl| (pl.start_step, pl.length_steps, pl.phase))
        .collect();
    assert_eq!(
        on_lead,
        [(0, 32, PhaseMode::Section), (32, 32, PhaseMode::Section)]
    );
    assert!(app.document().project().lanes[0].placements.is_empty());
    assert_eq!(heard(&app, 0), heard(&app, 64));
    // Pasting after the end of Verse creates a valid overhanging tail; pasting on top of an
    // existing block in the same section still rejects overlap.
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(
        verse(&app)
            .items
            .iter()
            .filter(|item| item.lane() == lead_lane)
            .count(),
        3
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 96))
        .unwrap();
    let overlap = app.press_keys(["Ctrl+Shift+V"]).unwrap_err();
    assert!(
        overlap.to_string().contains("lie over each other"),
        "{overlap}"
    );

    // The copy can play another node: the choice is the section's.
    let copy = app
        .editor()
        .workspace()
        .selection()
        .placement()
        .expect("the pasted copy");
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: copy,
        node: Some(answer_node),
        start_step: None,
        length_steps: None,
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();
    assert!(verse(&app)
        .items
        .iter()
        .any(|item| item.id() == copy && item.as_play().is_some_and(|p| p.node == answer_node)));
    assert_eq!(heard(&app, 0), heard(&app, 64));
}

#[test]
fn the_views_that_follow_placements_see_a_sections_blocks() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 4 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    assert!(app.document().project().lanes[0].placements.is_empty());
    let item = app.document().project().sections[0].items[0].id();

    // A note the Verse plays can be inspected like any other: its provenance names the
    // lane and the block that made it.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Overview,
    })
    .unwrap();
    select(
        &mut app,
        EventKey {
            placement: item,
            song_step: 2,
            sub_step: 0,
            tone: 0,
        },
    );
    app.press_keys(["Enter"]).unwrap();
    assert!(app
        .projection(&Default::default())
        .is_arrangement_inspection());
    let inspector = app
        .projection(&Default::default())
        .arrangement_inspection()
        .expect("the inspector opens for a note a section plays");
    assert_eq!(inspector.error, None);
    assert!(inspector.event.is_some());
    assert!(
        inspector
            .summary
            .iter()
            .any(|line| line.contains("lane Lead")),
        "{:?}",
        inspector.summary
    );
    app.press_keys(["Esc"]).unwrap();

    // The Pattern deck does not call the node unused: it is placed, by the Verse.
    let node = app.document().project().sections[0].items[0]
        .as_play()
        .unwrap()
        .node;
    app.view(cadence_app::ViewOp::SelectNode { node }).unwrap();
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    let status = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Pattern(view) => Some(view.playback_status.clone()),
            _ => None,
        })
        .expect("the Pattern deck");
    assert!(!status.contains("Unused"), "{status}");
}

#[test]
fn placement_scope_row_and_typed_section_actions_work_end_to_end() {
    use cadence_core::music::EndRule;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 12 })
        .unwrap();
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Lead".into(),
        sound: PlacedSound::New(SoundChoice::Preset("init".into())),
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 0), NoteEvent::degree(2, 2)],
        start_step: 0,
        duration_steps: Some(64),
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();

    // Create a harmony node and wire song harmony/feel/end-rule via typed Actions.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Prog".into()),
        body: NodeBody::Values {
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
                    value: 3.0,
                },
            ],
        },
    })
    .unwrap();
    let prog = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::SetSongHarmony { node: Some(prog) })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetSongFeel { amount: Some(0.15) })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetEndRule {
        rule: EndRule::Stop,
    })
    .unwrap();
    assert_eq!(app.document().project().harmony, Some(prog));
    assert!((app.document().project().feel.unwrap() - 0.15).abs() < 1e-4);

    // Create, capture, place twice, resize, rename, set key/harmony, move, and loop a section.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let sec_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: sec_id,
        at_step: Some(0),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: sec_id,
        start_step: 64,
    })
    .unwrap();
    assert_eq!(app.document().project().instances.len(), 2);
    let second_inst = app.document().project().instances[1].id;

    app.author(cadence_app::ScoreEdit::MoveSectionInstance {
        instance: second_inst,
        start_step: 96,
    })
    .unwrap();
    assert_eq!(app.document().project().instances[1].start_step, 96);

    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: sec_id,
        key: Some(Key {
            root_midi: 62,
            scale: named_scale("dorian").unwrap(),
        }),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetSectionHarmony {
        section: sec_id,
        harmony: Some(prog),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::ResizeSection {
        section: sec_id,
        length_steps: 48,
    })
    .unwrap();
    assert_eq!(app.document().project().sections[0].length_steps, 48);
    app.author(cadence_app::ScoreEdit::RenameSection {
        section: sec_id,
        name: "Hook".into(),
    })
    .unwrap();
    assert_eq!(app.document().project().sections[0].name, "Hook");

    // Loop actions.
    app.live(cadence_app::LoopChange::Section(sec_id)).unwrap();
    assert!(app.playback().playing_loop().is_some());
    app.live(cadence_app::LoopChange::Disable).unwrap();
    assert!(app.playback().playing_loop().is_none());
    app.live(cadence_app::LoopChange::Span {
        start: 0,
        length: 32,
    })
    .unwrap();
    assert!(app.playback().playing_loop().is_some());
    app.live(cadence_app::LoopChange::Clear).unwrap();
    assert!(app.playback().playing_loop().is_none());

    // Open the shared section block in Score and toggle its Own / Shared scope via inline bar op.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(None, 96)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(
        !app.status().contains(":section"),
        "block reach status must stay concise and human-readable: {}",
        app.status()
    );
    let shared_pl_id = app
        .editor()
        .workspace()
        .selection()
        .placement()
        .expect("selected section block");
    let scope_of = |app: &App| -> &'static str {
        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
        fv.decks
            .iter()
            .find_map(|d| match &d.view {
                cadence_app::view::DeckView::Arrange(a) => {
                    a.inline_bar.as_ref().and_then(|b| match &b.kind {
                        cadence_app::view::ScoreInlineBarKind::Placement {
                            scope_label, ..
                        } => Some(*scope_label),
                        _ => None,
                    })
                }
                _ => None,
            })
            .expect("Placement scope in Score inline bar")
    };
    assert_eq!(scope_of(&app), "Section");

    // Toggling `Own` promotes the block to this instance's own override cleanly.
    app.pointer_score(cadence_app::pointer::ScoreOp::TogglePlacementOwn {
        placement_id: shared_pl_id,
    })
    .unwrap();
    assert_eq!(scope_of(&app), "This visit");
    assert_eq!(app.document().project().instances[1].overrides.len(), 1);

    // Update placement clock atomically via Action::UpdatePlacement.
    let own_id = app.document().project().instances[1].overrides[0].id();
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: own_id,
        node: None,
        start_step: None,
        length_steps: Some(32),
        phase: Some(PhaseMode::Restart),
        offset_steps: Some(4),
        context: None,
        voice: None,
    })
    .unwrap();
    let ov_pl = app.document().project().instances[1].overrides[0]
        .as_play()
        .unwrap();
    assert_eq!(ov_pl.length_steps, 32);
    assert_eq!(ov_pl.phase, PhaseMode::Restart);
    assert_eq!(ov_pl.offset_steps, 4);

    // Toggling `Own` again reverts cleanly to the shared section block.
    app.pointer_score(cadence_app::pointer::ScoreOp::TogglePlacementOwn {
        placement_id: own_id,
    })
    .unwrap();
    assert_eq!(scope_of(&app), "Section");
    assert!(app.document().project().instances[1].overrides.is_empty());

    // Opening placement-local step exceptions via Score inline bar op opens Placement scope cleanly.
    let cur_pl = app.editor().workspace().selection().placement().unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenPlacementLocalSteps {
        placement_id: cur_pl,
    })
    .unwrap();
    assert!(matches!(
        app.editor().workspace().pattern_scope(),
        cadence_app::EditScope::Placement(_)
    ));

    // UnplaceSection removes the second instance cleanly.
    app.author(cadence_app::ScoreEdit::UnplaceSection {
        instance: second_inst,
    })
    .unwrap();
    assert_eq!(app.document().project().instances.len(), 1);
}

#[test]
fn silence_lane_action_targets_sections_instances_song_toggles_and_updates_views() {
    use cadence_core::material::Item;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 6 })
        .unwrap(); // 96 steps
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 5].into_iter().map(step_deg).collect(),
    );
    let lead_lane = app.document().project().lanes[0].id;

    // Create Chorus (32 steps) at bar 1 (0) and bar 3 (32), and capture bar 1 into Chorus.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let chorus_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: chorus_id,
        at_step: Some(0),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: chorus_id,
        start_step: 32,
    })
    .unwrap();
    let inst2_id = app.document().project().instances[1].id;
    // Clear Song sheet over bar 3..4 (32..64) so Chorus owns bars 1..4, while Song sheet owns bars 5..6 (64..96).
    let song_pl_id = app.document().project().lanes[0].placements[0].id;
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: song_pl_id,
        node: None,
        start_step: Some(64),
        length_steps: Some(32),
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();

    // Score inline bar represents the Play block cleanly by node name.
    let play_item_id = app.document().project().sections[0].items[0].id();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    app.view(cadence_app::ViewOp::SelectPlacement {
        placement: play_item_id,
    })
    .unwrap();
    let fv_play = app.frame_view(&AudioSnapshot::default(), "ready");
    let play_bar = fv_play
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(v) => v.inline_bar.clone(),
            _ => None,
        })
        .expect("Score inline bar for Play block");
    assert!(matches!(
        play_bar.kind,
        cadence_app::view::ScoreInlineBarKind::Placement {
            is_silence: false,
            ref node_name,
            ..
        } if node_name == "Notes"
    ));

    // 1. Explicit section silence at 8..16 writes Item::Silence on Chorus (affects both instances).
    app.author(cadence_app::ScoreEdit::SilenceLane {
        lane: lead_lane,
        start_step: 8,
        length_steps: 8,
        section: Some(chorus_id),
        instance: None,
    })
    .unwrap();
    let silence_id = app.document().project().sections[0]
        .items
        .iter()
        .find_map(|item| match item {
            Item::Silence {
                id,
                start_step: 8,
                length_steps: 8,
                ..
            } => Some(*id),
            _ => None,
        })
        .expect("section silence item at 8..16");

    let score = app.document().project().compile().unwrap();
    for step in [8u64, 12, 15, 40, 44, 47] {
        assert!(
            score.step_events(step).is_empty(),
            "section silence must suppress both Chorus instances at step {step}"
        );
    }
    for step in [0u64, 7, 16, 32, 39, 48] {
        assert!(
            !score.step_events(step).is_empty(),
            "Chorus still plays outside silence at step {step}"
        );
    }

    // Score inline bar and Arrange view represent Silence cleanly.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::ViewOp::SelectPlacement {
        placement: silence_id,
    })
    .unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    let arr = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Arrange view");
    assert!(matches!(
        arr.inline_bar.as_ref().map(|b| &b.kind),
        Some(cadence_app::view::ScoreInlineBarKind::Placement {
            placement_id,
            is_silence: true,
            ..
        }) if *placement_id == silence_id
    ));
    assert!(
        arr.lanes[0]
            .placements
            .iter()
            .any(|b| b.id == silence_id && b.node_name == "Silence"),
        "Arrange view must expose Silence block"
    );

    // Repeating SilenceLane with the exact same section span toggles it off cleanly (and undo restores it).
    app.author(cadence_app::ScoreEdit::SilenceLane {
        lane: lead_lane,
        start_step: 8,
        length_steps: 8,
        section: Some(chorus_id),
        instance: None,
    })
    .unwrap();
    assert!(app.document().project().sections[0]
        .items
        .iter()
        .all(|item| !item.is_silence()));
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().sections[0]
        .items
        .iter()
        .any(|item| item.is_silence()));
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert!(app.document().project().sections[0]
        .items
        .iter()
        .all(|item| !item.is_silence()));

    // 2. Implicit covering section instance: silencing 48..56 (inside inst 2) writes an instance
    // override (local 16..24), leaving inst 1 (16..24) untouched; repeating toggles it off.
    app.author(cadence_app::ScoreEdit::SilenceLane {
        lane: lead_lane,
        start_step: 48,
        length_steps: 8,
        section: None,
        instance: None,
    })
    .unwrap();
    assert!(app.document().project().instances[1]
        .overrides
        .iter()
        .any(|item| {
            matches!(
                item,
                Item::Silence {
                    lane,
                    start_step: 16,
                    length_steps: 8,
                    ..
                } if *lane == lead_lane
            )
        }));
    let score2 = app.document().project().compile().unwrap();
    assert!(!score2.step_events(16).is_empty(), "inst 1 unaffected");
    assert!(score2.step_events(48).is_empty(), "inst 2 silenced");

    app.author(cadence_app::ScoreEdit::SilenceLane {
        lane: lead_lane,
        start_step: 48,
        length_steps: 8,
        section: None,
        instance: None,
    })
    .unwrap();
    assert!(app.document().project().instances[1].overrides.is_empty());

    // 3. Explicit instance override on inst 2 (song 36..40 -> local 4..8).
    app.author(cadence_app::ScoreEdit::SilenceLane {
        lane: lead_lane,
        start_step: 36,
        length_steps: 4,
        section: None,
        instance: Some(inst2_id),
    })
    .unwrap();
    assert!(app.document().project().instances[1]
        .overrides
        .iter()
        .any(|item| {
            matches!(
                item,
                Item::Silence {
                    start_step: 4,
                    length_steps: 4,
                    ..
                }
            )
        }));

    // 4. Outside any section, SilenceLane clears the Song sheet placement range cleanly.
    app.author(cadence_app::ScoreEdit::SilenceLane {
        lane: lead_lane,
        start_step: 64,
        length_steps: 16,
        section: None,
        instance: None,
    })
    .unwrap();
    assert_eq!(app.document().project().lanes[0].placements.len(), 1);
    assert_eq!(
        app.document().project().lanes[0].placements[0].start_step,
        80
    );
    assert_eq!(
        app.document().project().lanes[0].placements[0].length_steps,
        16
    );
}

#[test]
fn own_section_block_preserves_negative_pickup_and_pointer_drag_slides_into_pickup() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 6 })
        .unwrap(); // 96 steps
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 6].into_iter().map(step_deg).collect(),
    );
    let lead_lane = app.document().project().lanes[0].id;
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Alt".into()),
        body: NodeBody::Notes {
            length_steps: 1,
            events: vec![NoteEvent::degree(0, 8)],
        },
    })
    .unwrap();
    let alt_node = app.editor().workspace().selection().node().unwrap();

    // Place Chorus (32 steps) at bar 2 (step 16) and bar 4 (step 48).
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 16,
        length_steps: 32,
    })
    .unwrap();
    let chorus_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: chorus_id,
        at_step: Some(16),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: chorus_id,
        start_step: 48,
    })
    .unwrap();
    // Remove the remaining Song sheet placements on Lead so only Chorus plays.
    let song_ids: Vec<Id> = app.document().project().lanes[0]
        .placements
        .iter()
        .map(|p| p.id)
        .collect();
    for id in song_ids {
        app.author(cadence_app::ScoreEdit::DeletePlacement { placement: id })
            .unwrap();
    }

    // Slide the section item left into pickup territory (start_step = -4) via pointer drag!
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 16))
        .unwrap();
    let sec_item_0 = app.document().project().sections[0].items[0].id();
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        lane_id: lead_lane,
        placement_id: sec_item_0,
        new_start_step: 12,
    })
    .unwrap();
    assert_eq!(
        app.document().project().sections[0].items[0].start_step(),
        -4,
        "sliding a section block left via pointer drag must create a negative-start pickup"
    );
    let shared_pickup_id = app.document().project().sections[0].items[0].id();
    let score_before = app.document().project().compile().unwrap();
    assert!(
        !score_before.step_events(12).is_empty(),
        "inst 1 pickup plays at step 12"
    );
    assert!(
        !score_before.step_events(44).is_empty(),
        "inst 2 pickup plays at step 44"
    );

    // Own the pickup in instance 2 (cursor at step 44 inside the pickup overhang before inst 2!).
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 44))
        .unwrap();
    app.author(cadence_app::ScoreEdit::OwnSectionBlock {
        placement: Some(shared_pickup_id),
    })
    .unwrap();
    assert_eq!(app.document().project().instances[1].overrides.len(), 1);
    let owned_item = &app.document().project().instances[1].overrides[0];
    assert_eq!(
        owned_item.start_step(),
        -4,
        "owning a negative-start section pickup must preserve its negative start_step"
    );
    let owned_id = owned_item.id();

    // Retarget the owned pickup to Alt: inst 2 plays Alt from step 44..76 (no ghost section
    // pickup bleed at 44..48!), while inst 1 still plays Lead from step 12..44.
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: owned_id,
        node: Some(alt_node),
        start_step: None,
        length_steps: None,
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();
    let score_after = app.document().project().compile().unwrap();
    let inst1_pickup = score_after.step_events(12)[0].midi;
    let inst2_pickup = score_after.step_events(44)[0].midi;
    assert_ne!(
        inst1_pickup, inst2_pickup,
        "owned pickup at inst 2 must override inst 2 without changing inst 1"
    );
    assert_eq!(
        score_after.step_events(44).len(),
        1,
        "section pickup must not bleed under owned pickup"
    );

    // Reverting restores the shared section pickup cleanly.
    app.author(cadence_app::ScoreEdit::RevertSectionBlock {
        placement: owned_id,
    })
    .unwrap();
    assert!(app.document().project().instances[1].overrides.is_empty());
    let score_reverted = app.document().project().compile().unwrap();
    assert_eq!(score_reverted.step_events(44)[0].midi, inst1_pickup);
}

#[test]
fn keeping_a_muted_lane_over_a_section_emits_silence_overrides() {
    use cadence_core::material::Item;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 4 })
        .unwrap(); // 64 steps
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 5].into_iter().map(step_deg).collect(),
    );
    let lead_lane = app.document().project().lanes[0].id;

    // Capture bar 1..2 into Verse (32 steps) and place Verse twice (0..32 and 32..64).
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: verse_id,
        at_step: Some(0),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse_id,
        start_step: 32,
    })
    .unwrap();
    let song_ids: Vec<Id> = app.document().project().lanes[0]
        .placements
        .iter()
        .map(|p| p.id)
        .collect();
    for id in song_ids {
        app.author(cadence_app::ScoreEdit::DeletePlacement { placement: id })
            .unwrap();
    }

    // Record a 2-bar take where bar 1 plays Lead and bar 2 mutes Lead.
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.live(cadence_app::LiveOp::set_lane_muted(lead_lane, true))
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    app.live(cadence_app::LiveOp::set_lane_muted(lead_lane, false))
        .unwrap();

    // Keep bars 1..2 of the take: bar 2's mute over Verse instance 1 must become Item::Silence!
    app.author(cadence_app::ParamOp::KeepRange {
        start_bar: 1,
        end_bar: 2,
    })
    .unwrap();
    assert!(
        app.document().project().instances[0]
            .overrides
            .iter()
            .any(|item| {
                matches!(
                    item,
                    Item::Silence {
                        lane,
                        start_step: 16,
                        length_steps: 16,
                        ..
                    } if *lane == lead_lane
                )
            }),
        "muting a lane over a section and keeping must emit Item::Silence override: {:?}",
        app.document().project().instances[0].overrides
    );
    assert!(app.document().project().instances[1].overrides.is_empty());

    let score = app.document().project().compile().unwrap();
    for step in 0..16u64 {
        assert!(
            !score.step_events(step).is_empty(),
            "bar 1 still plays at {step}"
        );
    }
    for step in 16..32u64 {
        assert!(
            score.step_events(step).is_empty(),
            "bar 2 must be silenced by Item::Silence override at {step}"
        );
    }
    for step in 32..64u64 {
        assert!(
            !score.step_events(step).is_empty(),
            "second Verse instance remains untouched at {step}"
        );
    }

    // Undo removes the silence override cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().instances[0].overrides.is_empty());
}

#[test]
fn reorder_chain_swaps_adjacent_transforms_and_refuses_shared_or_incompatible() {
    let mut app = empty_app();
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 7].into_iter().map(step_deg).collect(),
    );
    let lead_lane = app.document().project().lanes[0].id;
    let pl_id = app.document().project().lanes[0].placements[0].id;
    let motif_id = app.document().project().lanes[0].placements[0].node;
    let rack_id = app.document().project().racks[0].id;
    let site = ChainSite::Placement(pl_id);

    // Wrap Motif -> Transpose (+2 st) -> Shift (1 step).
    app.author(cadence_app::MaterialEdit::Wrap {
        site,
        transform: TransformOp::Transpose { semitones: 2 },
        side: Vec::new(),
        name: Some("Up".into()),
    })
    .unwrap();
    let up_id = app.document().project().lanes[0].placements[0].node;
    app.author(cadence_app::MaterialEdit::Wrap {
        site,
        transform: TransformOp::Shift { steps: 1 },
        side: Vec::new(),
        name: Some("Slide".into()),
    })
    .unwrap();
    let slide_id = app.document().project().lanes[0].placements[0].node;
    assert_eq!(
        app.document().project().lanes[0].placements[0].node,
        slide_id
    );

    // Chain order is source-first: [Motif, Up, Slide].
    // Move Up later (+1) past Slide: new order is Motif -> Slide -> Up.
    app.author(cadence_app::MaterialEdit::ReorderChain {
        site,
        stage: up_id,
        direction: 1,
    })
    .unwrap();
    assert_eq!(app.document().project().lanes[0].placements[0].node, up_id);
    assert!(matches!(
        app.document().project().node(up_id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Transpose { .. },
            main,
            ..
        } if main == slide_id
    ));
    assert!(matches!(
        app.document().project().node(slide_id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Shift { .. },
            main,
            ..
        } if main == motif_id
    ));

    // Undo restores original order Motif -> Up -> Slide cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project().lanes[0].placements[0].node,
        slide_id
    );
    assert!(matches!(
        app.document().project().node(slide_id).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Shift { .. },
            main,
            ..
        } if main == up_id
    ));

    // Swapping from the other direction (Slide, direction -1) produces the same swapped order.
    app.author(cadence_app::MaterialEdit::ReorderChain {
        site,
        stage: slide_id,
        direction: -1,
    })
    .unwrap();
    assert_eq!(app.document().project().lanes[0].placements[0].node, up_id);
    app.author(cadence_app::HistoryStep::Undo).unwrap();

    // Shared transform refusal: adding `up_id` to launch slots gives it 2 readers.
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: lead_lane,
        entry: Launchable::new(up_id),
    })
    .unwrap();
    let before_shared = app.document().project().clone();
    let err = app
        .author(cadence_app::MaterialEdit::ReorderChain {
            site,
            stage: up_id,
            direction: 1,
        })
        .expect_err("reordering across a shared transform must fail cleanly");
    assert!(
        err.to_string().to_lowercase().contains("shared")
            || err.to_string().to_lowercase().contains("reader"),
        "expected shared-reader refusal message, got: {err}"
    );
    assert_eq!(app.document().project(), &before_shared);

    // Incompatible type refusal: chain is [Vals, Comb, CombUp]; moving CombUp earlier
    // below NotesFromValues cannot work because NotesFromValues expects Values, not Notes!
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Rhy".into()),
        body: NodeBody::Rhythm {
            steps: vec![true, false, true, false],
        },
    })
    .unwrap();
    let rhy_id = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Vals".into()),
        body: NodeBody::Values {
            period: 4,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 2,
                    value: 4.0,
                },
            ],
        },
    })
    .unwrap();
    let vals_id = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Comb".into()),
        body: NodeBody::Apply {
            op: TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::DEFAULT,
            },
            bypassed: false,
            main: vals_id,
            side: vec![rhy_id],
        },
    })
    .unwrap();
    let comb_id = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "CombLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let comb_lane = app.document().project().lanes.last().unwrap().id;
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: comb_lane,
        node: comb_id,
        start_step: 0,
        length_steps: 16,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let comb_pl = app.document().project().lane(comb_lane).unwrap().placements[0].id;
    let comb_site = ChainSite::Placement(comb_pl);
    app.author(cadence_app::MaterialEdit::Wrap {
        site: comb_site,
        transform: TransformOp::Transpose { semitones: 3 },
        side: Vec::new(),
        name: Some("CombUp".into()),
    })
    .unwrap();
    let comb_up_id = app.document().project().lane(comb_lane).unwrap().placements[0].node;
    let before_incompat = app.document().project().clone();
    assert!(
        app.author(cadence_app::MaterialEdit::ReorderChain {
            site: comb_site,
            stage: comb_up_id,
            direction: -1,
        })
        .is_err(),
        "swapping Transpose below NotesFromValues must be rejected as type-incompatible"
    );
    assert_eq!(app.document().project(), &before_incompat);
}

#[test]
fn extract_rhythm_contour_actions_and_section_offset_display_normalization() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 12 })
        .unwrap(); // 192 steps
    placed_synth(
        &mut app,
        "Lead",
        vec![step_deg(0), rest(), step_deg(4), step_deg(2)],
    );
    placed_synth(&mut app, "Hats", vec![step_deg(0); 4]);
    let lead_node = app.document().project().lanes[0].placements[0].node;
    let hats_pl = app.document().project().lanes[1].placements[0].id;

    // 1. ExtractRhythm & ExtractContour actions create valid nodes, select them, and undo/redo cleanly.
    app.author(cadence_app::MaterialEdit::ExtractRhythm {
        source: lead_node,
        name: None,
    })
    .unwrap();
    let rhy_id = app
        .editor()
        .workspace()
        .selection()
        .node()
        .expect("extracted rhythm selected");
    assert_eq!(
        app.document().project().node(rhy_id).unwrap().body,
        NodeBody::Rhythm {
            steps: vec![true, false, true, true],
        }
    );
    let rhy_name_1 = app
        .document()
        .project()
        .node(rhy_id)
        .unwrap()
        .display_name();
    app.author(cadence_app::MaterialEdit::ExtractRhythm {
        source: lead_node,
        name: None,
    })
    .unwrap();
    let rhy_id_2 = app.editor().workspace().selection().node().unwrap();
    assert_ne!(
        app.document()
            .project()
            .node(rhy_id_2)
            .unwrap()
            .display_name(),
        rhy_name_1,
        "repeated auto-named extraction must pick a unique name"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().node(rhy_id_2).is_none());

    app.author(cadence_app::MaterialEdit::ExtractContour {
        source: lead_node,
        name: Some("Lead Contour".into()),
    })
    .unwrap();
    let contour_id = app
        .editor()
        .workspace()
        .selection()
        .node()
        .expect("extracted contour selected");
    let contour = app.document().project().node(contour_id).unwrap();
    assert_eq!(contour.name_str(), Some("Lead Contour"));
    assert!(matches!(
        &contour.body,
        NodeBody::Values {
            period: 4,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points,
        } if points.len() == 3
    ));
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().node(contour_id).is_none());
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert!(app.document().project().node(contour_id).is_some());

    // 2. Capture at bar 9 (step 128): strictly periodic Lead normalizes offset_steps 128 -> 0,
    // while Chance-wrapped Hats preserves exact offset_steps == 128.
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(hats_pl),
        transform: TransformOp::Chance {
            probability: 0.75,
            seed: 1,
        },
        side: Vec::new(),
        name: Some("HatsChance".into()),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 128,
        length_steps: 32,
    })
    .unwrap();
    let chorus_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: chorus_id,
        at_step: Some(128),
    })
    .unwrap();
    let chorus = &app.document().project().sections[0];
    let lead_item = chorus.items[0].as_play().unwrap();
    let hats_item = chorus.items[1].as_play().unwrap();
    assert_eq!(
        lead_item.offset_steps, 0,
        "periodic 4-step node captured at step 128 normalizes 128 % 4 -> 0"
    );
    assert_eq!(
        hats_item.offset_steps, 128,
        "Chance node preserves exact time-hashed offset_steps == 128"
    );

    // 3. Score inline bar normalizes displayed section-clock Offset modulo period for periodic
    // nodes (10 % 4 -> +2 stp) while keeping non-periodic Chance exact (+128 stp).
    let lead_item_id = lead_item.id;
    let hats_item_id = hats_item.id;
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: lead_item_id,
        node: None,
        start_step: None,
        length_steps: None,
        phase: Some(PhaseMode::Section),
        offset_steps: Some(10),
        context: None,
        voice: None,
    })
    .unwrap();
    let offset_display = |app: &mut App, id: Id| -> String {
        app.view(cadence_app::ViewOp::SelectPlacement { placement: id })
            .unwrap();
        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
        fv.decks
            .iter()
            .find_map(|d| match &d.view {
                cadence_app::view::DeckView::Arrange(a) => {
                    a.inline_bar.as_ref().and_then(|b| match &b.kind {
                        cadence_app::view::ScoreInlineBarKind::Placement {
                            offset_label, ..
                        } => Some(offset_label.clone()),
                        _ => None,
                    })
                }
                _ => None,
            })
            .expect("Placement offset in Score inline bar")
    };
    assert_eq!(offset_display(&mut app, lead_item_id), "+2 stp");
    assert_eq!(offset_display(&mut app, hats_item_id), "+128 stp");
}

#[test]
fn arrange_edit_keys_drive_silence_own_capture_detach_and_wrap_end_to_end() {
    use cadence_app::view::DeckView;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 7].into_iter().map(step_deg).collect(),
    );
    let lead_lane = app.document().project().lanes[0].id;

    // Create a 4-bar section `Verse` at bar 1 and place a second instance at bar 5.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: verse_id,
        start_step: 64,
    })
    .unwrap();

    // Focus Arrange on bar 1 of Lead (Song placement showing through Verse).
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();

    // 1. Capture the Song placement under Verse into `Section.items`.
    app.press_keys([
        cadence_app::KeyStep::text("`capture verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .section(verse_id)
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(
        app.document().project().lanes[0].placements.is_empty()
            || app.document().project().lanes[0]
                .placements
                .iter()
                .all(|p| p.start_step >= 64)
    );

    // 2. Make the highlighted section block this instance's own override (`‡`) and revert back to shared (`§`).
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    app.author(cadence_app::ScoreEdit::OwnSectionBlock { placement: None })
        .unwrap();
    assert_eq!(app.document().project().instances[0].overrides.len(), 1);
    assert!(app.document().project().instances[1].overrides.is_empty());
    let own0_id = app.document().project().instances[0].overrides[0].id();
    app.author(cadence_app::ScoreEdit::RevertSectionBlock { placement: own0_id })
        .unwrap();
    assert!(app.document().project().instances[0].overrides.is_empty());

    // 3. Silence the lane at cursor (inserting an `Item::Silence` override),
    //    which surfaces `is_silence: true` in ArrangeDeckView, can be resized/moved/deleted,
    //    and toggles cleanly back off when repeated.
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("`Silence Lane at Cursor"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.document().project().instances[0]
        .overrides
        .iter()
        .any(|item| item.is_silence()));
    let snap = AudioSnapshot::default();
    let frame = app.frame_view(&snap, "ready");
    let arrange = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Arrange view");
    let sil_block = arrange.lanes[0]
        .placements
        .iter()
        .find(|b| b.start_step == 0)
        .expect("silence block at step 0");
    assert!(sil_block.is_silence, "silence block must set is_silence");
    assert!(sil_block.own, "instance silence override must set own");
    assert!(sil_block.selected, "silence block under cursor is selected");
    let sil_id = sil_block.id;

    // Resize silence block shorter (-4 steps -> 60) via pointer and undo (`Ctrl+z`)!
    app.pointer_drag(cadence_app::pointer::DragOp::ResizeArrangePlacement {
        lane_id: lead_lane,
        placement_id: sil_id,
        new_length_steps: 60,
    })
    .unwrap();
    assert_eq!(
        app.document().project().instances[0].overrides[0].length_steps(),
        60,
        "silence block must stay selected and resizable"
    );
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project().instances[0].overrides[0].length_steps(),
        64
    );

    // Toggle silence back off via Palette.
    app.press_keys([
        cadence_app::KeyStep::text("`Silence Lane at Cursor"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(
        app.document().project().instances[0].overrides.is_empty(),
        "repeating Silence Lane at Cursor must toggle exact silence override off cleanly"
    );

    // 4. `q -> t -> f` opens the transform wrap authoring draft directly from Arrange without switching decks!
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    let node_before = app.document().project().section(verse_id).unwrap().items[0]
        .as_play()
        .unwrap()
        .node;
    app.press_keys(["q", "t", "f"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    // Choose Transpose (`t`), set semitones to `+5`, accept -> wraps the block's chain in place!
    app.press_keys([
        cadence_app::KeyStep::stroke("t"),
        cadence_app::KeyStep::text("5"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.editor().workspace().focused_canvas(),
        Some(Workspace::Arrange)
    );
    let node_after = app.document().project().section(verse_id).unwrap().items[0]
        .as_play()
        .unwrap()
        .node;
    assert_ne!(node_after, node_before);
    assert!(matches!(
        app.document().project().node(node_after).unwrap().body,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 5 },
            main,
            ..
        } if main == node_before
    ));

    // 5. Detach the covering section instance back into Song placements.
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("`detach verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document().project().instances_of(verse_id).len(),
        1,
        "first Verse instance detached; second instance remains"
    );
    assert!(
        app.document().project().lanes[0]
            .placements
            .iter()
            .any(|p| p.start_step == 0 && p.length_steps == 64),
        "detached instance wrote ordinary Song placement at bar 1"
    );
}

#[test]
fn shared_instrument_folding_collapses_lanes_navigates_cleanly_and_overview_shows_brackets() {
    use cadence_app::view::DeckView;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    placed_kit(&mut app, "Kick", vec![step_midi(36), rest()]);
    let kit_id = app.document().project().racks[0].id;
    let kit_name = app.document().project().rack(kit_id).unwrap().name.clone();
    placed_synth(&mut app, "Bass", vec![step_deg(0), step_deg(2)]);
    placed_on_rack(&mut app, "Hats", kit_id, vec![rest(), step_midi(42)]);
    placed_on_rack(&mut app, "Clap", kit_id, vec![rest(), step_midi(39)]);

    // Lanes are [Kick, Hats, Clap, Bass] (3 lanes share `kit_id`, Bass is standalone).
    let kick_lane = app.document().project().lanes[0].id;
    let bass_lane = app.document().project().lanes[3].id;
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(kick_lane), 0))
        .unwrap();
    let snap = AudioSnapshot::default();

    // Unfolded Overview exposes shared-rack brackets on Kick/Hats/Clap.
    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(
        app.editor().workspace().arrange().view,
        ArrangeView::Overview
    );
    let frame_unfolded = app.frame_view(&snap, "ready");
    let ov_unfolded = frame_unfolded
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Arrange Overview");
    assert_eq!(ov_unfolded.lanes.len(), 4);
    assert_eq!(
        ov_unfolded
            .lanes
            .iter()
            .map(|l| (l.shares_rack_above, l.shares_rack_below))
            .collect::<Vec<_>>(),
        [(false, true), (true, true), (true, false), (false, false)]
    );
    let kit_notes_unfolded = ov_unfolded
        .evaluated
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .filter(|n| n.lane_id != bass_lane)
        .count();
    assert!(kit_notes_unfolded > 0);

    // Fold on Bass (unshared rack) leaves folding unchanged with clear status message.
    app.view(cadence_app::Cursor::Score(Some(bass_lane), 0))
        .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleFoldSharedLanes)
        .unwrap();
    assert!(app.editor().workspace().arrange().folded_racks.is_empty());
    assert!(
        app.status().contains("2+ lanes"),
        "folding unshared lane must explain requirement, got: {}",
        app.status()
    );

    // Fold on Kick (shared Kit) collapses Kick+Hats+Clap into one row with `folded_count: Some(3)`.
    app.view(cadence_app::Cursor::Score(Some(kick_lane), 0))
        .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleFoldSharedLanes)
        .unwrap();
    assert!(app
        .editor()
        .workspace()
        .arrange()
        .folded_racks
        .contains(&kit_id));

    let frame_folded_ov = app.frame_view(&snap, "ready");
    let ov_folded = frame_folded_ov
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Folded Overview");
    assert_eq!(
        ov_folded.lanes.len(),
        2,
        "3 shared lanes collapse into 1 + Bass"
    );
    assert_eq!(ov_folded.lanes[0].name, kit_name);
    assert_eq!(ov_folded.lanes[0].folded_count, Some(3));
    assert_eq!(ov_folded.lanes[1].name, "Bass");
    assert_eq!(ov_folded.lanes[1].folded_count, None);
    // All evaluated notes from Kick, Hats, and Clap are merged onto the folded Kit row!
    let kit_notes_folded = ov_folded
        .evaluated
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .filter(|n| n.lane_id == ov_folded.lanes[0].id)
        .count();
    assert_eq!(
        kit_notes_folded, kit_notes_unfolded,
        "folded Overview row must merge evaluated notes from all 3 collapsed lanes"
    );

    // Switch to Placements view (`v -> w`): folded row merges placements from all 3 lanes too!
    app.press_keys(["v", "w"]).unwrap();
    let frame_folded_pl = app.frame_view(&snap, "ready");
    let pl_folded = frame_folded_pl
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Folded Placements");
    assert_eq!(pl_folded.lanes.len(), 2);
    assert_eq!(
        pl_folded.lanes[0].placements.len(),
        3,
        "folded Placements row must merge placements from Kick, Hats, and Clap"
    );

    // Pointer lane selection moves cleanly across visible rows without getting stuck!
    assert_eq!(app.editor().workspace().selection().lane(), Some(kick_lane));
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangeLane { lane_id: bass_lane })
        .unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(bass_lane));
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangeLane { lane_id: kick_lane })
        .unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(kick_lane));

    // Unfolding restores all 4 lanes.
    app.studio(cadence_app::StudioCommand::ToggleFoldSharedLanes)
        .unwrap();
    assert!(app.editor().workspace().arrange().folded_racks.is_empty());
    let frame_restored = app.frame_view(&snap, "ready");
    let pl_restored = frame_restored
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Unfolded Placements");
    assert_eq!(pl_restored.lanes.len(), 4);
}

#[test]
fn detail_lane_reorders_chain_and_refuses_shared_transforms() {
    let mut app = empty_app();
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 7].into_iter().map(step_deg).collect(),
    );
    let lane_id = app.document().project().lanes[0].id;
    let pl_id = app.document().project().lanes[0].placements[0].id;
    let motif_id = app.document().project().lanes[0].placements[0].node;
    let rack_id = app.document().project().racks[0].id;
    let site = ChainSite::Placement(pl_id);

    app.author(cadence_app::MaterialEdit::Wrap {
        site,
        transform: TransformOp::Transpose { semitones: 2 },
        side: Vec::new(),
        name: Some("Up".into()),
    })
    .unwrap();
    let up_id = app.document().project().lanes[0].placements[0].node;
    app.author(cadence_app::MaterialEdit::Wrap {
        site,
        transform: TransformOp::Shift { steps: 1 },
        side: Vec::new(),
        name: Some("Slide".into()),
    })
    .unwrap();
    let slide_id = app.document().project().lanes[0].placements[0].node;

    // Reorder `Up` later (+1) past `Slide` -> [Motif, Slide, Up].
    app.author(cadence_app::MaterialEdit::ReorderChain {
        site,
        stage: up_id,
        direction: 1,
    })
    .unwrap();
    assert_eq!(app.document().project().lanes[0].placements[0].node, up_id);
    assert_eq!(
        app.document().project().chain(up_id),
        vec![motif_id, slide_id, up_id],
        "reordering must move Up later in chain"
    );

    // Reorder `Up` earlier (-1) back above `Slide` -> [Motif, Up, Slide].
    app.author(cadence_app::MaterialEdit::ReorderChain {
        site,
        stage: up_id,
        direction: -1,
    })
    .unwrap();
    assert_eq!(
        app.document().project().lanes[0].placements[0].node,
        slide_id
    );
    assert_eq!(
        app.document().project().chain(slide_id),
        vec![motif_id, up_id, slide_id]
    );

    // Share `up_id` with a second lane placement: reordering refuses cleanly without mutating.
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Mirror".into(),
        rack: rack_id,
    })
    .unwrap();
    let mirror_lane = app.document().project().lanes.last().unwrap().id;
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: mirror_lane,
        node: up_id,
        start_step: 0,
        length_steps: 16,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let before_shared = app.document().project().clone();
    let err = app
        .author(cadence_app::MaterialEdit::ReorderChain {
            site,
            stage: up_id,
            direction: 1,
        })
        .expect_err("must refuse reordering across a shared transform");
    assert!(
        err.to_string().to_lowercase().contains("shared"),
        "expected shared refusal, got: {err}"
    );
    assert_eq!(app.document().project(), &before_shared);
    let _ = lane_id;
}

#[test]
fn edit_section_draft_edits_section_harmony_field() {
    use cadence_app::view::DeckView;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Lift Chords".into()),
        body: NodeBody::Values {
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
    })
    .unwrap();
    let lift_id = app.editor().workspace().selection().node().unwrap();

    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let chorus_id = app.document().project().sections[0].id;
    assert_eq!(
        app.document()
            .project()
            .section(chorus_id)
            .unwrap()
            .conductor
            .harmony,
        None
    );

    // Press `r` on Chorus in Arrange -> EDIT SECTION draft exposes Key, Harmony, Tempo, and Feel.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(None, 0)).unwrap();
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    let wf_view = app
        .projection(&Default::default())
        .authoring()
        .expect("EDIT SECTION workflow");
    assert_eq!(wf_view.title, "EDIT SECTION");
    assert!(
        wf_view.fields.iter().any(|f| f.label == "Harmony"),
        "EDIT SECTION must expose Harmony field, got {:?}",
        wf_view.fields
    );

    // Accept Name, Start, Duration, Key, then move down (`Down`) to "Lift Chords" and Ctrl+Enter to submit!
    app.press_keys(["Enter", "Enter", "Enter", "Enter", "Down", "Ctrl+Enter"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document()
            .project()
            .section(chorus_id)
            .unwrap()
            .conductor
            .harmony,
        Some(lift_id),
        "EDIT SECTION draft must persist chosen Degrees node on Section.conductor.harmony"
    );
    let snap = AudioSnapshot::default();
    let frame = app.frame_view(&snap, "ready");
    let arrange = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Arrange view");
    assert_eq!(
        arrange.sections[0].context.as_deref(),
        Some("follows Lift Chords")
    );

    // Re-open EDIT SECTION (`r`) and clear harmony back to None (`n` shortcut) cleanly.
    app.press_keys(["r", "Enter", "Enter", "Enter", "Enter", "n", "Ctrl+Enter"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document()
            .project()
            .section(chorus_id)
            .unwrap()
            .conductor
            .harmony,
        None
    );
}

#[test]
fn palette_exposes_silence_fold_wrap_extract_rhythm_and_extract_contour() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_kit(&mut app, "Kick", vec![step_midi(36), rest()]);
    let kit_id = app.document().project().racks[0].id;
    placed_on_rack(&mut app, "Hats", kit_id, vec![rest(), step_midi(42)]);
    placed_synth(
        &mut app,
        "Lead",
        vec![step_deg(0), rest(), step_deg(4), step_deg(2)],
    );
    let lead_lane = app.document().project().lanes[2].id;
    let lead_node = app.document().project().lanes[2].placements[0].node;
    let kick_lane = app.document().project().lanes[0].id;

    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();

    // Helper: open Palette with query, assert top match contains expected label, execute it.
    let run_palette = |app: &mut App, query: &str, expected_label: &str| {
        app.studio(StudioCommand::OpenPalette).unwrap();
        app.press_keys([cadence_app::KeyStep::text(query)]).unwrap();
        let view = app
            .projection(&Default::default())
            .palette()
            .expect("Palette open");
        let top = view
            .items
            .first()
            .unwrap_or_else(|| panic!("no palette match for {query:?}"));
        assert!(
            top.label.contains(expected_label),
            "expected top match for {query:?} to contain {expected_label:?}, got {:?}",
            top.label
        );
        app.press_keys(["Enter"]).unwrap();
    };

    // 1. Silence Lane at Cursor via Palette.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    run_palette(&mut app, "Silence Lane at Cursor", "Silence Lane at Cursor");
    assert!(
        app.document().project().instances[0]
            .overrides
            .iter()
            .any(|item| item.is_silence() && item.lane() == lead_lane),
        "Palette Silence Lane at Cursor must emit Item::Silence"
    );
    // Undo silence so Lead placement is active for Wrap test.
    app.author(cadence_app::HistoryStep::Undo).unwrap();

    // 2. Fold / Unfold Shared Rack Lanes via Palette.
    app.view(cadence_app::Cursor::Score(Some(kick_lane), 0))
        .unwrap();
    run_palette(
        &mut app,
        "Fold / Unfold Shared Rack Lanes",
        "Fold / Unfold Shared Rack Lanes",
    );
    assert!(app
        .editor()
        .workspace()
        .arrange()
        .folded_racks
        .contains(&kit_id));
    run_palette(
        &mut app,
        "Fold / Unfold Shared Rack Lanes",
        "Fold / Unfold Shared Rack Lanes",
    );
    assert!(!app
        .editor()
        .workspace()
        .arrange()
        .folded_racks
        .contains(&kit_id));

    // 3. Wrap / Add Transform via Palette from Arrange, Bank, and Pattern.
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 0))
        .unwrap();
    run_palette(&mut app, "Wrap / Add Transform", "Wrap / Add Transform");
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    app.press_keys(["Esc"]).unwrap();

    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: lead_lane,
        entry: Launchable::new(lead_node),
    })
    .unwrap();
    let lane_index = app
        .document()
        .project()
        .lanes
        .iter()
        .position(|lane| lane.id == lead_lane)
        .unwrap();
    app.view(cadence_app::Cursor::BankSlot {
        lane: lane_index,
        slot: 0,
    })
    .unwrap();
    run_palette(&mut app, "Wrap / Add Transform", "Wrap / Add Transform");
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    app.press_keys(["Esc"]).unwrap();

    app.view(cadence_app::ViewOp::SelectNode { node: lead_node })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    run_palette(&mut app, "Wrap / Add Transform", "Wrap / Add Transform");
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    app.press_keys(["Esc"]).unwrap();

    // 4. Extract Rhythm from Node & Extract Contour from Node via Palette.
    app.view(cadence_app::ViewOp::SelectNode { node: lead_node })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    let nodes_before = app.document().project().nodes.len();
    run_palette(
        &mut app,
        "Extract Rhythm from Node",
        "Extract Rhythm from Node",
    );
    assert_eq!(app.document().project().nodes.len(), nodes_before + 1);
    assert!(matches!(
        app.document()
            .project()
            .node(app.editor().workspace().selection().node().unwrap())
            .unwrap()
            .body,
        NodeBody::Rhythm { .. }
    ));

    app.view(cadence_app::ViewOp::SelectNode { node: lead_node })
        .unwrap();
    run_palette(
        &mut app,
        "Extract Contour from Node",
        "Extract Contour from Node",
    );
    assert_eq!(app.document().project().nodes.len(), nodes_before + 2);
    assert!(matches!(
        app.document()
            .project()
            .node(app.editor().workspace().selection().node().unwrap())
            .unwrap()
            .body,
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            ..
        }
    ));
}

#[test]
fn action_new_and_load_reset_arrange_cursor_scroll_and_folded_lanes() {
    use cadence_app::pointer::{ViewportOp, ViewportTarget};
    use cadence_app::view::DeckView;
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    let arrange_page_start = |app: &App| -> usize {
        app.frame_view(&AudioSnapshot::default(), "silent")
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a.page_start_step),
                _ => None,
            })
            .expect("Arrange deck visible")
    };

    let fold_at_bar_145 = |app: &mut App| {
        let lane = app.document().project().lanes[0].id;
        let rack = app.document().project().lanes[0].rack;
        app.author(cadence_app::ScoreEdit::CreateLane {
            name: "Counterpoint".into(),
            rack,
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.view(cadence_app::Cursor::Score(Some(lane), 144 * 16))
            .unwrap();
        app.view(ViewportOp::ZoomDeckHorizontal {
            target: ViewportTarget::active(DeckKind::Arrange),
            factor: 1.5 / app.editor().workspace().score_state().zoom,
            anchor: None,
        })
        .unwrap();
        app.studio(cadence_app::StudioCommand::ToggleFoldSharedLanes)
            .unwrap();
        assert!(app
            .editor()
            .workspace()
            .arrange()
            .folded_racks
            .contains(&rack));
    };

    let saved_path = PathBuf::from("/virtual/short.json");
    let mut long = Project::demo();
    long.bars = cadence_core::domain::BarCount::new(164).unwrap();
    let mut app = App::new_in_memory(long, PathBuf::from("/virtual/long.json")).unwrap();
    fold_at_bar_145(&mut app);
    assert!(
        arrange_page_start(&app) > 0,
        "viewport should scroll to follow bar 145"
    );

    // 1. Action::New resets cursor, scroll, folded lanes, and deck zoom cleanly.
    app.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 0);
    assert_eq!(arrange_page_start(&app), 0);
    assert!(app.editor().workspace().arrange().folded_racks.is_empty());
    assert_eq!(app.editor().workspace().arrange().event, None);
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);

    // Opening `Ctrl+N -> p` immediately defaults to full 16-bar song (Start: 1, Duration: 16).
    app.press_keys(["Ctrl+n", "p"]).unwrap();
    let view = app
        .projection(&Default::default())
        .authoring()
        .expect("NEW PLACED LANE draft");
    let start_val = view
        .fields
        .iter()
        .find(|f| f.label == "Start / bar or step")
        .map(|f| f.value.as_str());
    let dur_val = view
        .fields
        .iter()
        .find(|f| f.label == "Duration / bars or steps")
        .map(|f| f.value.as_str());
    assert_eq!(start_val, Some("1"));
    assert_eq!(dur_val, Some("16"));
    app.press_keys(["Esc"]).unwrap();

    // Save the fresh 16-bar project in-memory, then extend & move cursor to bar 145 with folded lanes.
    app.session(cadence_app::SessionOp::Save {
        path: saved_path.clone(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 164 })
        .unwrap();
    placed_synth(&mut app, "Melody", vec![step_deg(1)]);
    fold_at_bar_145(&mut app);
    assert!(arrange_page_start(&app) > 0);

    // 2. Action::Load from a high cursor position and folded lanes resets arrange_ui identically.
    app.session(cadence_app::SessionOp::Open { path: saved_path })
        .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 0);
    assert_eq!(arrange_page_start(&app), 0);
    assert!(app.editor().workspace().arrange().folded_racks.is_empty());
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);
}

#[test]
fn new_placed_lane_supports_shared_kit_defaults_new_notes_filters_kits_and_leads_create_menu() {
    use cadence_app::drafts::DraftField;
    use cadence_core::presets::RackPreset;
    use cadence_core::rack::RackPatch;

    let dir = tempfile::tempdir().unwrap();
    let fx_dir = dir.path().join("user-presets");
    std::fs::create_dir_all(&fx_dir).unwrap();
    let fx_preset = RackPreset::new(
        "FX Riser & Boom",
        Some("FX".into()),
        RackPatch::default_synth(),
    );
    cadence_formats::presets::save_preset(&fx_dir.join("fx-riser-and-boom.json"), &fx_preset)
        .unwrap();

    let mut app = empty_app();
    app.session(cadence_app::SessionOp::SupplyPresets(
        cadence_formats::presets::discover_from_roots(&[
            crate::common::repo_root().join("presets"),
            fx_dir,
        ]),
    ))
    .unwrap();

    // 1. `p Placed lane` is #1 in the `Ctrl+N` Create Menu, so `Ctrl+N` + `Enter` opens `NEW PLACED LANE`.
    app.press_keys(["Ctrl+n"]).unwrap();
    let menu = app
        .projection(&Default::default())
        .authoring()
        .expect("Create menu");
    assert_eq!(menu.selected, Some(0));
    assert_eq!(menu.candidates[0].key, Some('p'));
    assert_eq!(menu.candidates[0].label, "Placed lane");
    app.press_keys(["Enter"]).unwrap();
    let draft_view = app
        .projection(&Default::default())
        .authoring()
        .expect("NEW PLACED LANE opened");
    assert_eq!(draft_view.title, "NEW PLACED LANE");

    // 2. Create 1st lane (`Kick`) using a Kit preset (`TR-909 Synth`) and verify KitSource filtering.
    app.press_keys([
        cadence_app::KeyStep::text("Kick"),
        cadence_app::KeyStep::stroke("Enter"), // Name -> Node (+ New Notes (inline))
        cadence_app::KeyStep::stroke("Enter"), // Node -> NodeLength (16)
        cadence_app::KeyStep::stroke("Enter"), // NodeLength -> Instrument (+ New)
        cadence_app::KeyStep::stroke("Enter"), // Instrument -> InstrumentName ("Kick")
        cadence_app::KeyStep::stroke("Enter"), // InstrumentName -> InstrumentKind
        cadence_app::KeyStep::stroke("d"),     // Kit / Multi-Zone -> KitSource
    ])
    .unwrap();
    let kit_view = app
        .projection(&Default::default())
        .authoring()
        .expect("KitSource picker");
    assert_eq!(kit_view.field, DraftField::KitSource);
    let labels: Vec<&str> = kit_view
        .candidates
        .iter()
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(labels[0], "Blank Kit");
    assert_eq!(labels[1], "Blank Synth Kit");
    assert_eq!(labels[2], "Sample folder…");
    assert!(labels.contains(&"TR-909 Synth"));
    assert!(
        !labels.contains(&"FX Riser & Boom") && !labels.contains(&"Acid 303"),
        "KitSource must exclude single-zone Synth/Bass/FX presets; got {labels:?}"
    );
    app.press_keys([
        cadence_app::KeyStep::text("/tr-909-synth"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Ctrl+Enter"),
    ])
    .unwrap();
    assert_eq!(app.document().project().lanes.len(), 1);
    assert_eq!(app.document().project().lanes[0].name, "Kick");
    let kit_rack_id = app.document().project().racks[0].id;
    // Leave step insert back to Normal before creating the second lane.
    app.press_keys(["Esc"]).unwrap();

    // 3. Open `Ctrl+N -> p` again with Kick's node already present: Note material MUST default to `+ New Notes (inline)`!
    app.press_keys(["Ctrl+n", "p"]).unwrap();
    let second_view = app
        .projection(&Default::default())
        .authoring()
        .expect("2nd NEW PLACED LANE");
    let node_field = second_view
        .fields
        .iter()
        .find(|f| f.label == "Note material")
        .expect("Note material field");
    assert_eq!(node_field.value, "+ New Notes (inline)");

    // Create 2nd lane (`Hats`) sharing the existing Kit across overlapping bars 1..=16.
    app.press_keys([
        cadence_app::KeyStep::text("Hats"),
        cadence_app::KeyStep::stroke("Enter"), // Name -> Node (+ New Notes (inline))
        cadence_app::KeyStep::stroke("Enter"), // Node -> NodeLength (16)
        cadence_app::KeyStep::stroke("Enter"), // NodeLength -> Rack (+ New)
        cadence_app::KeyStep::stroke("Up"),    // Pick existing Kit ("Kick")
        cadence_app::KeyStep::stroke("Ctrl+Enter"),
    ])
    .unwrap();
    assert_eq!(app.document().project().lanes.len(), 2);
    assert_eq!(app.document().project().lanes[1].name, "Hats");
    assert_eq!(app.document().project().racks.len(), 1);
    let hats_lane = &app.document().project().lanes[1];
    assert_eq!(hats_lane.rack, kit_rack_id);
    let hats_placement = &hats_lane.placements[0];
    assert_eq!(hats_placement.start_step, 0);
    assert_eq!(hats_placement.length_steps, 256);
    assert_eq!(
        app.document()
            .project()
            .node(hats_placement.node)
            .unwrap()
            .name,
        None
    );
    app.document().project().validate().unwrap();
}

#[test]
fn ctrl_enter_commits_workflow_and_authoring_defaults_or_stops_on_invalid_field() {
    use cadence_app::drafts::DraftField;

    let mut app = empty_app();

    // 1. Workflow (`NEW PLACED LANE`): footer & mode hints advertise `Cmd/Ctrl+Enter commit`.
    app.press_keys(["Ctrl+n", "p"]).unwrap();
    let view = app
        .projection(&Default::default())
        .authoring()
        .expect("workflow view");
    assert!(view.can_commit);
    let commit = app
        .commands()
        .hints()
        .iter()
        .find(|(_, label)| label == "commit")
        .map(|(keys, _)| cadence_app::parse_key_stroke(keys).unwrap());
    assert_eq!(
        commit,
        Some(cadence_app::parse_key_stroke("Ctrl+Enter").unwrap())
    );

    // Empty required name stops on `Name` with validation error and mutates nothing.
    app.press_keys(["Ctrl+u", "Ctrl+Enter"]).unwrap();
    assert!(app.bindings().authoring());
    let err_view = app
        .projection(&Default::default())
        .authoring()
        .expect("stays in draft on error");
    assert_eq!(err_view.field, DraftField::Name);
    assert!(err_view.error.is_some());
    assert!(app.document().project().lanes.is_empty());

    // Valid name + Ctrl+Enter from field 1 commits the entire PlacedLane graph at once!
    app.press_keys([
        cadence_app::KeyStep::text("Bass"),
        cadence_app::KeyStep::stroke("Ctrl+Enter"),
    ])
    .unwrap();
    assert!(!app.bindings().authoring());
    assert_eq!(app.document().project().lanes.len(), 1);
    assert_eq!(app.document().project().lanes[0].name, "Bass");
    assert_eq!(app.document().project().nodes.len(), 1);
    assert_eq!(app.document().project().nodes[0].name, None);
    assert_eq!(app.document().project().racks[0].name, "Bass");
    app.press_keys(["Esc"]).unwrap(); // exit Step Insert

    // 2. Authoring (`NEW NODE` via `Ctrl+N -> n`): clearing prefilled name stops on `Name`, valid name commits in one chord!
    app.press_keys(["Ctrl+n", "n"]).unwrap();
    let node_view = app
        .projection(&Default::default())
        .authoring()
        .expect("node authoring view");
    assert!(node_view.can_commit);
    app.press_keys(["Ctrl+u", "Ctrl+Enter"]).unwrap();
    assert!(app.bindings().authoring());
    let node_err = app
        .projection(&Default::default())
        .authoring()
        .expect("node draft stays open");
    assert_eq!(node_err.field, DraftField::Name);
    assert!(node_err.error.is_some());

    app.press_keys([
        cadence_app::KeyStep::text("ArpLine"),
        cadence_app::KeyStep::stroke("Ctrl+Enter"),
    ])
    .unwrap();
    assert!(!app.bindings().authoring());
    assert!(app
        .document()
        .project()
        .nodes
        .iter()
        .any(|n| n.name_str() == Some("ArpLine")));
}

#[test]
fn unbracketed_song_loop_loops_full_song_and_chrome_formats_scale_and_loop_unambiguously() {
    use cadence_core::music::{named_scale, EndRule};
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 62, // D4
        scale: named_scale("harmonic_minor").unwrap(),
    })
    .unwrap();

    // Fresh 16-bar project (`EndRule::Continue`, loop OFF): no underscores in scale, honest "no loop".
    let snap = AudioSnapshot::default();
    let fv = app.frame_view(&snap, "silent");
    assert_eq!(fv.chrome.root_note, "D4");
    assert_eq!(fv.chrome.scale_name, "Harmonic Minor");
    assert!(!fv.chrome.scale_name.contains('_'));
    assert_eq!(fv.chrome.loop_label, "no loop");
    assert_eq!(fv.chrome.end_rule_label, Some("continue"));

    // Pressing `\` with no remembered loop region loops the full 16-bar song (not bars 1–1!).
    app.press_keys(["\\"]).unwrap();
    assert_eq!(app.playback().playing_loop(), Some((0, 256)));
    assert_eq!(app.status(), "Looping bars 1–16");
    let looping_fv = app.frame_view(&snap, "silent");
    assert_eq!(looping_fv.chrome.source_label, "LOOP");
    assert_eq!(looping_fv.chrome.loop_label, "loop B01–16");

    // Pressing `\` again returns to linear song playback with "no loop".
    app.press_keys(["\\"]).unwrap();
    assert_eq!(app.playback().playing_loop(), None);
    assert_eq!(app.status(), "Playing the song");
    assert_eq!(app.frame_view(&snap, "silent").chrome.loop_label, "no loop");

    // EndRule::Stop shows "no loop" + "stop"; EndRule::Loop shows "loop song" with no end suffix.
    app.author(cadence_app::ScoreEdit::SetEndRule {
        rule: EndRule::Stop,
    })
    .unwrap();
    let stop_fv = app.frame_view(&snap, "silent");
    assert_eq!(stop_fv.chrome.loop_label, "no loop");
    assert_eq!(stop_fv.chrome.end_rule_label, Some("stop"));

    app.author(cadence_app::ScoreEdit::SetEndRule {
        rule: EndRule::Loop,
    })
    .unwrap();
    let loop_end_fv = app.frame_view(&snap, "silent");
    assert_eq!(loop_end_fv.chrome.loop_label, "loop song");
    assert_eq!(loop_end_fv.chrome.end_rule_label, None);
}

#[test]
fn capture_section_syncs_selection_unlocks_pickup_sliding_tail_dup_paste_and_detail_headers() {
    use cadence_app::view::DeckView;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 16 })
        .unwrap(); // 256 steps
    placed_synth(
        &mut app,
        "Lead",
        [0, 2, 4, 7].into_iter().map(step_deg).collect(),
    );
    let lead_lane = app.document().project().lanes[0].id;
    let song_pl_id = app.document().project().lanes[0].placements[0].id;

    // Create Chorus covering bars 9..=16 (steps 128..256), focus Arrange on bar 9, and capture.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 128,
        length_steps: 128,
    })
    .unwrap();
    let chorus_id = app.document().project().sections[0].id;
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 128))
        .unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(song_pl_id)
    );

    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: chorus_id,
        at_step: Some(128),
    })
    .unwrap();
    let sec_item_id = app.document().project().sections[0].items[0].id();
    assert_ne!(sec_item_id, song_pl_id);
    assert_eq!(
        app.document().project().sections[0].items[0]
            .as_play()
            .expect("captured Play item")
            .context,
        ContextMode::Own,
        "CaptureSection must set ContextMode::Own so pickups read their section conductor"
    );
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(sec_item_id),
        "CaptureSection must immediately select the captured section block at bar 9"
    );

    // Undo and Redo in Arrange keep selected_placement synced with what plays under the cursor.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(song_pl_id),
        "Undo must re-select the restored bar 1-16 song placement at bar 9"
    );
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(sec_item_id),
        "Redo must re-select the captured section block at bar 9"
    );

    // Slide the captured section block left via pointer drag into pickup territory (-4 steps before Chorus).
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        lane_id: lead_lane,
        placement_id: sec_item_id,
        new_start_step: 124,
    })
    .unwrap();
    assert_eq!(
        app.document().project().sections[0].items[0].start_step(),
        -4
    );
    assert_eq!(app.editor().workspace().arrange().step, 124);
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(sec_item_id)
    );
    assert!(
        app.status().contains("pickup -4 steps before Chorus"),
        "status: {}",
        app.status()
    );

    // Exact Starts editing via Score `e` ValueInput works cleanly for section pickups (bar 8 = -16s pickup)
    // and back to bar 9 (Chorus bar 1), while Score inline bar reports accurate start & scope labels.
    let snap = AudioSnapshot::default();
    let inline_placement_bar = |app: &App| -> (String, &'static str) {
        app.frame_view(&snap, "ready")
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => a.inline_bar.as_ref().and_then(|b| match &b.kind {
                    cadence_app::view::ScoreInlineBarKind::Placement {
                        start_label,
                        scope_label,
                        ..
                    } => Some((start_label.clone(), *scope_label)),
                    _ => None,
                }),
                _ => None,
            })
            .expect("Placement inline bar in Score")
    };
    assert_eq!(inline_placement_bar(&app), ("8.4".into(), "Section"));

    app.press_keys(["e", "8", "Enter"]).unwrap();
    assert_eq!(
        app.document().project().sections[0].items[0].start_step(),
        -16
    );
    assert_eq!(inline_placement_bar(&app), ("8.1".into(), "Section"));

    // Exact step input back to pickup -4s (`125s` = 0-based step 124) and then bar 1 (`1` = step 0, local -128).
    app.press_keys(["e", "1", "2", "5", "s", "Enter"]).unwrap();
    assert_eq!(
        app.document().project().sections[0].items[0].start_step(),
        -4
    );
    app.press_keys(["e", "1", "Enter"]).unwrap();
    assert_eq!(
        app.document().project().sections[0].items[0].start_step(),
        -128
    );

    // Return to bar 9 (local 0) and verify Score inline bar shows bar `9.1`.
    app.press_keys(["e", "9", "Enter"]).unwrap();
    assert_eq!(
        app.document().project().sections[0].items[0].start_step(),
        0
    );
    assert_eq!(inline_placement_bar(&app), ("9.1".into(), "Section"));

    // Instance override pickup shows `This visit` cleanly.
    app.author(cadence_app::ScoreEdit::OwnSectionBlock {
        placement: Some(sec_item_id),
    })
    .unwrap();
    let own_id = app.document().project().instances[0].overrides[0].id();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(own_id)
    );
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        placement_id: own_id,
        lane_id: lead_lane,
        new_start_step: 124,
    })
    .unwrap();
    assert_eq!(inline_placement_bar(&app), ("8.4".into(), "This visit"));

    // Song placement keeps crisp `1.1` / `Song` formatting.
    app.view(cadence_app::ViewOp::SelectPlacement {
        placement: song_pl_id,
    })
    .unwrap();
    assert_eq!(inline_placement_bar(&app), ("1.1".into(), "Song"));

    // Duplicate (`d`) and yank/paste (`y`, `p`) on a section block succeed into tail territory
    // past the section end without rejecting with a section-boundary error.
    app.author(cadence_app::ScoreEdit::RevertSectionBlock { placement: own_id })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 128))
        .unwrap();
    // Shrink Chorus item to 4 bars at bars 13..=16 (local 64..128), then duplicate into bars 17..=20 (tail!).
    app.author(cadence_app::ScoreEdit::UpdatePlacement {
        placement: sec_item_id,
        node: None,
        start_step: Some(192),
        length_steps: Some(64),
        phase: None,
        offset_steps: None,
        context: None,
        voice: None,
    })
    .unwrap();
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 192))
        .unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(sec_item_id)
    );
    app.press_keys(["d"]).unwrap();
    assert_eq!(
        app.document().project().sections[0].items.len(),
        2,
        "duplicating at section end must succeed into tail territory"
    );
    assert_eq!(
        app.document().project().sections[0].items[1].start_step(),
        128
    );

    // Copy and paste after the tail block creates a 3rd block further into tail territory.
    app.press_keys(["Ctrl+c", "Ctrl+v"]).unwrap();
    assert_eq!(
        app.document().project().sections[0].items.len(),
        3,
        "pasting after a section tail block must succeed within song bounds"
    );
    assert_eq!(
        app.document().project().sections[0].items[2].start_step(),
        192
    );

    // DetachSection syncs selection onto the newly detached Song placement under the cursor.
    app.view(cadence_app::Cursor::Score(Some(lead_lane), 192))
        .unwrap();
    app.author(cadence_app::ScoreEdit::DetachSection {
        section: chorus_id,
        at_step: Some(128),
    })
    .unwrap();
    let detached_id = app.document().project().lanes[0]
        .placements
        .iter()
        .find(|p| p.start_step == 192)
        .expect("detached song placement at bar 13")
        .id;
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(detached_id),
        "DetachSection must sync selected_placement to the newly written Song placement"
    );
}

#[test]
fn reset_session_for_document_clears_view_state_cursors_across_new_load_and_history() {
    use cadence_app::MixerSlot;
    use std::path::PathBuf;

    let saved_path = PathBuf::from("/virtual/cursors-reset.json");
    let mut project = Project::demo();
    project.lanes[1].launch.push(Launchable::new(1));
    let mut app = App::new_in_memory(project, PathBuf::from("/virtual/a.json")).unwrap();
    app.author(cadence_app::ParamOp::BindMacro {
        index: 6,
        target: cadence_app::ParamRef::Out {
            rack: cadence_core::mixer::RackRef::Master,
            param: cadence_core::mixer::OutParam::Pan,
        },
        min: 0.0,
        max: 1.0,
    })
    .unwrap();
    app.session(cadence_app::SessionOp::Save {
        path: saved_path.clone(),
    })
    .unwrap();

    let dirty_cursors = |app: &mut App| {
        app.view(cadence_app::Cursor::Mixer(MixerSlot::Output))
            .unwrap();
        if !app.document().project().lanes.is_empty() {
            app.view(cadence_app::Cursor::BankSlot { lane: 1, slot: 1 })
                .unwrap();
        }
        app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Graph))
            .unwrap();
        app.pointer_lens(crate::common::focused_source(app).graph(
            cadence_app::pointer::GraphOp::SelectNode {
                col: 0,
                row: 1,
                open: false,
            },
        ))
        .unwrap();
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
            index: 6,
            binding: 0,
        })
        .unwrap();
    };
    let assert_cursors_reset = |app: &App, context: &str| {
        assert_eq!(
            app.editor().workspace().mixer().slot(),
            MixerSlot::Fader,
            "{context}"
        );
        assert_eq!(app.editor().workspace().bank().lane_index(), 0, "{context}");
        assert_eq!(app.editor().workspace().bank().slot_index(), 0, "{context}");
        assert_eq!(
            app.editor().workspace().graph().current().position(),
            (0, 0),
            "{context}"
        );
        assert_eq!(app.editor().workspace().macros().slot(), 0, "{context}");
        assert_eq!(
            app.editor().workspace().macros().binding(),
            None,
            "{context}"
        );
    };

    dirty_cursors(&mut app);
    app.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert_cursors_reset(&app, "after Action::New");

    dirty_cursors(&mut app);
    app.session(cadence_app::SessionOp::Open { path: saved_path })
        .unwrap();
    assert_cursors_reset(&app, "after Action::Load");

    dirty_cursors(&mut app);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_cursors_reset(&app, "after cross-document Undo");

    dirty_cursors(&mut app);
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_cursors_reset(&app, "after cross-document Redo");
}

#[test]
fn unnamed_multi_zone_pad_kit_writes_fixed_midi_notes_and_snaps_jam_octave() {
    use cadence_core::material::{Lane, Node, NodeBody, Placement, VoiceSlots};
    use cadence_core::mixer::Rack;
    use cadence_core::music::Pitch;
    use cadence_core::rack::{RackPatch, RackZone};

    let mut project = Project::empty();
    let mut kick = RackZone::blank_sample(1, "Kick");
    kick.low_midi = 36;
    kick.high_midi = 36;
    kick.root_midi = 36;
    let mut snare = RackZone::blank_sample(2, "Snare");
    snare.low_midi = 38;
    snare.high_midi = 38;
    snare.root_midi = 38;
    project.racks.push(Rack::voice(
        2,
        "Custom Pads",
        RackPatch {
            kit_name: String::new(),
            zones: vec![kick, snare],
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        },
    ));
    project.nodes.push(Node::named(
        3,
        "Beat",
        NodeBody::Notes {
            length_steps: 16,
            events: Vec::new(),
        },
    ));
    project.lanes.push(Lane {
        id: 5,
        name: "Drums".into(),
        rack: 2,
        voice: VoiceSlots::default(),
        launch: Vec::new(),
        placements: vec![Placement::new(6, 3, 0, 16)],
    });

    let mut app = App::new_in_memory(project, "unnamed-kit.json".into()).unwrap();
    assert!(app.document().project().racks[0]
        .voice_patch()
        .unwrap()
        .is_kit());

    // Entering Jam from default octave 4 snaps to octave 2 (C2 = MIDI 36) for the pad kit.
    assert_eq!(app.editor().note_octave(), 4);
    app.press_keys(["Ctrl+j"]).unwrap();
    assert_eq!(app.editor().note_octave(), 2);
    app.press_keys(["Esc"]).unwrap();

    // Painting a note directly on the pad kit writes fixed Pitch::Midi(36), not a scale degree.
    app.press_keys(["2"]).unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::PaintPatternNote {
        step: 0,
        midi: 36,
        gate: 0.9,
    })
    .unwrap();
    let NodeBody::Notes { events, .. } = &app.document().project().node(3).unwrap().body else {
        panic!("expected Notes node");
    };
    let step0 = events.iter().find(|e| e.step == 0).expect("step 0 note");
    assert_eq!(step0.pitch, Pitch::Midi(36));
}

#[test]
fn keep_take_range_across_full_song_loop_wrap_aligns_bars_without_extending_song() {
    use cadence_app::view::DeckView;
    use cadence_core::music::EndRule;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 32 })
        .unwrap(); // 512 steps
    app.author(cadence_app::ScoreEdit::SetEndRule {
        rule: EndRule::Loop,
    })
    .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        vec![step_deg(0), rest(), step_deg(2), rest()],
    );
    let lead_lane = app.document().project().lanes[0].id;
    let main_node = app.document().project().lanes[0].placements[0].node;

    // Create an alternate Hook node for live launching on Lead.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Hook".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 8), NoteEvent::degree(2, 5)],
        },
    })
    .unwrap();
    let hook_node = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: lead_lane,
        entry: Launchable::new(hook_node),
    })
    .unwrap();

    // Start playing and advance to bar 29, step 2 (step 449, mid-bar) before arming the take.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 449 })
        .unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    assert_eq!(
        app.playback().current_take().unwrap().header.start_step,
        449
    );

    // Wrap past bar 32 -> bar 1 into bar 2 (step 530), launch Hook at bar 3 (step 544 -> song 32).
    app.live(cadence_app::LiveOp::Advance { steps: 81 })
        .unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: Launchable::new(hook_node),
        at: None,
    })
    .unwrap();
    // Play through bars 3..=5 (to step 580 in bar 5), release at bar 6 (step 592 -> song 80).
    app.live(cadence_app::LiveOp::Advance { steps: 50 })
        .unwrap();
    app.live(cadence_app::LiveOp::Release {
        lane: lead_lane,
        at: None,
    })
    .unwrap();
    // Finish through step 609 (160 take steps = 10 take bars), disarm & stop.
    app.live(cadence_app::LiveOp::Advance { steps: 29 })
        .unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(false))
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();

    // Verify TakeDeckView reports take bars 07..=09 as song bars B03..=B05 with Hook active.
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    let take_view = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(view) => Some(view),
            _ => None,
        })
        .expect("Take deck view");
    assert_eq!(take_view.bars[6].song_bar, Some(3));
    assert_eq!(take_view.bars[7].song_bar, Some(4));
    assert_eq!(take_view.bars[8].song_bar, Some(5));
    assert_eq!(take_view.bars[6].overrides, vec![(0, "Hook".to_string())]);
    assert_eq!(take_view.bars[7].overrides, vec![(0, "Hook".to_string())]);
    assert_eq!(take_view.bars[8].overrides, vec![(0, "Hook".to_string())]);

    // Keep take bars 7..=9: must land at bar-aligned song bars B03..=B05 (steps 32..80)
    // without extending project.bars.get() or injecting negative loop-wrap offsets.
    app.author(cadence_app::ParamOp::KeepRange {
        start_bar: 7,
        end_bar: 9,
    })
    .unwrap();

    assert_eq!(
        app.document().project().bars.get(),
        32,
        "full-song EndRule::Loop KeepRange must not extend project.bars.get()"
    );
    let placements = &app.document().project().lane(lead_lane).unwrap().placements;
    assert_eq!(
        placements
            .iter()
            .map(|p| (p.node, p.start_step, p.length_steps, p.offset_steps))
            .collect::<Vec<_>>(),
        vec![
            (main_node, 0, 32, 0),
            (hook_node, 32, 48, 0),
            (main_node, 80, 432, 0),
        ],
        "kept take range must align to exact song bar boundaries B03..=B05 with zero offset drift"
    );

    let score = app.document().project().compile().unwrap();
    let origin_node_at = |step: u32| -> Id {
        score
            .provenance
            .iter()
            .find(|o| o.lane == lead_lane && o.song_step == step)
            .expect("provenance at step")
            .node
    };
    assert_eq!(origin_node_at(0), main_node);
    assert_eq!(origin_node_at(32), hook_node);
    assert_eq!(origin_node_at(64), hook_node);
    assert_eq!(origin_node_at(80), main_node);

    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().bars.get(), 32);
    assert_eq!(
        app.document()
            .project()
            .lane(lead_lane)
            .unwrap()
            .placements
            .len(),
        1
    );
}

#[test]
fn rack_mute_and_solo_take_effect_immediately_without_landing_pending_changes() {
    use cadence_core::mixer::RackRef;
    use cadence_core::take::TakeChange;

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 8 })
        .unwrap();
    placed_synth(
        &mut app,
        "Lead",
        vec![step_deg(0), rest(), step_deg(4), rest()],
    );
    placed_synth(
        &mut app,
        "Bass",
        vec![step_deg(0), rest(), step_deg(2), rest()],
    );
    let lead_lane = app.document().project().lanes[0].id;
    let bass_lane = app.document().project().lanes[1].id;
    let lead_rack = app.document().project().racks[0].id;
    let bass_rack = app.document().project().racks[1].id;

    // Second launchable node on Lead and two sections (Verse 0..64, Chorus 64..128).
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Lead Alt".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 8), NoteEvent::degree(2, 6)],
        },
    })
    .unwrap();
    let alt_node = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: lead_lane,
        entry: Launchable::new(alt_node),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 64,
        length_steps: 64,
    })
    .unwrap();
    let chorus_id = app.document().project().sections[1].id;

    // Arm take recording, start playback, and move mid-bar to step 4.
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap();

    // Queue a bar-boundary lane launch, section jump, and lane mute (all waiting for step 16).
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: Launchable::new(alt_node),
        at: None,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::JumpSection {
        section: chorus_id,
        at: Some(cadence_core::material::Boundary::Bar),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::set_lane_muted(bass_lane, true))
        .unwrap();
    assert_eq!(app.playback().live_state().pending.len(), 3);
    assert!(!app.playback().performance().overriding());

    // Mute Lead's rack and solo Bass's rack mid-bar: must take effect immediately on
    // heard mixer flags without landing the queued launch, section jump, or lane mute early!
    app.live(cadence_app::LiveOp::set_rack_muted(
        RackRef::Rack(lead_rack),
        true,
    ))
    .unwrap();
    assert!(
        !app.status().contains("lands at"),
        "immediate rack mute must not report a queued landing time: {}",
        app.status()
    );
    app.live(cadence_app::LiveOp::set_rack_solo(
        RackRef::Rack(bass_rack),
        true,
    ))
    .unwrap();

    assert!(app
        .playback()
        .audio_score()
        .mixer
        .flags
        .rack_muted(RackRef::Rack(lead_rack)));
    assert!(app
        .playback()
        .audio_score()
        .mixer
        .flags
        .rack_solo(RackRef::Rack(bass_rack)));
    assert_eq!(
        app.playback().live_state().pending.len(),
        3,
        "rack mute/solo must leave all queued bar-boundary changes pending"
    );
    assert!(
        !app.playback().performance().overriding(),
        "queued lane launch must not land early on rack mute/solo"
    );
    assert!(
        app.playback().song_step_heard() < 64,
        "queued section jump must not land early on rack mute/solo"
    );

    // The active take recorded the rack flags at step 4 without prematurely recording the
    // still-pending Bass lane mute.
    let mid_take = app.playback().current_take().unwrap();
    let last_flags = mid_take
        .events
        .iter()
        .rev()
        .find_map(|ev| match &ev.change {
            TakeChange::Flags { flags } => Some((ev.at, flags)),
            _ => None,
        })
        .expect("rack flag event recorded in take");
    assert_eq!(last_flags.0, 4);
    assert!(last_flags.1.rack_muted(RackRef::Rack(lead_rack)));
    assert!(last_flags.1.rack_solo(RackRef::Rack(bass_rack)));
    assert!(
        !last_flags.1.lane_muted(bass_lane),
        "take flag record at step 4 must not include still-pending lane mute"
    );

    // Crossing step 16 lands the queued launch, section jump, and lane mute while keeping
    // the immediate rack mute/solo intact.
    app.live(cadence_app::LiveOp::Advance { steps: 13 })
        .unwrap();
    assert!(app.playback().live_state().pending.is_empty());
    assert!(app.playback().performance().overriding());
    assert!(
        app.playback().song_step_heard() >= 64,
        "queued section jump must land on bar 2 boundary"
    );
    assert!(app.document().flags().lane_muted(bass_lane));
    assert!(app
        .playback()
        .audio_score()
        .mixer
        .flags
        .rack_muted(RackRef::Rack(lead_rack)));
    assert!(app
        .playback()
        .audio_score()
        .mixer
        .flags
        .rack_solo(RackRef::Rack(bass_rack)));
}
