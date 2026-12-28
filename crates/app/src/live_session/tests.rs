//! Exercise rejected and accepted edits against the same recording session.
use crate::{Action, App, StageChoice};
use cadence_core::material::{Boundary, Edit, EditTiming, Launchable, Project};
use cadence_core::mixer::{LiveFlags, OutParam, RackRef};
use cadence_core::params::ParamRef;
use cadence_core::take::TakeChange;

fn recording() -> App {
    recording_at(Boundary::Now, EditTiming::Now)
}

fn recording_at(launch: Boundary, edits: EditTiming) -> App {
    let mut project = Project::demo();
    project.timing.launch = launch;
    project.timing.edits = edits;
    project.end = cadence_core::music::EndRule::Loop;
    let mut app = App::new_in_memory(project, "working.json".into()).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app
}

const GAIN: ParamRef = ParamRef::Out {
    rack: RackRef::Master,
    param: OutParam::Gain,
};

fn launch(app: &App) -> Action {
    let lane = &app.project().lanes[0];
    Action::Launch {
        lane: lane.id,
        entry: Launchable::new(lane.placements[0].node),
        at: Some(Boundary::Now),
    }
}

/// The document can compile but the transport cannot address a complete next
/// ring. Exercise the real compiler failure after candidate preparation.
fn reject_window(app: &mut App, action: impl FnOnce(&mut App) -> anyhow::Result<()>) {
    let clock = (app.transport_step(), app.transport_next(), app.playing());
    let next = u64::MAX - 256;
    app.session_mut().set_clock(next - 1, next, true);
    let before = app.live_state();
    let project = app.project().clone();
    let heard = app.live().heard_snapshot();
    let flags = app.flags().clone();
    let revision = app.revision();
    let dirty = app.dirty();
    let stage = app.staging().map(<[_]>::to_vec);
    let arrangement = app.compiled_project().clone();
    let window = app.audio_project().clone();
    let base = app.live().base;
    let error = action(app).unwrap_err();
    assert!(
        error.to_string().contains("window exceeds step range"),
        "{error:#}"
    );
    assert_eq!(app.live_state(), before);
    assert_eq!(app.live().base, base);
    assert_eq!(app.audio_project(), &window);
    assert_eq!(app.compiled_project(), &arrangement);
    assert_eq!(app.project(), &project);
    assert_eq!(app.live().heard(), heard.as_ref());
    assert_eq!(app.flags(), &flags);
    assert_eq!(app.revision(), revision);
    assert_eq!(app.dirty(), dirty);
    assert_eq!(app.staging(), stage.as_deref());
    app.session_mut().set_clock(clock.0, clock.1, clock.2);
}

#[test]
fn rejected_rides_releases_and_keep_do_not_enter_the_take_or_history() {
    let mut app = recording();
    let ride = || Action::LiveValue {
        target: GAIN,
        value: Some(0.36),
    };
    reject_window(&mut app, |app| app.apply(ride()).map(drop));
    app.apply(ride()).unwrap();
    reject_window(&mut app, |app| {
        app.apply(Action::ReleaseLiveValues).map(drop)
    });
    let keep = || Action::KeepLiveValue {
        target: GAIN,
        flatten: false,
    };
    reject_window(&mut app, |app| app.apply(keep()).map(drop));
    assert_eq!(app.current_take().unwrap().events.len(), 1);
    let original = app.project().clone();
    app.apply(keep()).unwrap();
    assert!(app.live().live_values().is_empty());
    let take = app.current_take().unwrap();
    assert_eq!(take.events.len(), 3);
    let replay = take.states().unwrap();
    let (_, state) = replay.last().unwrap();
    assert_eq!(state.project.as_ref(), app.project());
    assert!(state.live_values.is_empty());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn staged_flags_and_launch_survive_rejection_and_fire_once() {
    let mut app = recording();
    app.apply(Action::Stage).unwrap();
    let lane = app.project().lanes[1].id;
    app.apply(Action::SetLaneMuted { lane, muted: true })
        .unwrap();
    app.apply(launch(&app)).unwrap();
    let fire = || Action::FinishStaging {
        choice: StageChoice::Fire,
    };
    reject_window(&mut app, |app| app.apply(fire()).map(drop));
    app.apply(fire()).unwrap();
    assert!(app.staging().is_none());
    assert!(app.flags().lane_muted(lane));
    assert_eq!(app.live().pending().len(), 2);
    reject_window(&mut app, |app| {
        app.apply(Action::CancelPending { all: true }).map(drop)
    });
    app.advance(2);
    assert_eq!(app.live().active().len(), 1);
    assert!(app.live().heard_flags().lane_muted(lane));
    assert_eq!(app.current_take().unwrap().events.len(), 2);
}

#[test]
fn rejected_recovery_preserves_redo_and_accepted_recovery_replays() {
    let mut app = recording();
    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    app.apply(Action::Undo).unwrap();
    let mut recovered = app.project().clone();
    recovered.bpm = cadence_core::domain::Bpm::new(153.0).unwrap();
    let mut flags = LiveFlags::default();
    flags.set_lane_muted(recovered.lanes[0].id, true);
    reject_window(&mut app, |app| {
        app.restore_recovered_snapshot(recovered.clone(), flags.clone())
    });
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 142.0);
    app.restore_recovered_snapshot(recovered.clone(), flags.clone())
        .unwrap();
    assert_eq!(app.live().heard(), &recovered);
    assert_eq!(app.live().heard_flags(), &flags);
    let states = app.current_take().unwrap().states().unwrap();
    let (_, state) = states.last().unwrap();
    assert_eq!(state.project.as_ref(), &recovered);
    assert_eq!(state.flags, flags);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 142.0);
}

#[test]
fn growth_retries_at_the_same_revision_and_replays_with_one_undo() {
    let mut app = recording();
    let original = app.project().clone();
    app.apply(launch(&app)).unwrap();
    app.advance(4);
    app.apply(Action::KeepOverride { lane: None }).unwrap();
    app.advance(1);
    let kept = app.revision();
    let count = app.current_take().unwrap().events.len();
    reject_window(&mut app, |app| app.grow_active_keeps().map(drop));
    app.advance(16);
    assert_eq!(app.revision(), kept + 1);
    let take = app.current_take().unwrap();
    assert_eq!(take.events.len(), count + 1);
    assert!(matches!(
        take.events.last().unwrap().change,
        TakeChange::Edits { .. }
    ));
    assert_eq!(
        take.states().unwrap().last().unwrap().1.project.as_ref(),
        app.project()
    );
    assert_eq!(app.live().heard(), app.project());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn rejected_flag_and_history_writes_leave_pending_changes_untouched() {
    let mut app = recording();
    app.apply(Action::SetTempo { bpm: 144.0 }).unwrap();
    reject_window(&mut app, |app| {
        app.apply(Action::SetRackMuted {
            rack: RackRef::Master,
            muted: true,
        })
        .map(drop)
    });
    reject_window(&mut app, |app| app.apply(Action::Undo).map(drop));
    app.apply(Action::Undo).unwrap();
    assert_ne!(app.project().bpm.as_f64(), 144.0);
    reject_window(&mut app, |app| app.apply(Action::Redo).map(drop));
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.project().bpm.as_f64(), 144.0);
}

#[test]
fn arming_mid_ride_replays_the_initial_value_and_release() {
    let mut app = App::new_in_memory(Project::demo(), "held.json".into()).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::LiveValue {
        target: GAIN,
        value: Some(0.4),
    })
    .unwrap();
    app.advance(6);
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.advance(3);
    app.apply(Action::ReleaseLiveValues).unwrap();
    app.advance(3);
    app.apply(Action::Stop).unwrap();
    let take = app.current_take().unwrap();
    let states = take.states().unwrap();
    assert_eq!(take.events.len(), 2);
    assert_eq!(take.events[0].at, take.header.start_step);
    assert_eq!(states[1].1.live_values, [(GAIN, 0.4)]);
    assert!(states.last().unwrap().1.live_values.is_empty());
}

#[test]
fn stop_preserves_authored_changes_that_have_not_sounded_yet() {
    let mut project = Project::demo();
    project.timing.edits = EditTiming::Launch;
    project.timing.launch = Boundary::Bar;
    let mut app = App::new_in_memory(project.clone(), "queued.json".into()).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(8);
    app.commit_edit(Edit::RenameProject {
        title: "Upcoming".into(),
    })
    .unwrap();
    assert_ne!(app.live().heard().title, app.project().title);
    app.apply(Action::Stop).unwrap();
    assert_eq!(app.live().heard(), app.project());
    assert!(app.live().pending().is_empty());
    assert!(app.current_take().unwrap().events.is_empty());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &project);
}

#[test]
fn mixing_and_undo_leave_the_sounding_phrase_and_queued_bar_intact() {
    let mut app = recording_at(Boundary::Bar, EditTiming::Launch);
    app.apply(launch(&app)).unwrap();
    app.advance(4);
    let original = app.project().clone();
    let lead = original.lanes[0].id;
    let bass = original.lanes[1].id;
    let drums = original.lanes[2].id;
    let rack = RackRef::Rack(original.lanes[0].rack);
    app.commit_edit(Edit::SetNote {
        node: original.lanes[0].placements[0].node,
        step: 0,
        events: Vec::new(),
    })
    .unwrap();
    app.apply(Action::Release {
        lane: lead,
        at: None,
    })
    .unwrap();
    app.apply(Action::Launch {
        lane: bass,
        entry: original.lanes[1].launch[0],
        at: None,
    })
    .unwrap();
    app.apply(Action::SetLaneMuted {
        lane: drums,
        muted: true,
    })
    .unwrap();
    app.apply(Action::JumpSection {
        section: original.sections[1].id,
        at: Some(Boundary::Bar),
    })
    .unwrap();
    let pending = app.live_state().pending;
    assert_eq!(pending.len(), 5);
    assert!(pending.iter().all(|p| p.at == 16));
    let mix = || Action::Transaction {
        edits: vec![
            Edit::SetParam {
                address: ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                },
                value: 0.42,
            },
            Edit::SetParam {
                address: ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Pan,
                },
                value: -0.3,
            },
        ],
    };
    reject_window(&mut app, |app| app.apply(mix()).map(drop));
    app.apply(mix()).unwrap();
    assert_eq!(app.audio_project().rack_ref(rack).unwrap().out.gain, 0.42);
    assert_eq!(app.live().heard().master.out.pan, -0.3);
    assert_eq!(app.live_state().pending, pending);
    app.advance(1);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.live().heard(), &original);
    assert_ne!(app.project().nodes, original.nodes);
    assert_eq!(app.live_state().pending, pending);
    app.advance(1);
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.live_state().pending, pending);
    assert_eq!(app.live().heard().nodes, original.nodes);
    assert_eq!(app.live().heard().rack_out(rack).unwrap().gain, 0.42);
    assert_eq!(app.live().active()[0].lane, lead);
    assert!(!app.live().heard_flags().lane_muted(drums));
    assert_eq!(app.live().pending_timeline().unwrap().1.from, 16);
    let take = app.current_take().unwrap();
    assert_eq!(
        take.events.iter().map(|e| e.at).collect::<Vec<_>>(),
        [0, 4, 5, 6]
    );
    assert_eq!(
        take.states().unwrap().last().unwrap().1.project.as_ref(),
        app.live().heard()
    );

    app.advance(11);
    assert!(app.live().pending().is_empty());
    assert_eq!(app.live().heard(), app.project());
    assert_eq!(app.live().active()[0].lane, bass);
    assert_eq!(app.live().active()[0].anchor, 16);
    assert!(app.live().heard_flags().lane_muted(drums));
    assert_eq!(app.live().heard_segment().from, 16);
    let take = app.current_take().unwrap();
    assert_eq!(take.events.len(), 9);
    assert!(take.events[4..].iter().all(|event| event.at == 16));
    let states = take.states().unwrap();
    let (_, replay) = states.last().unwrap();
    assert_eq!(replay.project.as_ref(), app.project());
    assert_eq!(replay.active, app.live().active());
    assert_eq!(&replay.flags, app.live().heard_flags());
    assert_eq!(replay.timeline, Some(app.live().heard_segment()));
}

#[test]
fn a_ride_on_a_queued_lane_survives_a_fader_move_in_playback_and_replay() {
    use cadence_core::material::{Lane, Placement};
    use cadence_core::params::VoiceSlotParam;
    let mut project = Project::demo();
    project.timing.edits = EditTiming::Launch;
    let lead = &project.lanes[0];
    let node = lead.placements[0].node;
    let mut lane = Lane::new(project.max_id() + 1, "Response", lead.rack);
    let id = lane.id;
    let mut unplaced = project.node(node).unwrap().clone();
    unplaced.id = id + 1;
    unplaced.name = None;
    lane.placements
        .push(Placement::new(id + 2, unplaced.id, 16, 32));
    project.nodes.push(unplaced);
    let mut app = App::new_in_memory(project, "response.json".into()).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(4);
    app.commit_edit(Edit::PutLane { lane }).unwrap();
    let target = ParamRef::Lane {
        lane: id,
        slot: VoiceSlotParam::Transpose,
    };
    app.apply(Action::LiveValue {
        target,
        value: Some(0.6),
    })
    .unwrap();
    app.advance(1);
    app.commit_edit(Edit::SetParam {
        address: GAIN,
        value: 0.44,
    })
    .unwrap();
    assert!(app.live().heard().lane(id).is_none());
    assert_eq!(app.live().pending()[0].at, 16);
    app.advance(16);
    let take = app.current_take().unwrap();
    let states = take.states().unwrap();
    assert_eq!(
        states.last().unwrap().1.live_values,
        app.live().live_values()
    );
    let replay = take.compile(0).unwrap();
    let pitches = |score: &cadence_core::score::ScoreWindow| {
        (16..21)
            .flat_map(|step| score.step_events(step))
            .filter(|ev| ev.lane_id == Some(id))
            .map(|ev| ev.midi)
            .collect::<Vec<_>>()
    };
    let live = pitches(app.audio_project());
    assert!(!live.is_empty());
    assert_eq!(pitches(&replay.last().unwrap().1), live);
}

#[test]
fn queued_redundant_fader_write_cannot_restore_an_old_mix_in_the_take() {
    let mut app = recording_at(Boundary::Bar, EditTiming::Launch);
    app.advance(4);
    let gain = |value| Edit::SetParam {
        address: GAIN,
        value,
    };
    let old = app.project().master.out.gain;
    app.apply(Action::Transaction {
        edits: vec![
            gain(old),
            Edit::RenameProject {
                title: "Next bar".into(),
            },
        ],
    })
    .unwrap();
    app.commit_edit(Edit::SetNote {
        node: app.project().lanes[0].placements[0].node,
        step: 1,
        events: Vec::new(),
    })
    .unwrap();
    app.commit_edit(gain(0.6)).unwrap();
    assert_eq!(app.live().pending().len(), 2);
    assert_eq!(app.live().heard().master.out.gain, 0.6);
    assert_ne!(app.live().heard().title, app.project().title);
    app.advance(13);
    let take = app.current_take().unwrap();
    assert_eq!(
        take.events.iter().map(|e| e.at).collect::<Vec<_>>(),
        [4, 16, 16]
    );
    assert_eq!(app.live().heard(), app.project());
    assert_eq!(
        take.states().unwrap().last().unwrap().1.project.as_ref(),
        app.project()
    );
}

#[test]
fn mixed_pair_rejects_both_axes_and_coalesces_accepted_writes() {
    let mut app = recording();
    let pan = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Pan,
    };
    app.apply(Action::LiveValue {
        target: GAIN,
        value: Some(0.75),
    })
    .unwrap();
    let original = app.project().clone();
    let move_to = |app: &mut App, value| {
        app.set_param_pair_normalized_with_key(
            (GAIN, value),
            (pan, value),
            crate::document::CoalesceKey::ParamPair(GAIN, pan),
        )
    };
    reject_window(&mut app, |app| move_to(app, 0.4).map(drop));
    assert_eq!(app.live().live_value(GAIN), Some(0.75));
    move_to(&mut app, 0.4).unwrap();
    move_to(&mut app, 0.3).unwrap();
    assert_eq!(app.live().live_value(GAIN), Some(0.3));
    assert_ne!(app.project(), &original);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
    assert_eq!(app.live().live_value(GAIN), Some(0.3));
}

#[test]
fn a_strip_move_preserves_an_unplaced_phrase_playing_or_waiting_for_the_bar() {
    for boundary in [Boundary::Now, Boundary::Bar] {
        let mut song = Project::demo();
        let lane = song.lanes[0].id;
        let mut phrase = song.node(song.lanes[0].placements[0].node).unwrap().clone();
        phrase.name = None;
        let id = song.max_id() + 1;
        phrase.id = id;
        song.nodes.push(phrase);
        let mut app = App::new_in_memory(song, "live.json".into()).unwrap();
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(4);
        app.apply(Action::Launch {
            lane,
            entry: Launchable::new(id),
            at: Some(boundary),
        })
        .unwrap();
        app.advance(1);
        app.commit_edit(Edit::SetParam {
            address: GAIN,
            value: 0.44,
        })
        .unwrap();
        app.advance(12);
        assert!(app.live().heard().node(id).is_some());
        let active = app.live().lane_state(lane).unwrap();
        assert_eq!(active.entry.node, id);
        assert_eq!(
            active.anchor,
            if boundary == Boundary::Bar { 16 } else { 4 }
        );
        let states = app.current_take().unwrap().states().unwrap();
        let (_, replay) = states.last().unwrap();
        assert_eq!(replay.project.as_ref(), app.live().heard());
        assert_eq!(replay.active, app.live().active());
    }
}
