//! Exercise rejected and accepted edits against the same recording session.
use crate::StudioCommand;
use crate::{Action, App, StageChoice};
use cadence_core::material::{Boundary, Launchable, Project};
use cadence_core::mixer::{LiveFlags, OutParam, RackRef};
use cadence_core::params::ParamRef;
use cadence_core::take::TakeChange;

fn recording() -> App {
    let mut project = Project::demo();
    project.timing.launch = Boundary::Now;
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
    app.set_unpolled_transport(next - 1, next, true);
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
    app.set_unpolled_transport(clock.0, clock.1, clock.2);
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
    let missing = app.project().max_id() + 1;
    for action in [
        Action::SetLaneMuted {
            lane: missing,
            muted: true,
        },
        Action::SetLaneSolo {
            lane: missing,
            solo: false,
        },
        Action::Release {
            lane: missing,
            at: None,
        },
        Action::JumpSection {
            section: missing,
            at: None,
        },
    ] {
        assert!(app.apply(action).is_err());
        assert!(app.staging().unwrap().is_empty());
    }
    app.apply(Action::SetLaneSolo { lane, solo: true }).unwrap();
    app.apply(Action::SetLaneMuted { lane, muted: true })
        .unwrap();
    app.press_key("Alt+M").unwrap();
    assert!(!app.effective_lane_muted(lane));
    assert!(app.effective_lane_solo(lane));
    app.press_key("Alt+S").unwrap();
    assert!(!app.effective_lane_solo(lane));
    assert!(app.staging().unwrap().is_empty());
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
    app.apply(crate::Action::Advance { steps: 2 }).unwrap();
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
    app.apply(crate::Action::Advance { steps: 4 }).unwrap();
    app.apply(Action::KeepOverride { lane: None }).unwrap();
    app.apply(crate::Action::Advance { steps: 1 }).unwrap();
    let kept = app.revision();
    let count = app.current_take().unwrap().events.len();
    reject_window(&mut app, |app| app.grow_active_keeps().map(drop));
    let rack = app.project().lanes[0].rack;
    app.apply(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.apply(StudioCommand::browse_presets(&app)).unwrap();
    app.press_key("Down").unwrap();
    assert!(app.has_preview_browser());
    app.apply(crate::Action::Advance { steps: 16 }).unwrap();
    assert!(!app.has_preview_browser());
    assert_eq!(app.project().voice_patch(rack), original.voice_patch(rack));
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
    app.apply(crate::Action::Advance { steps: 6 }).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(crate::Action::Advance { steps: 3 }).unwrap();
    app.apply(Action::ReleaseLiveValues).unwrap();
    app.apply(crate::Action::Advance { steps: 3 }).unwrap();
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
    use cadence_core::material::EditTiming;
    let mut project = Project::demo();
    project.timing.edits = EditTiming::Launch;
    project.timing.launch = Boundary::Bar;
    let mut app = App::new_in_memory(project.clone(), "queued.json".into()).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(crate::Action::Advance { steps: 8 }).unwrap();
    app.apply(Action::SetTitle {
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
