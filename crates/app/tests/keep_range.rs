//! Replay and Keep agree at every heard lane boundary.
use cadence_app::StudioCommand;
use cadence_app::{layout::DeckKind, pointer::PerformanceOp, view::DeckView, App};
use cadence_core::{
    domain::BarCount,
    material::{
        Boundary, Id, Item, Lane, Launchable, Node, NodeBody, PhaseMode, Placement, Project,
        Section, SectionInstance,
    },
    mixer::Rack,
    music::{NoteEvent, StepChange, TimeSignature},
    rack::RackPatch,
    runtime::AudioSnapshot,
    score::ScoreWindow,
};

const LEAD: Id = 11;
const LOW: Id = 1;
const HIGH: Id = 2;

fn song(placements: impl IntoIterator<Item = Placement>) -> Project {
    let mut project = Project::empty();
    project.bars = BarCount::new(4).unwrap();
    project
        .racks
        .push(Rack::voice(10, "Synth", RackPatch::default_synth()));
    for (id, name, midi) in [(LOW, "Question", 60), (HIGH, "Answer", 72)] {
        project.nodes.push(Node::named(
            id,
            name,
            NodeBody::Notes {
                length_steps: 8,
                events: vec![
                    NoteEvent::midi(0, midi),
                    NoteEvent::midi(3, midi + 1).with_offset(0.25),
                ],
            },
        ));
    }
    let mut lead = Lane::new(LEAD, "Lead", 10);
    lead.placements.extend(placements);
    project.lanes.push(lead);
    project
}

fn studio(project: Project) -> App {
    App::new_in_memory(project, "phrases.json".into()).unwrap()
}

fn begin(app: &mut App) {
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
}

fn finish(app: &mut App, steps: u64) {
    app.live(cadence_app::LiveOp::Advance { steps }).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(false))
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
}

fn keep(app: &mut App, start_bar: usize, end_bar: usize) {
    app.author(cadence_app::ParamOp::KeepRange { start_bar, end_bar })
        .unwrap();
}

fn hits(score: &ScoreWindow, step: u64) -> Vec<(u8, f32, f32, f32)> {
    score
        .step_events(step)
        .iter()
        .map(|e| (e.midi, e.offset, e.gate, e.velocity))
        .collect()
}

fn assert_replayed(app: &App, from: u64, until: u64, dest: u64) {
    let recording = app.playback().current_take().unwrap().compile(0).unwrap();
    let score = app.document().project().compile().unwrap();
    for step in from..until {
        let (_, window) = recording
            .iter()
            .rev()
            .find(|(start, _)| *start <= step)
            .unwrap();
        assert_eq!(
            hits(&score, dest + step - from),
            hits(window, step),
            "transport step {step}"
        );
    }
}

#[test]
fn two_phrases_in_one_unedited_take_bar_survive_enter_without_history() {
    let mut app = studio(song([
        Placement::new(21, LOW, 0, 8),
        Placement::new(22, HIGH, 8, 8),
    ]));
    begin(&mut app);
    finish(&mut app, 16);
    let before = app.document().project().clone();
    let revision = app.document().revision();
    assert!(app.playback().current_take().unwrap().events.is_empty());
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    app.pointer_performance(PerformanceOp::SelectTakeBar {
        bar_index: 0,
        modifiers: cadence_app::KeyModifiers::NONE,
    })
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    let score = app.document().project().compile().unwrap();
    assert_eq!(score.step_events(0)[0].midi, 60);
    assert_eq!(score.step_events(8)[0].midi, 72);
    assert_replayed(&app, 0, 16, 0);
    assert_eq!(app.document().revision(), revision);
    assert_eq!(app.document().project(), &before);
    assert_eq!(app.status(), "Arrangement already matches take bar 1");
}

#[test]
fn uncovered_steps_stay_empty_between_short_phrases() {
    let mut app = studio(song([
        Placement::new(21, LOW, 2, 4),
        Placement::new(22, HIGH, 8, 4),
    ]));
    begin(&mut app);
    finish(&mut app, 16);
    keep(&mut app, 1, 1);
    assert_replayed(&app, 0, 16, 0);
    let sheets = app.document().project().sheets();
    for gap in [0, 1, 6, 7, 12, 15] {
        assert!(sheets.at(LEAD, gap).is_none());
    }
}

#[test]
fn a_pickup_and_visit_silence_cover_only_their_heard_steps() {
    let mut base = Placement::new(21, LOW, 0, 32);
    base.phase = PhaseMode::Restart;
    base.exceptions.push(StepChange {
        step: 11,
        events: vec![NoteEvent::midi(11, 71)],
    });
    let mut project = song([base]);
    let mut section = Section::new(30, "Chorus", 16);
    section.items.push(Item::Play {
        lane: LEAD,
        placement: Placement::in_section(31, HIGH, -3, 8),
    });
    let mut visit = SectionInstance::new(32, 30, 8);
    visit.overrides.push(Item::Silence {
        id: 33,
        lane: LEAD,
        start_step: -1,
        length_steps: 2,
    });
    project.sections.push(section);
    project.instances.push(visit);
    let mut app = studio(project);
    begin(&mut app);
    finish(&mut app, 16);
    keep(&mut app, 1, 1);
    assert_replayed(&app, 0, 16, 0);
    let sheets = app.document().project().sheets();
    for (step, id) in [(5, 31), (7, 33), (9, 31)] {
        assert_eq!(sheets.at(LEAD, step).unwrap().id(), id);
    }
}

#[test]
fn mixed_meter_cards_write_exactly_the_marked_passage() {
    let mut project = song([Placement::new(21, LOW, 0, 48)]);
    let mut section = Section::new(30, "Waltz", 12);
    section.conductor.time_signature = Some(TimeSignature::new(3, 4).unwrap());
    project.sections.push(section);
    project.instances.push(SectionInstance::new(31, 30, 16));
    let mut app = studio(project);
    begin(&mut app);
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: LEAD,
        entry: Launchable::new(HIGH),
        at: Some(Boundary::Now),
    })
    .unwrap();
    finish(&mut app, 28);
    let take = app.playback().current_take().unwrap();
    assert_eq!(take.bars(), 3);
    assert_eq!(take.review().unwrap().selection(2, 2).unwrap(), 16..28);
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    let view = app
        .frame_view(&AudioSnapshot::default(), "ready")
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Take(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        view.bars.iter().map(|b| b.song_bar).collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3)]
    );
    assert_eq!(view.events[0].bar_offset, 1.0);
    keep(&mut app, 2, 2);
    assert_replayed(&app, 16, 28, 16);
    let sheets = app.document().project().sheets();
    assert_eq!(sheets.at(LEAD, 28).unwrap().as_play().unwrap().node, LOW);
}

#[test]
fn a_loop_keeps_each_pass_with_the_original_restart_phase_and_exceptions() {
    let mut answer = Placement::new(22, HIGH, 4, 4);
    answer.phase = PhaseMode::Restart;
    answer.exceptions.push(StepChange {
        step: 2,
        events: vec![NoteEvent::midi(2, 75).with_offset(0.125)],
    });
    let mut app = studio(song([Placement::new(21, LOW, 0, 4), answer]));
    app.live(cadence_app::LoopChange::Span {
        start: 0,
        length: 8,
    })
    .unwrap();
    begin(&mut app);
    finish(&mut app, 16);
    assert_eq!(app.playback().current_take().unwrap().bars(), 2);
    keep(&mut app, 1, 2);
    assert_replayed(&app, 0, 16, 0);
    let score = app.document().project().compile().unwrap();
    assert_eq!(score.step_events(14)[0].midi, 75);
}

#[test]
fn recording_mid_bar_never_overwrites_music_outside_the_recording() {
    let mut app = studio(song([Placement::new(21, LOW, 0, 32)]));
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 5 }).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: LEAD,
        entry: Launchable::new(HIGH),
        at: Some(Boundary::Now),
    })
    .unwrap();
    finish(&mut app, 14);
    let take = app.playback().current_take().unwrap();
    let review = take.review().unwrap();
    assert_eq!(review.selection(1, 1).unwrap(), 5..16);
    assert_eq!(review.selection(2, 2).unwrap(), 16..19);
    keep(&mut app, 1, 2);
    assert_replayed(&app, 5, 19, 5);
    let sheets = app.document().project().sheets();
    for outside in [4, 19] {
        assert_eq!(
            sheets.at(LEAD, outside).unwrap().as_play().unwrap().node,
            LOW
        );
    }
}

#[test]
fn rejected_split_preserves_the_song_take_and_revision() {
    let mut app = studio(song([Placement::new(Id::MAX - 1, LOW, 0, 32)]));
    begin(&mut app);
    app.live(cadence_app::LiveOp::Advance { steps: 3 }).unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: LEAD,
        entry: Launchable::new(HIGH),
        at: Some(Boundary::Now),
    })
    .unwrap();
    finish(&mut app, 13);
    let song = app.document().project().clone();
    let state = app.document().revision();
    let before = app.playback().current_take().unwrap();
    let failure = app
        .author(cadence_app::ParamOp::KeepRange {
            start_bar: 1,
            end_bar: 1,
        })
        .unwrap_err();
    assert!(failure.to_string().contains("identity space exhausted"));
    assert_eq!(app.document().revision(), state);
    assert_eq!(app.document().project(), &song);
    use cadence_formats::take::write_take_jsonl;
    assert_eq!(
        write_take_jsonl(&app.playback().current_take().unwrap()).unwrap(),
        write_take_jsonl(&before).unwrap()
    );
}

#[test]
fn restoring_a_replaced_second_phrase_is_one_edit() {
    let mut app = studio(song([
        Placement::new(21, LOW, 0, 8),
        Placement::new(22, HIGH, 8, 8),
    ]));
    begin(&mut app);
    finish(&mut app, 16);
    app.author(cadence_app::ScoreEdit::DeletePlacement { placement: 22 })
        .unwrap();
    let changed = app.document().project().clone();
    let revision = app.document().revision();
    keep(&mut app, 1, 1);
    assert_eq!(app.document().revision(), revision + 1);
    assert_replayed(&app, 0, 16, 0);
    assert_eq!(app.document().project().lanes[0].placements[0].id, 21);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &changed);
}

#[test]
fn a_changed_section_gets_an_override_only_on_the_selected_visit() {
    let mut project = song([]);
    let mut section = Section::new(30, "Chorus", 16);
    section.items.push(Item::Play {
        lane: LEAD,
        placement: Placement::in_section(31, HIGH, 0, 16),
    });
    project.sections.push(section);
    project.instances.extend([
        SectionInstance::new(32, 30, 0),
        SectionInstance::new(33, 30, 16),
    ]);
    let mut app = studio(project);
    begin(&mut app);
    finish(&mut app, 32);
    let mut section = app.document().project().sections[0].clone();
    section.items[0] = Item::Play {
        lane: LEAD,
        placement: Placement::in_section(31, LOW, 0, 16),
    };
    app.author(cadence_app::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::PutSection { section },
    })
    .unwrap();
    keep(&mut app, 1, 1);
    assert_replayed(&app, 0, 16, 0);
    assert!(app.document().project().instances[1].overrides.is_empty());
    assert_eq!(
        app.document().project().compile().unwrap().step_events(16)[0].midi,
        60
    );
}

#[test]
fn live_rides_do_not_split_placements_or_detach_their_bindings() {
    use cadence_core::mixer::{OutParam, RackRef};
    use cadence_core::params::{ParamRef, VoiceSlotParam};
    let mut project = song([Placement::new(21, LOW, 0, 64)]);
    let mut section = Section::new(30, "Pinned", 32);
    let target = ParamRef::Placement {
        placement: 21,
        slot: VoiceSlotParam::Dynamics,
    };
    section.values.push((target, 0.5));
    project.sections.push(section);
    project.instances.push(SectionInstance::new(32, 30, 0));
    let mut app = studio(project);
    begin(&mut app);
    for t in 1..32 {
        app.live(cadence_app::LiveOp::Advance { steps: 1 }).unwrap();
        app.live(cadence_app::LiveOp::LiveValue {
            target: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Pan,
            },
            value: Some(t as f32 / 32.0),
        })
        .unwrap();
    }
    finish(&mut app, 1);
    let before = app.document().project().clone();
    keep(&mut app, 1, 2);
    assert_eq!(app.document().project(), &before);
    assert!(app.document().project().is_driven(target));
    begin(&mut app);
    app.live(cadence_app::LiveOp::Launch {
        lane: LEAD,
        entry: Launchable::new(HIGH),
        at: Some(Boundary::Now),
    })
    .unwrap();
    finish(&mut app, 8);
    let error = app
        .author(cadence_app::ParamOp::KeepRange {
            start_bar: 1,
            end_bar: 1,
        })
        .unwrap_err();
    assert!(error.to_string().contains("detach"));
    assert_eq!(app.document().project(), &before);
}

#[test]
fn an_oversized_review_cannot_replace_the_loaded_take() {
    use cadence_app::MemoryHostIo;
    use std::sync::Arc;
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::new_with_host_io(
        song([Placement::new(21, LOW, 0, 16)]),
        "/virtual/song.json".into(),
        io.clone(),
    )
    .unwrap();
    begin(&mut app);
    finish(&mut app, 16);
    let mut oversized = app.playback().current_take().unwrap();
    oversized.end_step = u64::MAX;
    let path = "/virtual/oversized.take.jsonl";
    io.insert_take(path, oversized);
    let error = app
        .session(cadence_app::SessionOp::LoadTake { path: path.into() })
        .unwrap_err();
    assert!(error.to_string().contains("interactive review"));
    assert_eq!(app.playback().current_take().unwrap().steps(), 16);
}

#[test]
fn restoring_a_deleted_lane_requires_an_explicit_destination() {
    let mut app = studio(song([Placement::new(21, LOW, 0, 8)]));
    begin(&mut app);
    finish(&mut app, 16);
    app.author(cadence_app::ScoreEdit::DeleteLane { lane: LEAD })
        .unwrap();
    let revision = app.document().revision();
    let error = app
        .author(cadence_app::ParamOp::KeepRange {
            start_bar: 1,
            end_bar: 1,
        })
        .unwrap_err();
    assert!(error.to_string().contains("sounding lane"));
    assert_eq!(app.document().revision(), revision);
    assert!(app.document().project().lanes.is_empty());
}

#[test]
fn the_heard_definition_survives_a_changed_visit_substitution() {
    let mut project = song([Placement::new(21, LOW, 0, 32)]);
    project.sections.push(Section::new(30, "Verse", 16));
    let mut verse = SectionInstance::new(31, 30, 0);
    verse.node_overrides.push((LOW, HIGH));
    project.instances.push(verse.clone());
    let mut app = studio(project);
    begin(&mut app);
    finish(&mut app, 32);
    verse.node_overrides.clear();
    app.author(cadence_app::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::PutInstance { instance: verse },
    })
    .unwrap();
    keep(&mut app, 1, 2);
    assert_replayed(&app, 0, 32, 0);
}

#[test]
fn a_loop_relocated_over_another_key_retains_its_original_conductor() {
    use cadence_core::material::Key;
    let mut project = song([]);
    project.nodes[0].body = NodeBody::Notes {
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 1)],
    };
    let mut verse = Section::new(30, "Verse", 16);
    verse.items.push(Item::Play {
        lane: LEAD,
        placement: Placement::in_section(31, LOW, 0, 16),
    });
    project.sections.push(verse);
    for (id, step, root_midi) in [(32, 0, 60), (33, 16, 67)] {
        let mut visit = SectionInstance::new(id, 30, step);
        visit.conductor.key = Some(Key {
            root_midi,
            scale: project.scale.clone(),
        });
        project.instances.push(visit);
    }
    let mut app = studio(project);
    app.live(cadence_app::LoopChange::Span {
        start: 0,
        length: 16,
    })
    .unwrap();
    begin(&mut app);
    finish(&mut app, 32);
    keep(&mut app, 1, 2);
    assert_replayed(&app, 0, 32, 0);
}

#[test]
fn a_section_launch_restarts_when_the_next_visit_begins_mid_bar() {
    let mut project = song([]);
    project.sections.push(Section::new(30, "Turn", 6));
    project.instances.extend([
        SectionInstance::new(31, 30, 0),
        SectionInstance::new(32, 30, 6),
    ]);
    let mut app = studio(project);
    begin(&mut app);
    app.live(cadence_app::LiveOp::Launch {
        lane: LEAD,
        entry: Launchable {
            node: LOW,
            phase: PhaseMode::Section,
            offset_steps: 0,
        },
        at: Some(Boundary::Now),
    })
    .unwrap();
    finish(&mut app, 16);
    keep(&mut app, 1, 1);
    assert_replayed(&app, 0, 16, 0);
}

#[test]
fn a_live_only_take_replays_launches_and_rejects_ambiguous_score_writes() {
    use cadence_app::MemoryHostIo;
    use cadence_core::material::Override;
    use cadence_core::take::TakeJournal;
    use std::sync::Arc;

    let mut project = song([Placement::new(21, LOW, 0, 16)]);
    project.lanes.push(Lane::new(12, "Live response", 10));
    let active = Override {
        lane: 12,
        entry: Launchable::new(HIGH),
        anchor: 0,
    };
    let take = TakeJournal::open_with_sink(
        None,
        None,
        &project,
        &Default::default(),
        &[active],
        0,
        None,
        Vec::new(),
    )
    .unwrap()
    .snapshot(16);
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let path = "/virtual/live.take.jsonl";
    io.insert_take(path, take);
    let mut app = App::new_with_host_io(project.clone(), "/virtual/show.json".into(), io).unwrap();
    app.session(cadence_app::SessionOp::LoadTake { path: path.into() })
        .unwrap();
    let revision = app.document().revision();
    let error = app
        .author(cadence_app::ParamOp::KeepRange {
            start_bar: 1,
            end_bar: 1,
        })
        .unwrap_err();
    assert!(error.to_string().contains("recorded Score timeline"));
    assert_eq!(app.document().project(), &project);
    assert_eq!(app.document().revision(), revision);
    let replay = app.playback().current_take().unwrap().compile(0).unwrap();
    let events = replay[0].1.step_events(0);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].midi, 72);
}

fn adjacent_visits(later_first: bool, gap_in_chorus: bool) -> App {
    let mut project = song([]);
    project.timing.launch = Boundary::Now;
    project.nodes.push(Node::named(
        3,
        "Held response",
        NodeBody::Notes {
            length_steps: 1,
            events: vec![NoteEvent::midi(0, 80)],
        },
    ));
    let mut verse = Section::new(30, "Verse", 16);
    verse.items.push(Item::Play {
        lane: LEAD,
        placement: Placement::in_section(31, LOW, 0, if gap_in_chorus { 22 } else { 16 }),
    });
    let mut chorus = Section::new(40, "Chorus", 16);
    chorus.items.push(Item::Play {
        lane: LEAD,
        placement: Placement::in_section(41, HIGH, -2, if gap_in_chorus { 4 } else { 18 }),
    });
    if gap_in_chorus {
        chorus.items.push(Item::Play {
            lane: LEAD,
            placement: Placement::in_section(42, HIGH, 4, 12),
        });
    }
    project.sections.extend([verse, chorus]);
    project.instances.extend([
        SectionInstance::new(32, 30, 0),
        SectionInstance::new(43, 40, 16),
    ]);
    if later_first {
        project.instances.reverse();
    }
    studio(project)
}

fn launch_response(app: &mut App) {
    app.live(cadence_app::LiveOp::Launch {
        lane: LEAD,
        entry: Launchable::new(3),
        at: Some(Boundary::Now),
    })
    .unwrap();
}

#[test]
fn kept_launch_spans_the_incoming_pickup_in_either_storage_order() {
    for later_first in [false, true] {
        let mut app = adjacent_visits(later_first, false);
        let before = app.document().project().clone();
        begin(&mut app);
        launch_response(&mut app);
        finish(&mut app, 16);
        keep(&mut app, 1, 1);
        assert_replayed(&app, 0, 16, 0);
        let first = &app.document().project().instance(32).unwrap().overrides;
        let second = &app.document().project().instance(43).unwrap().overrides;
        assert_eq!(first.len(), 1);
        assert_eq!((first[0].start_step(), first[0].length_steps()), (0, 14));
        assert_eq!(second.len(), 1);
        assert_eq!((second[0].start_step(), second[0].length_steps()), (-2, 2));
        assert_eq!(second[0].as_play().unwrap().node, 3);
        assert_eq!(
            hits(&app.document().project().compile().unwrap(), 16),
            hits(&before.compile().unwrap(), 16)
        );
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &before);
    }
}

#[test]
fn a_later_gap_preserves_the_earlier_tail_while_a_pickup_overrides_it() {
    for later_first in [false, true] {
        let mut app = adjacent_visits(later_first, true);
        begin(&mut app);
        launch_response(&mut app);
        finish(&mut app, 32);
        keep(&mut app, 1, 2);
        assert_replayed(&app, 0, 32, 0);
        let sheets = app.document().project().sheets();
        for (step, owner) in [(13, 32), (14, 43), (17, 43), (18, 32), (19, 32), (20, 43)] {
            let played = sheets.at(LEAD, step).unwrap();
            assert_eq!(played.instance.unwrap().id, owner, "step {step}");
            assert_eq!(played.as_play().unwrap().node, 3);
        }
    }
}

#[test]
fn a_kept_mute_covers_the_winning_pickup_without_silencing_the_hidden_tail() {
    for later_first in [false, true] {
        let mut app = adjacent_visits(later_first, false);
        begin(&mut app);
        launch_response(&mut app);
        app.live(cadence_app::LiveOp::Advance { steps: 14 })
            .unwrap();
        app.live(cadence_app::LiveOp::set_lane_muted(LEAD, true))
            .unwrap();
        finish(&mut app, 2);
        app.live(cadence_app::LiveOp::set_lane_muted(LEAD, false))
            .unwrap();
        keep(&mut app, 1, 1);
        assert_replayed(&app, 0, 16, 0);
        let pickup = &app.document().project().instance(43).unwrap().overrides;
        assert!(matches!(
            pickup.as_slice(),
            [Item::Silence {
                start_step: -2,
                length_steps: 2,
                ..
            }]
        ));
        let earlier = &app.document().project().instance(32).unwrap().overrides;
        assert_eq!(earlier.len(), 1);
        assert_eq!(earlier[0].length_steps(), 14);
    }
}
