use crate::common::{demo_app, empty_app};
use cadence_app::{
    workflow::SoundChoice, Action, App, ArrangeView, ChainSite, DeckKind, EditScope, Focus,
    PlacedSound, Request, Workspace,
};
use cadence_core::{
    arrangement_view::EventKey,
    follow::FollowMode,
    material::{
        Edit, Exception, Id, InstrumentInstance, Key, Lane, LanePart, Part, Pattern, PatternKind,
        PatternValue, PhaseMode, Placement, Project, ValuePoint, ValueUnit,
    },
    mixer::{Channel, ChannelKind},
    music::{named_scale, ChordTone, Pitch, Step},
    params::ValueMode,
    rack::{RackPatch, RackTemplate},
    sampler::SampleLibrary,
};

fn step(degree: i16, gate: f32) -> Step {
    Step {
        active: true,
        pitch: Pitch::degree(degree + 1),
        velocity: 0.8,
        gate,
        ..Step::default()
    }
}
fn step_deg(degree: i16) -> Step {
    step(degree, 0.75)
}
fn step_midi(midi: u8) -> Step {
    Step {
        active: true,
        pitch: Pitch::Midi(midi),
        ..Step::default()
    }
}
fn placed_synth(app: &mut App, name: &str, notes: Vec<Step>) {
    app.apply(Action::PlacedPart {
        name: name.into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        notes,
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
}
fn placed_kit(app: &mut App, name: &str, notes: Vec<Step>) {
    app.apply(Action::PlacedPart {
        name: name.into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Kit)),
        notes,
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
}
fn placed_on_inst(app: &mut App, name: &str, instrument: Id, notes: Vec<Step>) {
    app.apply(Action::PlacedPart {
        name: name.into(),
        sound: PlacedSound::Instrument(instrument),
        notes,
        start_step: 0,
        length_steps: None,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
}
fn project() -> Project {
    let mut p = Project::empty();
    p.bars = 8;
    p.patterns = vec![
        Pattern {
            id: 1,
            name: "Motif".into(),
            kind: PatternKind::Notes {
                steps: [0, 2, 4, 7, 6].into_iter().map(|d| step(d, 0.75)).collect(),
            },
        },
        Pattern {
            id: 2,
            name: "Harmony".into(),
            kind: PatternKind::Values {
                unit: ValueUnit::Degrees,
                period: 64,
                mode: ValueMode::Hold,
                points: [(0, 0.0), (24, -2.0), (32, 2.0), (56, -1.0)]
                    .into_iter()
                    .map(|(step, value)| ValuePoint { step, value })
                    .collect(),
            },
        },
        Pattern {
            id: 3,
            name: "Moving".into(),
            kind: PatternKind::AddDegrees {
                notes: 1,
                values: 2,
            },
        },
    ];
    for (channel, instrument, part, lane, placement, pattern) in
        [(20, 21, 22, 23, 24, 3), (30, 31, 32, 33, 34, 1)]
    {
        p.mixer.channels.push(Channel::new(
            channel,
            ChannelKind::Audio,
            format!("Audio{channel}"),
        ));
        p.instruments.push(InstrumentInstance {
            id: instrument,
            name: format!("Sound{instrument}"),
            channel,
            rack: RackPatch::default_synth(),
        });
        p.parts
            .push(Part::new(part, format!("Part{part}"), pattern, instrument));
        p.lanes.push(Lane {
            id: lane,
            name: format!("Lane{lane}"),
            parts: vec![LanePart::new(part)],
            placements: vec![Placement::new(placement, part, 0, 128)],
        });
    }
    p.parts[0].transpose = 12;
    let place = &mut p.lanes[0].placements[0];
    place.start_step = 16;
    place.length_steps = 48;
    place.phase = PhaseMode::Restart;
    place.offset_steps = -3;
    p
}
fn app(p: Project) -> App {
    App::new_with_library(
        p,
        "unused.json".into(),
        SampleLibrary::from_roots_only(&[], None),
    )
    .unwrap()
}
fn select(a: &mut App, key: EventKey) {
    a.apply(Action::SelectArrangementEvent { event: key })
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
    let original = a.project().clone();
    a.cursor = 3;
    a.arrange_ui.step = 41;
    for (keys, view) in [
        (["v", "o"], ArrangeView::Overview),
        (["v", "r"], ArrangeView::Roll),
        (["v", "p"], ArrangeView::Placements),
    ] {
        a.press_keys(keys).unwrap();
        assert_eq!(a.arrange_ui.view, view);
        assert_eq!((a.arrange_ui.step, a.cursor), (41, 3));
    }
    a.press_keys(["v", "Esc"]).unwrap();
    assert_eq!(a.arrange_ui.view, ArrangeView::Placements);
    a.apply(Action::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    assert_eq!(a.arrange_ui.view, ArrangeView::Roll);
    a.apply(Action::SetArrangeView {
        view: ArrangeView::Overview,
    })
    .unwrap();
    let (response, _) = a.execute_request(Request {
        id: None,
        expected_revision: Some(0),
        compact: false,
        action: Action::InspectArrangementEvent {
            event: Some(key(43, 0)),
        },
    });
    assert_eq!(response["ok"], true);
    assert_eq!(response["inspection"]["note"]["pattern_time"], 24);
    assert_eq!(response["selection"]["arrange_view"], "overview");
    assert_eq!(a.project(), &original);
    assert_eq!(a.revision(), 0);
    assert!(!a.dirty());
    assert!(!a.apply(Action::Undo).unwrap().changed);
}

#[test]
fn evaluated_navigation_has_step_chord_lane_and_page_semantics() {
    let mut p = project();
    let PatternKind::Notes { steps } = &mut p.patterns[0].kind else {
        panic!()
    };
    steps[0].chord = vec![
        ChordTone {
            pitch: cadence_core::music::Pitch::Degree {
                degree: 3,
                accidental: 0,
            },
            velocity: 0.7,
            gate: 1.0,
        },
        ChordTone {
            pitch: cadence_core::music::Pitch::Degree {
                degree: 5,
                accidental: 0,
            },
            velocity: 0.6,
            gate: 2.0,
        },
    ];
    let mut a = app(p);
    a.apply(Action::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    a.selected_lane = Some(33);
    a.arrange_ui.step = 0;
    a.press_keys(["w"]).unwrap();
    assert_eq!(
        (a.arrange_ui.step, a.arrange_ui.event.unwrap().tone),
        (0, 1)
    );
    a.press_keys(["w"]).unwrap();
    assert_eq!(
        (a.arrange_ui.step, a.arrange_ui.event.unwrap().tone),
        (0, 2)
    );
    a.press_keys(["w"]).unwrap();
    assert_eq!(
        (a.arrange_ui.step, a.arrange_ui.event.unwrap().tone),
        (1, 0)
    );
    a.press_keys(["b"]).unwrap();
    assert_eq!(
        (a.arrange_ui.step, a.arrange_ui.event.unwrap().tone),
        (0, 2)
    );
    a.press_keys(["3", "l"]).unwrap();
    assert_eq!(a.arrange_ui.step, 3);
    assert!(a.arrange_ui.event.is_none());
    a.press_keys(["k"]).unwrap();
    assert_eq!(a.selected_lane, Some(23));
    assert_eq!(a.arrange_ui.step, 3);
    a.press_keys(["j"]).unwrap();
    assert_eq!(a.selected_lane, Some(33));
    assert_eq!(a.arrange_ui.step, 3);
    a.set_arrange_page_size(32);
    a.press_keys(["PageDown"]).unwrap();
    assert_eq!(a.arrange_ui.step, 35);
    a.press_keys(["PageUp"]).unwrap();
    assert_eq!(a.arrange_ui.step, 3);
    a.press_keys(["g", "e"]).unwrap();
    assert_eq!(a.arrange_ui.step, 127);
    a.press_keys(["g", "g"]).unwrap();
    assert_eq!(a.arrange_ui.step, 0);
    a.press_keys(["v", "p", "l"]).unwrap();
    assert_eq!(a.arrange_ui.step, 16);
    assert_eq!(a.revision(), 0);
}

#[test]
fn provenance_follows_each_source_clock_then_restores_the_exact_inspector() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    a.press_keys(["Enter"]).unwrap();
    let inspector = a.arrangement_inspection().unwrap();
    assert_eq!(inspector.event.unwrap().midi, 81); // A4 plus binding octave.
    assert_eq!(
        (
            inspector.sources[0].pattern,
            inspector.sources[0].step,
            inspector.sources[0].period
        ),
        (3, 24, 320)
    );
    a.press_keys(["j"]).unwrap();
    let selected = a.arrangement_inspection().unwrap();
    assert_eq!(
        (
            selected.sources[selected.selected].pattern,
            selected.sources[selected.selected].step
        ),
        (1, 4)
    );
    a.press_keys(["s"]).unwrap();
    assert_eq!(
        (a.workspace(), a.selected_pattern, a.cursor, a.scope),
        (Workspace::Pattern, Some(1), 4, EditScope::Definition)
    );
    assert_eq!(a.arrange_ui.step, 43);
    a.press_keys(["Esc"]).unwrap();
    assert!(a.is_arrangement_inspection());
    assert_eq!(a.arrangement_inspection().unwrap().selected, 1);
    assert_eq!(a.arrange_ui.event, Some(key(43, 0)));
    a.press_keys(["j", "Enter"]).unwrap();
    assert_eq!((a.selected_pattern, a.cursor), (Some(2), 24));
    a.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(
        (a.workspace(), a.focus()),
        (Workspace::Arrange, Focus::Canvas)
    );
    assert!(!a.is_arrangement_inspection());
    assert_eq!(a.arrange_ui.step, 43);
    assert_eq!(a.revision(), 0);
}

#[test]
fn local_follow_uses_occurrence_coordinates_and_pre_binding_note_values() {
    let mut p = project();
    p.lanes[0].placements[0].exceptions.push(Exception {
        step: 27,
        value: step(0, 3.0),
    });
    let mut a = app(p);
    select(&mut a, key(43, 0));
    a.press_keys(["Enter"]).unwrap();
    let v = a.arrangement_inspection().unwrap();
    assert_eq!(v.event.unwrap().midi, 74); // D4 local intent plus binding +12.
    assert!(v
        .sources
        .iter()
        .all(|s| s.role.contains("replaced locally")));
    a.press_keys(["o"]).unwrap();
    assert_eq!(a.scope, EditScope::Placement(24));
    assert_eq!(a.cursor, 27);
    let PatternValue::Notes(note) = a.current_value(a.cursor).unwrap() else {
        panic!()
    };
    assert_eq!(
        note.pitch,
        cadence_core::music::Pitch::degree(1),
        "local editor stores D4 intent, not the octave-shifted event"
    );
    a.press_keys(["x"]).unwrap();
    assert_eq!(a.revision(), 1);
    a.press_keys(["Esc"]).unwrap();
    assert!(a.is_arrangement_inspection());
    assert!(
        a.arrangement_inspection().unwrap().error.is_some(),
        "removed event does not silently retarget"
    );
    a.press_keys(["Esc", "u"]).unwrap();
    assert!(a.selected_arrangement_event().is_some());
}

#[test]
fn incoming_tail_inspects_and_edits_its_owner_across_a_different_placement() {
    let mut p = project();
    p.parts[0].pattern = 1;
    p.parts[0].transpose = 0;
    p.patterns[0].kind = PatternKind::Notes {
        steps: (0..16)
            .map(|s| {
                if s == 15 {
                    step(0, 8.0)
                } else {
                    Step::default()
                }
            })
            .collect(),
    };
    p.patterns.push(Pattern {
        id: 5,
        name: "Silence".into(),
        kind: PatternKind::Notes {
            steps: vec![Step::default(); 16],
        },
    });
    p.parts.push(Part::new(26, "Quiet", 5, 21));
    p.lanes[0].placements = vec![
        Placement::new(24, 22, 0, 16),
        Placement::new(25, 26, 16, 16),
    ];
    let mut a = app(p);
    a.apply(Action::SetArrangeView {
        view: ArrangeView::Roll,
    })
    .unwrap();
    a.press_keys(["1", "7", "l"]).unwrap();
    assert_eq!(a.selected_placement, Some(25));
    assert_eq!(a.arrange_ui.step, 17);
    let note = a.selected_arrangement_event().unwrap();
    assert_eq!(note.key, key(15, 0));
    a.press_keys(["Enter", "o"]).unwrap();
    assert_eq!(a.scope, EditScope::Placement(24));
    assert_eq!(a.cursor, 15);
    assert_eq!(a.arrange_ui.step, 17);
    a.press_keys(["Esc"]).unwrap();
    assert!(a.is_arrangement_inspection());
    assert_eq!(
        a.arrangement_inspection().unwrap().event.unwrap().key,
        key(15, 0)
    );
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.selected_placement, Some(25));
    assert_eq!(a.arrange_ui.step, 17);
}

#[test]
fn follow_home_and_instrument_controls_preserve_parked_event_selection() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    a.press_keys(["t", "f"]).unwrap();
    a.observe_transport(100, 100 + 1, true, false);
    assert_eq!(a.arrange_view_page(100, 4).start, 64);
    assert_eq!(a.arrange_ui.step, 43);
    a.press_keys(["Enter", "i"]).unwrap();
    assert_eq!(a.follow_mode(), FollowMode::Active);
    a.press_keys(["=", "Esc"]).unwrap();
    assert!(a.is_arrangement_inspection());
    assert_eq!(a.arrange_ui.event, Some(key(43, 0)));
    assert_eq!(a.arrange_ui.step, 43);
    a.press_keys(["Home"]).unwrap();
    assert_eq!(a.transport_step(), 0);
    assert_eq!(a.arrange_ui.step, 43);
    assert!(a.is_arrangement_inspection());
    a.press_keys(["Esc", "w"]).unwrap();
    assert_eq!(a.follow_mode(), FollowMode::Suspended);
    a.press_keys(["t", "f"]).unwrap();
    assert_eq!(a.follow_mode(), FollowMode::Active);
}

#[test]
fn deleted_or_replaced_objects_cannot_reuse_an_old_event_selection() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    a.apply(Action::Edit {
        edit: Edit::RemovePlacement { id: 24 },
    })
    .unwrap();
    assert!(a.arrange_ui.event.is_none());
    assert!(a.selected_arrangement_event().is_none());
    assert!(a
        .apply(Action::SelectArrangementEvent { event: key(43, 0) })
        .is_err());
    a.apply(Action::Undo).unwrap();
    select(&mut a, key(43, 0));
    a.apply(Action::New { title: None }).unwrap();
    assert!(a.arrange_ui.event.is_none());
    a.apply(Action::Undo).unwrap();
    assert!(
        a.arrange_ui.event.is_none(),
        "document changes clear ephemeral note identities"
    );
}

#[test]
fn pitch_bank_anchor_stays_parked_through_rests_and_resets_for_another_lane() {
    let mut a = app(project());
    select(&mut a, key(43, 0));
    let pitch = a.selected_arrangement_event().unwrap().midi;
    assert_eq!(a.arrange_ui.pitch_anchor, Some(pitch));
    let original = a.project().clone();
    a.press_keys([cadence_app::KeyStep::text("vr22l")]).unwrap();
    assert_eq!(a.arrange_ui.step, 65);
    assert!(a.selected_arrangement_event().is_none());
    assert_eq!(a.arrange_ui.pitch_anchor, Some(pitch));
    a.observe_transport(20, 20 + 1, true, false);
    assert_eq!(
        a.arrange_ui.pitch_anchor,
        Some(pitch),
        "playback cannot drag the pitch bank"
    );
    a.press_keys(["j"]).unwrap();
    assert_eq!(
        a.arrange_ui.pitch_anchor,
        Some(a.selected_arrangement_event().unwrap().midi)
    );
    a.apply(Action::SelectLane { lane: 23 }).unwrap();
    assert!(
        a.arrange_ui.pitch_anchor.is_none(),
        "empty new lane does not inherit another lane's pitch"
    );
    select(&mut a, key(43, 0));
    a.press_keys(["Enter", "j", "s", "Esc"]).unwrap();
    assert_eq!(a.arrange_ui.pitch_anchor, Some(pitch));
    assert!(a.is_arrangement_inspection());
    assert_eq!(a.project(), &original);
    assert_eq!(a.revision(), 0);
    a.apply(Action::New { title: None }).unwrap();
    assert!(a.arrange_ui.pitch_anchor.is_none());
}

#[test]
fn a_new_lane_can_play_an_instrument_that_another_lane_already_plays() {
    let mut app = empty_app();
    placed_kit(
        &mut app,
        "Kick",
        vec![
            step_midi(36),
            Step::default(),
            Step::default(),
            Step::default(),
            step_midi(36),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
    );
    let kit = app.project().instruments[0].id;
    placed_synth(
        &mut app,
        "Bass",
        vec![
            step_deg(0),
            Step::default(),
            Step::default(),
            Step::default(),
            step_deg(0),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
    );
    let (instruments, channels) = (
        app.project().instruments.len(),
        app.project().mixer.channels.len(),
    );
    let revision = app.revision();

    // `PlacedSound::Instrument(kit)` shares the existing kit and gives the part its own lane.
    placed_on_inst(
        &mut app,
        "Hats",
        kit,
        vec![
            Step::default(),
            Step::default(),
            step_midi(42),
            Step::default(),
            Step::default(),
            Step::default(),
            step_midi(42),
            Step::default(),
        ],
    );
    assert_eq!(app.revision(), revision + 1, "one transaction");
    assert_eq!(app.project().instruments.len(), instruments);
    assert_eq!(app.project().mixer.channels.len(), channels);
    let hats = app
        .project()
        .parts
        .iter()
        .find(|p| p.name == "Hats")
        .unwrap();
    assert_eq!(hats.instrument, kit);
    // The new lane sits directly below the lane it shares the kit with, above Bass, and
    // Arrange joins the two with a bracket.
    let names: Vec<_> = app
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
        .map(|l| (l.shares_instrument_above, l.shares_instrument_below))
        .collect();
    assert_eq!(joined, [(false, true), (true, false), (false, false)]);

    // Both lanes reach the kit over the same bars.
    let score = app.project().compile().unwrap();
    let kit_index = score.instrument_index(kit).unwrap();
    let parts_heard = |score: &cadence_core::score::ScoreWindow| {
        let mut parts: Vec<_> = (0..8_u64)
            .flat_map(|step| score.step_events(step).to_vec())
            .filter(|event| usize::from(event.inst_idx) == kit_index)
            .filter_map(|event| event.part_id)
            .collect();
        parts.sort_unstable();
        parts.dedup();
        parts
    };
    assert_eq!(parts_heard(&score).len(), 2);

    // The same thing through the typed action, as the control socket sends it.
    let request: Request = serde_json::from_str(&format!(
        r#"{{"id":"p","action":{{"op":"placed_part","name":"Clap",
            "sound":{{"instrument":{kit}}},
            "notes":[{{"active":true,"degree":1,"accidental":0,"velocity":0.8,"gate":0.75,
                       "condition":{{"turn":1,"every":1}}}}]}}}}"#
    ))
    .unwrap();
    app.apply(request.action).unwrap();
    let names: Vec<_> = app
        .project()
        .lanes
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Kick", "Hats", "Clap", "Bass"]);
    assert_eq!(app.project().instruments.len(), instruments);

    // A new sound is still written the way it always was.
    let request: Request = serde_json::from_str(
        r#"{"id":"n","action":{"op":"placed_part","name":"Bass","sound":{"template":"synth"},
            "notes":[]}}"#,
    )
    .unwrap();
    assert!(matches!(
        request.action,
        Action::PlacedPart {
            sound: PlacedSound::New(_),
            ..
        }
    ));

    let missing = app
        .apply(Action::PlacedPart {
            name: "Ride".into(),
            sound: PlacedSound::Instrument(9999),
            notes: vec![step_deg(0)],
            start_step: 0,
            length_steps: None,
            transpose: None,
            velocity_scale: None,
        })
        .unwrap_err();
    assert!(
        missing.to_string().contains("Instrument"),
        "expected missing instrument error, got: {missing}"
    );
}

#[test]
fn loop_region_sets_start_and_length_and_rejects_empty_ranges() {
    let mut app = demo_app();
    app.apply(Action::SetLoopRegion {
        start_step: 64,
        length_steps: 64,
    })
    .unwrap();
    assert_eq!(app.status, "Looping bars 5–8");
    app.apply(Action::SetLoopRegion {
        start_step: 0,
        length_steps: 16,
    })
    .unwrap();
    assert_eq!(app.status, "Looping bars 1–1");
    let empty = app
        .apply(Action::SetLoopRegion {
            start_step: 32,
            length_steps: 0,
        })
        .unwrap_err();
    assert_eq!(empty.to_string(), "A loop is at least 1 bar long");
}

#[test]
fn a_placement_local_edit_says_it_changed_only_that_placement() {
    let mut app = demo_app();
    let lane = app.project().lanes[0].clone();
    let placement = lane.placements[0].id;
    app.apply(Action::Edit {
        edit: Edit::SetException {
            placement,
            step: 2,
            value: Some(step(3, 0.5)),
        },
    })
    .unwrap();
    assert_eq!(
        app.status,
        format!("{} step 3 changed in this placement only", lane.name)
    );
    app.apply(Action::Edit {
        edit: Edit::SetException {
            placement,
            step: 2,
            value: None,
        },
    })
    .unwrap();
    assert_eq!(
        app.status,
        format!("{} step 3 follows its pattern again", lane.name)
    );
}

#[test]
fn the_add_part_picker_lists_parts_nothing_uses_first() {
    let mut app = demo_app();
    let pattern = app.project().patterns[0].id;
    let instrument = app.project().instruments[0].id;
    app.apply(Action::CreatePart {
        name: "Spare".into(),
        pattern,
        instrument,
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();
    let spare = app.project().parts.last().unwrap().id;
    assert!(!app.project().part_in_use(spare));
    assert!(app
        .project()
        .part_in_use(app.project().lanes[0].placements[0].part));

    app.press_keys(["g", "b", "a"]).unwrap();
    let picker = app.picker_view().unwrap();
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
    app.apply(Action::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    placed_kit(
        &mut app,
        "Kick",
        vec![
            step_midi(36),
            Step::default(),
            Step::default(),
            Step::default(),
            step_midi(36),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
    );
    let kit = app.project().instruments[0].id;
    placed_synth(
        &mut app,
        "Lead",
        vec![
            step_deg(0),
            Step::default(),
            step_deg(2),
            Step::default(),
            step_deg(4),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
    );
    let steps = |app: &App, name: &str| {
        let pattern = app
            .project()
            .patterns
            .iter()
            .find(|p| p.name == name)
            .unwrap();
        match &pattern.kind {
            PatternKind::Notes { steps } => steps.clone(),
            other => panic!("expected notes, got {other:?}"),
        }
    };
    assert_eq!(steps(&app, "Kick motif")[0].pitch, Pitch::Midi(36));
    assert_eq!(
        steps(&app, "Lead motif")[0].pitch,
        Pitch::degree(1),
        "a note for a pitched instrument is a degree of the key"
    );
    let sounding = |app: &App, name: &str| {
        let project = app.project();
        project.midi_of(steps(app, name)[0].pitch)
    };
    assert_eq!(
        (sounding(&app, "Kick motif"), sounding(&app, "Lead motif")),
        (36, 62)
    );

    // The key moves the melody and leaves the kick on its pad.
    app.apply(Action::SetKey {
        root_midi: 64,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    assert_eq!(
        (sounding(&app, "Kick motif"), sounding(&app, "Lead motif")),
        (36, 64)
    );

    // Fixed MIDI notes and scale degrees coexist in the same pattern.
    app.apply(Action::CreatePattern {
        name: "Mixed".into(),
        kind: PatternKind::Notes {
            steps: vec![step_midi(33), step_deg(0)],
        },
    })
    .unwrap();
    let mixed = steps(&app, "Mixed");
    assert_eq!(mixed[0].pitch, Pitch::Midi(33));
    assert_eq!(mixed[1].pitch, Pitch::degree(1));

    // On a new lane of the same kit, fixed MIDI notes stay anchored to their pads too.
    placed_on_inst(
        &mut app,
        "Hats",
        kit,
        vec![
            Step::default(),
            Step::default(),
            step_midi(42),
            Step::default(),
        ],
    );
    assert_eq!(steps(&app, "Hats motif")[2].pitch, Pitch::Midi(42));
}

#[test]
fn editing_a_fixed_note_moves_it_by_semitones_and_shows_it_as_typed() {
    let mut app = empty_app();
    placed_kit(
        &mut app,
        "Kick",
        vec![
            step_midi(36),
            Step::default(),
            Step::default(),
            Step::default(),
        ],
    );
    let pat_id = app.project().patterns[0].id;
    app.apply(Action::SelectPattern { pattern: pat_id })
        .unwrap();
    let first = |app: &App| match &app.project().patterns[0].kind {
        PatternKind::Notes { steps } => steps.clone(),
        other => panic!("expected notes, got {other:?}"),
    };

    app.press_keys(["e", "k"]).unwrap();
    assert_eq!(first(&app)[0].pitch, Pitch::Midi(37), "one semitone up");
    assert!(app.status.contains("=C♯2"), "{}", app.status);
    app.press_keys(["K"]).unwrap();
    assert_eq!(first(&app)[0].pitch, Pitch::Midi(49), "an octave up");
    app.press_keys(["["]).unwrap();
    assert_eq!(first(&app)[0].pitch, Pitch::Midi(48));

    // A new note on an empty step starts on the kit's first pad, and a stacked voice takes
    // the next key up.
    app.press_keys(["Esc", "l", "e", "o"]).unwrap();
    let kit_low = app.project().instruments[0].rack.lowest_key().unwrap();
    assert_eq!(first(&app)[1].pitch, Pitch::Midi(kit_low));
    app.press_keys(["o"]).unwrap();
    assert_eq!(first(&app)[1].chord[0].pitch, Pitch::Midi(kit_low + 1));

    // Step insert: a piano key writes a fixed note for a kit, a digit still writes a degree.
    app.press_keys(["Esc", "l", "i"]).unwrap();
    app.press_keys(["z"]).unwrap();
    assert!(matches!(first(&app)[2].pitch, Pitch::Midi(_)));
    app.press_keys(["3", "Esc"]).unwrap();
    assert_eq!(first(&app)[3].pitch, Pitch::degree(3));
}

#[test]
fn every_lane_follows_the_song_harmony_and_feel_unless_its_chain_sets_its_own() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 2 }).unwrap();
    app.apply(Action::CreatePattern {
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
    })
    .unwrap();
    let harmony_id = app.selected_pattern.unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    let lead_part = app.project().parts[0].id;
    let lead_pat = app.project().parts[0].pattern;
    placed_synth(&mut app, "Bass", vec![step_deg(0); 4]);
    let bass_part = app.project().parts[1].id;
    placed_kit(
        &mut app,
        "Kick",
        vec![
            step_midi(36),
            Step::default(),
            step_midi(36),
            Step::default(),
        ],
    );

    let heard = |app: &App, lane: usize, step: u64| -> Vec<(f32, u8)> {
        let project = app.project();
        let lane_id = project.lanes[lane].id;
        let score = project.compile().unwrap();
        let origins: Vec<_> = score
            .provenance
            .iter()
            .filter(|o| o.lane == lane_id && u64::from(o.song_step) == step)
            .map(|o| o.instrument)
            .collect();
        score
            .step_events(step)
            .iter()
            .filter(|event| {
                origins
                    .iter()
                    .any(|inst| score.instrument_index(*inst) == Some(usize::from(event.inst_idx)))
            })
            .map(|event| (event.offset, event.midi))
            .collect()
    };
    let tonic = heard(&app, 0, 16)[0].1;

    // One action and every lane follows: no transform is wired into any part.
    app.apply(Action::SetSongHarmony {
        pattern: Some(harmony_id),
    })
    .unwrap();
    assert_eq!(app.status, "Every lane follows Harmony");
    assert_eq!(heard(&app, 0, 0)[0].1, tonic);
    assert_eq!(
        heard(&app, 0, 16)[0].1,
        tonic + 5,
        "the lead is up a fourth in bar 2"
    );
    assert_eq!(heard(&app, 1, 16)[0].1, tonic + 5, "so is the bass");
    assert_eq!(heard(&app, 2, 16)[0].1, 36, "the kick stays on its pad");
    assert_eq!(app.project().patterns.len(), 4, "nothing was derived");

    // Swing is set once, on the song.
    app.apply(Action::SetSongFeel { amount: Some(0.20) })
        .unwrap();
    assert_eq!(app.status, "Every lane swings 20%");
    assert!((heard(&app, 0, 1)[0].0 - 0.2).abs() < 1e-4);
    assert!((heard(&app, 1, 1)[0].0 - 0.2).abs() < 1e-4);
    assert!(heard(&app, 0, 0)[0].0.abs() < 1e-4);

    // The chrome and the Part deck say where it comes from.
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    assert_eq!(
        frame.chrome.song_context.as_deref(),
        Some("follows Harmony · swing 20%")
    );
    app.open_part(lead_part).unwrap();
    let inherited: Vec<_> = app
        .control_descriptors()
        .into_iter()
        .filter(|c| c.group == "FROM THE SONG")
        .map(|c| (c.label, c.display))
        .collect();
    assert_eq!(
        inherited,
        [
            ("Harmony".to_string(), "Harmony".to_string()),
            ("Feel".to_string(), "swing 20%".to_string()),
        ]
    );

    // A lane with a swing of its own keeps it; it still follows the harmony.
    app.apply(Action::Wrap {
        site: ChainSite::Part(bass_part),
        kind: PatternKind::Swing {
            source: 0,
            amount: 0.05,
        },
        name: None,
    })
    .unwrap();
    assert!((heard(&app, 1, 1)[0].0 - 0.05).abs() < 1e-4);
    assert_eq!(heard(&app, 1, 16)[0].1, tonic + 5);
    app.open_part(bass_part).unwrap();
    assert!(app
        .control_descriptors()
        .iter()
        .all(|c| !(c.group == "FROM THE SONG" && c.label == "Feel")));

    // Both are single undo steps, and both can be switched off.
    app.apply(Action::SetSongFeel { amount: None }).unwrap();
    app.apply(Action::SetSongHarmony { pattern: None }).unwrap();
    assert_eq!(heard(&app, 0, 16)[0].1, tonic);
    assert!(heard(&app, 0, 1)[0].0.abs() < 1e-4);
    app.apply(Action::Undo).unwrap();
    assert_eq!(heard(&app, 0, 16)[0].1, tonic + 5);

    let wrong = app
        .apply(Action::SetSongHarmony {
            pattern: Some(lead_pat),
        })
        .unwrap_err();
    assert!(wrong.to_string().contains("degree curve"), "{wrong}");
    let too_much = app
        .apply(Action::SetSongFeel { amount: Some(0.60) })
        .unwrap_err();
    assert!(too_much.to_string().contains("0–45%"), "{too_much}");
}

#[test]
fn song_properties_cycles_the_harmony_and_nudges_the_feel() {
    let mut app = empty_app();
    app.apply(Action::CreatePattern {
        name: "Verse".into(),
        kind: PatternKind::Values {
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
    app.apply(Action::CreatePattern {
        name: "Chorus".into(),
        kind: PatternKind::Values {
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
    app.press_keys(["g", "P"]).unwrap();
    let row = |app: &App, label: &str| -> String {
        app.song_properties_view()
            .unwrap()
            .rows
            .into_iter()
            .find(|r| r.label == label)
            .map(|r| r.value)
            .unwrap()
    };
    assert_eq!(row(&app, "Harmony"), "none");
    assert_eq!(row(&app, "Feel"), "straight");

    // Rows: Title, Tempo, Key Root, Scale, Harmony, Feel.
    app.press_keys([cadence_app::KeyStep::text("jjjjel")])
        .unwrap();
    assert_eq!(row(&app, "Harmony"), "Verse");
    app.press_keys(["l"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "Chorus");
    app.press_keys(["l"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "none", "the cycle includes none");
    app.press_keys(["h"]).unwrap();
    assert_eq!(row(&app, "Harmony"), "Chorus");

    app.press_keys([cadence_app::KeyStep::text("jlllL")])
        .unwrap();
    assert_eq!(row(&app, "Feel"), "swing 8%");
    assert_eq!(app.project().feel, Some(0.08));
    app.press_keys([cadence_app::KeyStep::text("Hhhh")])
        .unwrap();
    assert_eq!(row(&app, "Feel"), "straight");
    assert_eq!(app.project().feel, None);
}

#[test]
fn a_section_can_set_its_own_key_and_harmony() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 4 }).unwrap();
    app.apply(Action::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    app.apply(Action::CreatePattern {
        name: "Lift".into(),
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
    let lift_id = app.selected_pattern.unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    let lead_pat = app.project().parts[0].pattern;
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    app.apply(Action::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.project().sections[1].id;

    let midi_at = |app: &App, step: u64| app.project().compile().unwrap().step_events(step)[0].midi;
    assert_eq!((midi_at(&app, 0), midi_at(&app, 32)), (62, 62));

    app.apply(Action::SetSectionKey {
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
    app.apply(Action::SetSectionHarmony {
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
    app.apply(Action::RenameSection {
        section: chorus,
        name: "Refrain".into(),
    })
    .unwrap();
    app.apply(Action::ResizeSection {
        section: chorus,
        length_steps: 16,
    })
    .unwrap();
    let refrain = &app.project().sections[1];
    assert!(refrain.key.is_some() && refrain.harmony.is_some());

    app.apply(Action::SetSectionKey {
        section: chorus,
        key: None,
    })
    .unwrap();
    app.apply(Action::SetSectionHarmony {
        section: chorus,
        harmony: None,
    })
    .unwrap();
    assert_eq!(midi_at(&app, 32), 62);
    let wrong = app
        .apply(Action::SetSectionHarmony {
            section: chorus,
            harmony: Some(lead_pat),
        })
        .unwrap_err();
    assert!(wrong.to_string().contains("degree curve"), "{wrong}");
}

#[test]
fn a_note_recorded_while_the_song_plays_plays_back_as_it_was_played() {
    use cadence_core::runtime::MidiMessage;
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 4 }).unwrap();
    app.apply(Action::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    app.apply(Action::CreatePattern {
        name: "Harmony".into(),
        kind: PatternKind::Values {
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
    let harmony_id = app.selected_pattern.unwrap();
    app.apply(Action::SetSongHarmony {
        pattern: Some(harmony_id),
    })
    .unwrap();
    placed_synth(&mut app, "Lead", vec![Step::default(); 16]);
    let lead_part = app.project().parts[0].id;
    let lead_pat = app.project().parts[0].pattern;
    app.apply(Action::UpdatePart {
        part: lead_part,
        pattern: None,
        instrument: None,
        transpose: Some(12),
        velocity_scale: None,
    })
    .unwrap();
    app.apply(Action::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.project().sections[0].id;
    app.apply(Action::SetSectionKey {
        section: chorus,
        key: Some(Key {
            root_midi: 65,
            scale: named_scale("major").unwrap(),
        }),
    })
    .unwrap();
    app.apply(Action::SelectPattern { pattern: lead_pat })
        .unwrap();
    app.toggle_midi_record();

    // Play A4 (MIDI 69) at three places: under the plain song, under the harmony, and in
    // the chorus key. Each time the part is heard an octave up.
    let heard_at = |app: &App, step: u64| -> Vec<u8> {
        app.project()
            .compile()
            .unwrap()
            .step_events(step)
            .iter()
            .map(|event| event.midi)
            .collect()
    };
    for (step, pattern_step) in [(2_u64, 2_usize), (19, 3), (37, 5)] {
        app.observe_transport(step, step + 1, true, false);
        app.handle_midi(MidiMessage::NoteOn {
            channel: 0,
            note: 69,
            velocity: 100,
        })
        .unwrap();
        app.handle_midi(MidiMessage::NoteOff {
            channel: 0,
            note: 69,
        })
        .unwrap();
        assert_eq!(
            heard_at(&app, step),
            [69],
            "step {step} plays back the A that was played"
        );
        let written = match &app
            .project()
            .patterns
            .iter()
            .find(|p| p.name == "Lead motif")
            .unwrap()
            .kind
        {
            PatternKind::Notes { steps } => steps[pattern_step].pitch,
            other => panic!("expected notes, got {other:?}"),
        };
        assert!(
            matches!(written, Pitch::Degree { .. }),
            "a pitched part records degrees"
        );
    }

    // Entering a note while stopped spells it in the song key, as the Pattern deck shows it.
    app.observe_transport(0, 0, false, false);
    app.cursor = 8;
    app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 62,
        velocity: 100,
    })
    .unwrap();
    let written = match &app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "Lead motif")
        .unwrap()
        .kind
    {
        PatternKind::Notes { steps } => steps[8].pitch,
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
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    app.apply(Action::SetKey {
        root_midi: 62,
        scale: named_scale("minor").unwrap(),
    })
    .unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.project().sections[0].id;
    app.apply(Action::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.project().sections[1].id;
    app.apply(Action::SetSectionKey {
        section: chorus,
        key: Some(Key {
            root_midi: 65,
            scale: named_scale("major").unwrap(),
        }),
    })
    .unwrap();
    let midi_at = |app: &App, step: u64| app.project().compile().unwrap().step_events(step)[0].midi;

    // Placed again, the chorus brings its key to the new place. One definition, two instances.
    app.apply(Action::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    let verse_inst2 = app.project().instances.last().unwrap().id;
    app.apply(Action::PlaceSection {
        section: chorus,
        start_step: 96,
    })
    .unwrap();
    let chorus_inst2 = app.project().instances.last().unwrap().id;
    assert_eq!(app.project().sections.len(), 2);
    assert_eq!(app.project().instances_of(chorus).len(), 2);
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
    app.apply(Action::SetSectionKey {
        section: chorus,
        key: None,
    })
    .unwrap();
    assert_eq!((midi_at(&app, 32), midi_at(&app, 96)), (62, 62));
    app.apply(Action::Undo).unwrap();
    assert_eq!((midi_at(&app, 32), midi_at(&app, 96)), (65, 65));

    // Instances do not lie over one another.
    let over = app
        .apply(Action::PlaceSection {
            section: chorus,
            start_step: 48,
        })
        .unwrap_err();
    assert!(over.to_string().contains("over one another"), "{over}");

    // Unplacing and moving individual instances by ID.
    app.apply(Action::UnplaceSection {
        instance: verse_inst2,
    })
    .unwrap();
    app.apply(Action::MoveSectionInstance {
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
    let verse_inst1 = app.project().instances_of(verse)[0].id;
    app.apply(Action::MoveSectionInstance {
        instance: verse_inst1,
        start_step: 96,
    })
    .unwrap();
    assert_eq!(app.project().instances_of(verse)[0].start_step, 96);

    // Placing past the end makes the song longer.
    app.apply(Action::PlaceSection {
        section: verse,
        start_step: 160,
    })
    .unwrap();
    assert_eq!(app.project().bars, 12);

    // Deleting the section takes its instances with it; undo brings both back.
    app.apply(Action::DeleteSection { section: chorus })
        .unwrap();
    assert!(app.project().instances.iter().all(|i| i.section != chorus));
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().instances_of(chorus).len(), 2);
}

#[test]
fn a_section_key_goes_to_its_next_instance_and_wraps_to_the_first() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    placed_synth(&mut app, "Lead", vec![step_deg(0); 4]);
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.project().sections[0].id;
    app.apply(Action::CreateSection {
        name: "Chorus".into(),
        start_step: 32,
        length_steps: 32,
    })
    .unwrap();
    let chorus = app.project().sections[1].id;
    app.apply(Action::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    app.apply(Action::PlaceSection {
        section: chorus,
        start_step: 96,
    })
    .unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();

    // Stopped: the Chorus key steps through its instances from the cursor and wraps.
    assert_eq!(app.arrange_ui.step, 0);
    app.press_keys(["Alt+2"]).unwrap();
    assert_eq!(app.arrange_ui.step, 32);
    app.press_keys(["Alt+2"]).unwrap();
    assert_eq!(app.arrange_ui.step, 96);
    app.press_keys(["Alt+2"]).unwrap();
    assert_eq!(app.arrange_ui.step, 32);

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
    app.apply(Action::CueSong {
        step: 4,
        play: true,
    })
    .unwrap();
    app.press_keys(["Alt+1"]).unwrap();
    let (at, segment) = app.live.pending_timeline().expect("a queued jump");
    assert_eq!(segment.song, 64, "the next verse");
    assert_eq!(
        app.song_position(at - 1),
        31,
        "it lands after the last step of the verse being heard"
    );

    // `:section NAME` moves the cursor the same way, and the loop takes the instance under it.
    app.apply(Action::Stop).unwrap();
    app.arrange_ui.step = 70;
    app.press_keys(["t", "l"]).unwrap();
    assert_eq!(
        app.playing_loop().or(app.transport.loop_region),
        Some((64, 96))
    );
}

/// Every note the song plays, as `(step, midi)`.
fn song_notes(app: &App) -> Vec<(u64, u8)> {
    let score = app.project().compile().unwrap();
    (0..app.project().arrangement_steps() as u64)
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
                            block.part_name.clone(),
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
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    // Five steps against a sixteen-step bar, so the song's clock lands it differently in
    // every bar; and a second lane that stays on the song.
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    placed_synth(&mut app, "Bass", vec![step_deg(7)]);
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.project().sections[0].id;
    app.open_deck(DeckKind::Arrange).unwrap();
    let before = song_notes(&app);
    let at = |notes: &[(u64, u8)], from: u64, len: u64| -> Vec<(u64, u8)> {
        notes
            .iter()
            .filter(|(step, _)| (from..from + len).contains(step))
            .map(|(step, midi)| (step - from, *midi))
            .collect()
    };

    // Capturing changes nothing that is heard: the Verse now owns bars 1–2 of both lanes.
    app.apply(Action::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    assert_eq!(song_notes(&app), before);
    assert_eq!(app.project().sections[0].items.len(), 2);
    assert_eq!(
        arrange_blocks(&app, 0),
        [
            ("Lead".to_string(), 1, 2, Some("Verse".to_string())),
            ("Lead".to_string(), 3, 6, None)
        ]
    );
    assert!(app.status.contains("on 2 lanes"), "{}", app.status);
    app.apply(Action::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    assert!(app.status.contains("already owns"), "{}", app.status);

    // Placed again, the Verse plays there what it plays in bars 1–2, over the song.
    app.apply(Action::PlaceSection {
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
            ("Lead".to_string(), 1, 2, Some("Verse".to_string())),
            ("Lead".to_string(), 3, 2, None),
            ("Lead".to_string(), 5, 2, Some("Verse".to_string())),
            ("Lead".to_string(), 7, 2, None)
        ]
    );

    // The cursor on a section's block selects it, like a placement of the song.
    app.arrange_ui.step = 64;
    app.press_keys(["k"]).unwrap();
    assert_eq!(
        app.selected_placement,
        Some(app.project().sections[0].items[0].id)
    );
    assert_eq!(
        app.selected_part,
        app.project()
            .parts
            .iter()
            .find(|p| p.name == "Lead")
            .map(|p| p.id)
    );
    // Enter opens the block's own detail, as it does for a placement of the song, and
    // says whose block it is.
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(
        app.status
            .contains("This block is Verse's · changes reach every Verse"),
        "{}",
        app.status
    );
    assert!(matches!(app.detail, cadence_app::Detail::Placement(_)));
    app.open_deck(DeckKind::Arrange).unwrap();
    // One bar to the left is bar 4, which the song plays itself.
    app.press_keys(["h"]).unwrap();
    assert_eq!(app.arrange_ui.step, 48);
    assert!(
        app.selected_placement.is_some(),
        "a placement of the song is selected"
    );

    // Detaching writes an instance back to the song without changing what is heard.
    app.apply(Action::DetachSection {
        section: verse,
        at_step: Some(64),
    })
    .unwrap();
    assert_eq!(song_notes(&app), placed);
    assert_eq!(app.project().instances.len(), 1);
    assert_eq!(
        arrange_blocks(&app, 0)[2].3,
        None,
        "bars 5–6 are the song's own"
    );
    assert!(
        app.status.contains("Bars 5–6 are the song's own again"),
        "{}",
        app.status
    );

    // Capturing somewhere the section is not placed makes the section what is heard
    // there, places it there, and the first instance follows.
    app.apply(Action::CaptureSection {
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
    assert_eq!(app.project().instances.len(), 2);

    // Each step is one undo.
    app.apply(Action::Undo).unwrap();
    assert_eq!(song_notes(&app), placed);
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Undo).unwrap();
    assert_eq!(song_notes(&app), before);
    assert!(app.project().sections[0].items.is_empty());
}

#[test]
fn an_override_kept_over_a_sections_block_becomes_that_instances_own() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.project().sections[0].id;
    app.apply(Action::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    app.apply(Action::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    // A second part that the Lead lane can launch. Its own lane stays empty.
    placed_synth(
        &mut app,
        "Fill",
        vec![step_deg(9), Step::default(), step_deg(9), Step::default()],
    );
    let fill_placement = app.project().lanes[1].placements[0].id;
    app.apply(Action::DeletePlacement {
        placement: fill_placement,
    })
    .unwrap();
    let lane = app.project().lanes[0].id;
    let fill = app
        .project()
        .parts
        .iter()
        .find(|p| p.name == "Fill")
        .unwrap()
        .id;
    app.apply(Action::AddLanePart {
        lane,
        entry: LanePart::new(fill),
    })
    .unwrap();
    let song_before = app.project().lanes[0].placements.clone();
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
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Launch {
        lane,
        part: LanePart::new(fill),
        at: Some(cadence_core::material::Boundary::Now),
    })
    .unwrap();
    app.apply(Action::Advance { steps: 4 }).unwrap();
    app.press_keys(["Alt+c"]).unwrap();
    let own = |app: &App| app.project().instances[0].overrides.clone();
    assert_eq!(own(&app).len(), 1);
    assert_eq!(
        (
            own(&app)[0].lane,
            own(&app)[0].part,
            own(&app)[0].start_step
        ),
        (lane, fill, 0)
    );
    assert_eq!(
        app.project().lanes[0].placements,
        song_before,
        "nothing is left on the song under the Verse"
    );
    assert!(app.project().instances[1].overrides.is_empty());

    // It keeps growing with the playhead, still as the instance's own.
    let first_length = own(&app)[0].length_steps;
    app.apply(Action::Advance { steps: 16 }).unwrap();
    assert!(own(&app)[0].length_steps > first_length);
    assert_eq!(app.project().lanes[0].placements, song_before);
    app.apply(Action::Stop).unwrap();

    // The first Verse plays the fill where it was kept; the second is as it was.
    let kept = own(&app)[0].length_steps as u64;
    let notes = song_notes(&app);
    assert_ne!(in_bars(&notes, 0, kept), in_bars(&notes_before, 0, kept));
    assert_eq!(in_bars(&notes, 64, 32), in_bars(&notes_before, 64, 32));
    assert_eq!(
        in_bars(&notes, kept, 32 - kept),
        in_bars(&notes_before, kept, 32 - kept)
    );

    // Arrange marks the block as this instance's own, and the keys edit it here only.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(Some(lane), 0);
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
        app.status.contains("the section's plays here again"),
        "{}",
        app.status
    );
    assert_eq!(song_notes(&app), notes_before);
}

#[test]
fn a_sections_block_can_be_made_one_instances_own() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let verse = app.project().sections[0].id;
    app.apply(Action::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    app.apply(Action::PlaceSection {
        section: verse,
        start_step: 64,
    })
    .unwrap();
    let second_inst = app.project().instances[1].id;
    app.open_deck(DeckKind::Arrange).unwrap();
    let notes_before = song_notes(&app);

    // In the second Verse, make the block that Verse's own. Nothing changes in sound.
    app.set_arrange_cursor(None, 64);
    app.apply(Action::OwnSectionBlock { placement: None })
        .unwrap();
    assert_eq!(app.project().instances[1].overrides.len(), 1);
    assert_eq!(song_notes(&app), notes_before);
    assert!(
        app.apply(Action::OwnSectionBlock { placement: None })
            .is_err(),
        "already its own"
    );

    // Now the keys change the second Verse only.
    app.press_keys(["e", "<"]).unwrap();
    assert!(app.status.contains("in this Verse"), "{}", app.status);
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.project().instances[1].overrides[0].length_steps, 16);
    assert_eq!(app.project().sections[0].items[0].length_steps, 32);
    let notes = song_notes(&app);
    let first: Vec<_> = notes.iter().filter(|(step, _)| *step < 32).collect();
    let before_first: Vec<_> = notes_before.iter().filter(|(step, _)| *step < 32).collect();
    assert_eq!(first, before_first, "the first Verse is untouched");

    // Detaching the instance writes back what it plays, its own block included, so the
    // bars sound as they did.
    let with_own = song_notes(&app);
    app.apply(Action::DetachSection {
        section: verse,
        at_step: Some(64),
    })
    .unwrap();
    assert_eq!(song_notes(&app), with_own);
    assert_eq!(app.project().instances.len(), 1);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().instances[1].overrides.len(), 1);

    // Moving the instance takes what is its own along; removing it gives the section's back.
    app.apply(Action::MoveSectionInstance {
        instance: second_inst,
        start_step: 96,
    })
    .unwrap();
    assert_eq!(app.project().instances[1].start_step, 96);
    assert_eq!(app.project().instances[1].overrides.len(), 1);
    app.set_arrange_cursor(None, 96);
    app.press_keys(["x"]).unwrap();
    assert!(app.project().instances[1].overrides.is_empty());
}

#[test]
fn the_palette_places_captures_and_detaches_a_section_at_the_cursor() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();
    let verse = app.project().sections[0].id;

    // With the cursor inside the Verse, the palette offers to capture and to detach.
    app.arrange_ui.step = 4;
    app.press_keys([
        cadence_app::KeyStep::text(":capture verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.project().sections[0].items.len(), 1);

    // Elsewhere it offers to place the section there.
    app.arrange_ui.step = 4 * 16 + 3;
    app.press_keys([
        cadence_app::KeyStep::text(":verse here"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.project()
            .instances_of(verse)
            .iter()
            .map(|instance| instance.start_step)
            .collect::<Vec<_>>(),
        [0, 64]
    );

    // Detaching at the cursor writes that instance back to the song.
    app.press_keys([
        cadence_app::KeyStep::text(":detach verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.project().instances_of(verse).len(), 1);
    assert!(
        app.status.contains("the song's own again"),
        "{}",
        app.status
    );

    // Away from every instance, the section can be redefined from the cursor's bar.
    app.arrange_ui.step = 6 * 16;
    app.press_keys([
        cadence_app::KeyStep::text(":redefine verse"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.project()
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
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse_id = app.project().sections[0].id;
    app.apply(Action::CaptureSection {
        section: verse_id,
        at_step: None,
    })
    .unwrap();
    app.apply(Action::PlaceSection {
        section: verse_id,
        start_step: 64,
    })
    .unwrap();
    // The song's own Lead in bars 5–8 lies under the second verse; take it away so that
    // the two verses have nothing but the section to play.
    let under = app.project().lanes[0].placements[0].id;
    app.apply(Action::DeletePlacement { placement: under })
        .unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();
    let verse = |app: &App| app.project().sections[0].clone();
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

    // Resizing the block resizes it in both verses.
    app.press_keys(["e", "<", "<"]).unwrap();
    assert_eq!(verse(&app).items[0].length_steps, 32);
    assert_eq!(blocks(&app, 0), [(1, 2, true), (5, 2, true)]);
    assert!(app.status.contains("in every Verse"), "{}", app.status);
    instances_agree(&app);

    // Duplicating puts a second block after it in the section, and so in both verses.
    app.press_keys(["d"]).unwrap();
    assert_eq!(verse(&app).items.len(), 2);
    assert_eq!(app.arrange_ui.step, 32, "the cursor is on the copy");
    assert_eq!(
        blocks(&app, 0),
        [(1, 2, true), (3, 2, true), (5, 2, true), (7, 2, true)]
    );
    instances_agree(&app);

    // A block cannot leave its section or lie over another of its blocks.
    assert!(app.press_keys(["l"]).is_err(), "the Verse ends there");
    assert!(app.press_keys(["h"]).is_err(), "the first block is there");
    assert_eq!(verse(&app).items[1].start_step, 32);

    // Deleting it removes it from both verses; undo brings it back.
    app.press_keys(["x"]).unwrap();
    assert_eq!(verse(&app).items.len(), 1);
    assert!(app.status.contains("from every Verse"), "{}", app.status);
    app.apply(Action::Undo).unwrap();
    assert_eq!(verse(&app).items.len(), 2);
    app.apply(Action::Redo).unwrap();

    // Moving the remaining block along moves it in both verses, and the cursor with it.
    app.press_keys(["Esc"]).unwrap();
    app.set_arrange_cursor(None, 64);
    app.press_keys(["e", "l", "Esc"]).unwrap();
    assert_eq!(verse(&app).items[0].start_step, 4);
    assert_eq!(app.arrange_ui.step, 68, "still in the second verse");
    instances_agree(&app);

    // Moving it to another lane moves it there in both verses.
    // Place Bass from step 0 so it runs under both verses.
    placed_synth(&mut app, "Bass", vec![step_deg(7)]);
    let lead_lane = app.project().lanes[0].id;
    let bass_lane = app.project().lanes[1].id;
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(Some(lead_lane), 8);
    assert_eq!(app.selected_lane, Some(lead_lane));
    assert_eq!(
        app.selected_placement,
        Some(verse(&app).items[0].id),
        "on the Verse's block"
    );
    app.press_keys(["e", "j", "Esc"]).unwrap();
    assert_eq!(verse(&app).items[0].lane, bass_lane);
    assert_eq!(app.selected_lane, Some(bass_lane));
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
    use cadence_app::{ControlTarget, Detail};
    use cadence_core::material::ItemPhase;

    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 8 }).unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    let lead_inst = app.project().instruments[0].id;
    placed_on_inst(
        &mut app,
        "Answer",
        lead_inst,
        [7, 6, 5, 4].into_iter().map(step_deg).collect(),
    );
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse_id = app.project().sections[0].id;
    app.apply(Action::CaptureSection {
        section: verse_id,
        at_step: None,
    })
    .unwrap();
    app.apply(Action::PlaceSection {
        section: verse_id,
        start_step: 64,
    })
    .unwrap();
    for lane in 0..app.project().lanes.len() {
        while let Some(under) = app.project().lanes[lane].placements.first().map(|p| p.id) {
            app.apply(Action::DeletePlacement { placement: under })
                .unwrap();
        }
    }
    let verse = |app: &App| app.project().sections[0].clone();
    let lead_lane = app.project().lanes[0].id;
    let block = verse(&app)
        .items
        .iter()
        .find(|item| item.lane == lead_lane)
        .expect("the Verse plays Lead")
        .id;
    let item = |app: &App| {
        verse(app)
            .items
            .iter()
            .find(|item| item.id == block)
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

    // In the second verse, Enter opens the block's detail: it lies at bar 5 there.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(Some(lead_lane), 64);
    assert_eq!(app.selected_placement, Some(block));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.detail, Detail::Placement(block));
    assert_eq!(app.placement(block).unwrap().1.start_step, 64);
    let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
    let title = frame
        .decks
        .iter()
        .find_map(|deck| match &deck.view {
            cadence_app::view::DeckView::Object(view) => Some(view.title.clone()),
            _ => None,
        })
        .expect("the placement's detail deck");
    assert!(title.ends_with("B05 · every Verse"), "{title}");

    // Its phase steps through the three clocks a section's block can read; its offset is
    // the one written in the section.
    let control = |app: &App, wanted: fn(&ControlTarget) -> bool| {
        app.control_descriptors()
            .iter()
            .position(|c| wanted(&c.target))
            .expect("control")
    };
    app.apply(Action::SelectPlacement { placement: block })
        .unwrap();
    assert_eq!(app.arrange_ui.step, 64, "still in the second verse");
    assert_eq!(item(&app).phase, ItemPhase::Section);
    app.control_cursor = control(&app, |t| matches!(t, ControlTarget::PlacementPhase(_)));
    app.press_keys(["e", "l"]).unwrap();
    assert_eq!(item(&app).phase, ItemPhase::Restart);
    app.press_keys(["l"]).unwrap();
    assert_eq!(item(&app).phase, ItemPhase::Song);
    assert_ne!(
        heard(&app, 0),
        heard(&app, 64),
        "on the song's clock the verses differ"
    );
    app.press_keys(["l"]).unwrap();
    assert_eq!(item(&app).phase, ItemPhase::Section);
    assert_eq!(heard(&app, 0), heard(&app, 64));
    app.control_cursor = control(&app, |t| matches!(t, ControlTarget::PlacementOffset(_)));
    app.press_keys(["l"]).unwrap();
    assert_eq!(item(&app).offset_steps, 1);
    assert_eq!(heard(&app, 0), heard(&app, 64));
    app.press_keys(["h", "Esc"]).unwrap();
    assert_eq!(item(&app).offset_steps, 0);

    // A local exception written on the block is the section's: both verses play it.
    let before = heard(&app, 0);
    app.apply(Action::OpenLocalScope {
        placement: Some(block),
    })
    .unwrap();
    assert_eq!(app.scope, EditScope::Placement(block));
    app.press_keys(["0", "e", "k", "Esc"]).unwrap();
    assert_eq!(item(&app).exceptions.len(), 1);
    assert_ne!(heard(&app, 0), before);
    assert_eq!(heard(&app, 0), heard(&app, 64));
    app.press_keys(["Esc"]).unwrap();

    // Action::UpdatePlacement reaches a section block by its ID too.
    app.apply(Action::UpdatePlacement {
        placement: block,
        start_step: None,
        length_steps: Some(32),
        part: None,
        phase: None,
        offset_steps: None,
    })
    .unwrap();
    assert_eq!(item(&app).length_steps, 32);
    app.apply(Action::UpdatePlacement {
        placement: block,
        start_step: None,
        length_steps: None,
        part: None,
        phase: Some(ItemPhase::Section),
        offset_steps: None,
    })
    .unwrap();

    // Yank and paste put a copy after it in the section, so in both verses.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(Some(lead_lane), 64);
    app.press_keys(["y", "p"]).unwrap();
    let on_lead: Vec<_> = verse(&app)
        .items
        .iter()
        .filter(|item| item.lane == lead_lane)
        .map(|item| (item.start_step, item.length_steps, item.phase))
        .collect();
    assert_eq!(
        on_lead,
        [(0, 32, ItemPhase::Section), (32, 32, ItemPhase::Section)]
    );
    assert!(app.project().lanes[0].placements.is_empty());
    assert_eq!(heard(&app, 0), heard(&app, 64));
    // The two fill the Verse's four bars, so a third has no room in it.
    let full = app.press_keys(["p"]).unwrap_err();
    assert!(full.to_string().contains("inside Verse"), "{full}");

    // The copy can play another part: the choice is the section's.
    let answer = app
        .project()
        .parts
        .iter()
        .find(|part| part.name == "Answer")
        .unwrap()
        .id;
    let copy = app.selected_placement.expect("the pasted copy");
    app.apply(Action::UpdatePlacement {
        placement: copy,
        start_step: None,
        length_steps: None,
        part: Some(answer),
        phase: None,
        offset_steps: None,
    })
    .unwrap();
    assert!(verse(&app)
        .items
        .iter()
        .any(|item| item.id == copy && item.part == answer));
    assert_eq!(heard(&app, 0), heard(&app, 64));
}

#[test]
fn the_views_that_follow_placements_see_a_sections_blocks() {
    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 4 }).unwrap();
    placed_synth(
        &mut app,
        "Lead",
        [0, 1, 2, 3, 4].into_iter().map(step_deg).collect(),
    );
    app.apply(Action::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let verse = app.project().sections[0].id;
    app.apply(Action::CaptureSection {
        section: verse,
        at_step: None,
    })
    .unwrap();
    assert!(app.project().lanes[0].placements.is_empty());
    let item = app.project().sections[0].items[0].id;

    // A note the Verse plays can be inspected like any other: its provenance names the
    // lane and the block that made it.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.apply(Action::SetArrangeView {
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
    assert!(app.is_arrangement_inspection());
    let inspector = app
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

    // The Pattern deck does not call the pattern unused: it is placed, by the Verse.
    let pattern = app.project().parts[0].pattern;
    app.apply(Action::SelectPattern { pattern }).unwrap();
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
fn placement_scope_row_and_typed_section_actions_work_without_ex_commands() {
    use cadence_app::{ControlTarget, Detail};
    use cadence_core::material::ItemPhase;
    use cadence_core::music::EndRule;

    let mut app = empty_app();
    app.apply(Action::SetBars { bars: 12 }).unwrap();
    app.apply(Action::PlacedPart {
        name: "Lead".into(),
        sound: PlacedSound::New(SoundChoice::Preset("init".into())),
        notes: vec![
            Step {
                active: true,
                pitch: Pitch::degree(0),
                ..Step::default()
            },
            Step::default(),
            Step {
                active: true,
                pitch: Pitch::degree(2),
                ..Step::default()
            },
            Step::default(),
        ],
        start_step: 0,
        length_steps: Some(64),
        transpose: None,
        velocity_scale: None,
    })
    .unwrap();

    // Create a harmony pattern and wire song harmony/feel/end-rule via typed Actions.
    app.apply(Action::CreatePattern {
        name: "Prog".into(),
        kind: PatternKind::Values {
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
    let prog = app.selected_pattern.unwrap();
    app.apply(Action::SetSongHarmony {
        pattern: Some(prog),
    })
    .unwrap();
    app.apply(Action::SetSongFeel { amount: Some(0.15) })
        .unwrap();
    app.apply(Action::SetEndRule {
        rule: EndRule::Stop,
    })
    .unwrap();
    assert_eq!(app.project().harmony, Some(prog));
    assert!((app.project().feel.unwrap() - 0.15).abs() < 1e-4);

    // Create, capture, place twice, resize, rename, set key/harmony, move, and loop a section.
    app.apply(Action::CreateSection {
        name: "Chorus".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let sec_id = app.project().sections[0].id;
    app.apply(Action::CaptureSection {
        section: sec_id,
        at_step: Some(0),
    })
    .unwrap();
    app.apply(Action::PlaceSection {
        section: sec_id,
        start_step: 64,
    })
    .unwrap();
    assert_eq!(app.project().instances.len(), 2);
    let second_inst = app.project().instances[1].id;

    app.apply(Action::MoveSectionInstance {
        instance: second_inst,
        start_step: 96,
    })
    .unwrap();
    assert_eq!(app.project().instances[1].start_step, 96);

    app.apply(Action::SetSectionKey {
        section: sec_id,
        key: Some(Key {
            root_midi: 62,
            scale: named_scale("dorian").unwrap(),
        }),
    })
    .unwrap();
    app.apply(Action::SetSectionHarmony {
        section: sec_id,
        harmony: Some(prog),
    })
    .unwrap();
    app.apply(Action::ResizeSection {
        section: sec_id,
        length_steps: 48,
    })
    .unwrap();
    assert_eq!(app.project().sections[0].length_steps, 48);
    app.apply(Action::RenameSection {
        section: sec_id,
        name: "Hook".into(),
    })
    .unwrap();
    assert_eq!(app.project().sections[0].name, "Hook");

    // Loop actions.
    app.apply(Action::LoopSection { section: sec_id }).unwrap();
    assert!(app.playing_loop().is_some());
    app.apply(Action::DisableLoop).unwrap();
    assert!(app.playing_loop().is_none());
    app.apply(Action::SetLoopRegion {
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    assert!(app.playing_loop().is_some());
    app.apply(Action::ClearLoop).unwrap();
    assert!(app.playing_loop().is_none());

    // Open the shared section block in Detail::Placement and toggle its Scope row interactively.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_arrange_cursor(None, 96);
    app.press_keys(["Enter"]).unwrap();
    assert!(
        !app.status.contains(":section"),
        "block reach status must never leak Ex syntax: {}",
        app.status
    );
    let scope_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::PlacementScope(_)))
        .expect("SECTION / Scope row in Detail::Placement");
    assert_eq!(
        app.control_descriptors()[scope_idx].display,
        "every Hook (§)"
    );

    // Enter on Scope promotes the block to this instance's own while keeping Detail::Placement focused.
    app.control_cursor = scope_idx;
    app.press_keys(["Enter"]).unwrap();
    assert!(app.deck_focused());
    assert!(matches!(app.detail, cadence_app::Detail::Placement(_)));
    assert_eq!(app.control_cursor, scope_idx);
    assert_eq!(
        app.control_descriptors()[scope_idx].display,
        "this Hook (‡)"
    );
    assert_eq!(app.project().instances[1].overrides.len(), 1);

    // Update placement clock atomically via Action::UpdatePlacement.
    let Detail::Placement(own_id) = app.detail else {
        unreachable!()
    };
    app.apply(Action::UpdatePlacement {
        placement: own_id,
        start_step: None,
        length_steps: Some(32),
        part: None,
        phase: Some(ItemPhase::Restart),
        offset_steps: Some(4),
    })
    .unwrap();
    assert_eq!(app.project().instances[1].overrides[0].length_steps, 32);
    assert_eq!(
        app.project().instances[1].overrides[0].phase,
        ItemPhase::Restart
    );
    assert_eq!(app.project().instances[1].overrides[0].offset_steps, 4);

    // Backspace in Edit mode (or Enter) on Scope reverts cleanly to the shared section block.
    app.press_keys(["e", "Backspace", "Esc"]).unwrap();
    assert!(app.deck_focused());
    assert_eq!(
        app.control_descriptors()[scope_idx].display,
        "every Hook (§)"
    );
    assert!(app.project().instances[1].overrides.is_empty());

    // OpenLocalScope via 'o' in Detail::Placement works without Ex commands.
    app.press_keys(["o"]).unwrap();
    assert!(matches!(app.scope, cadence_app::EditScope::Placement(_)));

    // UnplaceSection removes the second instance cleanly.
    app.apply(Action::UnplaceSection {
        instance: second_inst,
    })
    .unwrap();
    assert_eq!(app.project().instances.len(), 1);
}
