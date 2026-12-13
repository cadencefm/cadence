//! Exercise rejected and accepted edits against the same recording session.
use crate::StudioCommand;
use crate::{App, LiveOp, ParamOp, StageChoice};
use cadence_core::material::{Boundary, Launchable, Project};
use cadence_core::mixer::{LiveFlags, OutParam, RackRef};
use cadence_core::params::ParamRef;
use cadence_core::take::TakeChange;

fn recording() -> App {
    recording_at(Boundary::Now)
}

fn recording_at(launch: Boundary) -> App {
    let mut project = Project::demo();
    project.timing.launch = launch;
    project.end = cadence_core::music::EndRule::Loop;
    let mut app = App::new_in_memory(project, "working.json".into()).unwrap();
    app.live(crate::LiveOp::set_take_armed(true)).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app
}

const GAIN: ParamRef = ParamRef::Out {
    rack: RackRef::Master,
    param: OutParam::Gain,
};

fn launch(app: &App) -> LiveOp {
    let lane = &app.document().project().lanes[0];
    LiveOp::Launch {
        lane: lane.id,
        entry: Launchable::new(lane.placements[0].node),
        at: Some(Boundary::Now),
    }
}

/// The document can compile but the transport cannot address a complete next
/// ring. Exercise the real compiler failure after candidate preparation.
fn reject_window(app: &mut App, action: impl FnOnce(&mut App) -> anyhow::Result<()>) {
    let clock = (
        app.playback().transport_step(),
        app.playback().transport_next(),
        app.playback().playing(),
    );
    let next = u64::MAX - cadence_core::material::LIVE_RING_STEPS + 2;
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: next - 1,
        next_step: next,
        playing: true,
        ..Default::default()
    });
    let before = app.playback().live_state();
    let project = app.document().project().clone();
    let heard = app.playback().performance().heard_snapshot();
    let flags = app.document().flags().clone();
    let revision = app.document().revision();
    let dirty = app.document().dirty();
    let stage = app.playback().stage().changes().map(<[_]>::to_vec);
    let arrangement = app.document().compiled().clone();
    let window = app.playback().audio_score().clone();
    let base = app.playback().performance().base;
    let error = action(app).unwrap_err();
    assert!(
        error.to_string().contains("window exceeds step range"),
        "{error:#}"
    );
    assert_eq!(app.playback().live_state(), before);
    assert_eq!(app.playback().performance().base, base);
    assert_eq!(app.playback().audio_score(), &window);
    assert_eq!(app.document().compiled(), &arrangement);
    assert_eq!(app.document().project(), &project);
    assert_eq!(app.playback().performance().heard(), heard.as_ref());
    assert_eq!(app.document().flags(), &flags);
    assert_eq!(app.document().revision(), revision);
    assert_eq!(app.document().dirty(), dirty);
    assert_eq!(app.playback().stage().changes(), stage.as_deref());
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: clock.0,
        next_step: clock.1,
        playing: clock.2,
        ..Default::default()
    });
}

#[test]
fn rejected_rides_releases_and_keep_do_not_enter_the_take_or_history() {
    let mut app = recording();
    let ride = || LiveOp::LiveValue {
        target: GAIN,
        value: Some(0.36),
    };
    reject_window(&mut app, |app| app.live(ride()).map(drop));
    app.live(ride()).unwrap();
    reject_window(&mut app, |app| {
        app.live(crate::LiveOp::ReleaseLiveValues).map(drop)
    });
    let keep = || ParamOp::KeepLiveValue {
        target: GAIN,
        flatten: false,
    };
    reject_window(&mut app, |app| app.author(keep()).map(drop));
    assert_eq!(app.playback().current_take().unwrap().events.len(), 1);
    let original = app.document().project().clone();
    app.author(keep()).unwrap();
    assert!(app.playback().performance().live_values().is_empty());
    let take = app.playback().current_take().unwrap();
    assert_eq!(take.events.len(), 3);
    let replay = take.states().unwrap();
    let (_, state) = replay.last().unwrap();
    assert_eq!(state.project.as_ref(), app.document().project());
    assert!(state.live_values.is_empty());
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &original);
}

#[test]
fn staged_flags_and_launch_survive_rejection_and_fire_once() {
    // Keep the next launch beyond the first unaddressable ring. Reporting the
    // clock there must not land the batch before the cancellation attempt.
    let mut app = recording_at(Boundary::Bars { count: 5 });
    app.live(crate::LiveOp::Stage).unwrap();
    let lane = app.document().project().lanes[1].id;
    let missing = app.document().project().max_id() + 1;
    for op in [
        LiveOp::set_lane_muted(missing, true),
        LiveOp::set_lane_solo(missing, false),
        LiveOp::Release {
            lane: missing,
            at: None,
        },
        LiveOp::JumpSection {
            section: missing,
            at: None,
        },
    ] {
        assert!(app.live(op).is_err());
        assert!(app.playback().stage().changes().unwrap().is_empty());
    }
    app.live(crate::LiveOp::set_lane_solo(lane, true)).unwrap();
    app.live(crate::LiveOp::set_lane_muted(lane, true)).unwrap();
    app.press_key("Alt+M").unwrap();
    assert!(!app.playback().stage().effective_lane_flag(
        app.document(),
        lane,
        crate::live_session::MixFlag::Mute
    ));
    assert!(app.playback().stage().effective_lane_flag(
        app.document(),
        lane,
        crate::live_session::MixFlag::Solo
    ));
    app.press_key("Alt+S").unwrap();
    assert!(!app.playback().stage().effective_lane_flag(
        app.document(),
        lane,
        crate::live_session::MixFlag::Solo
    ));
    assert!(app.playback().stage().changes().unwrap().is_empty());
    app.live(crate::LiveOp::set_lane_muted(lane, true)).unwrap();
    app.live(launch(&app)).unwrap();
    let fire = || LiveOp::FinishStaging {
        choice: StageChoice::Fire,
    };
    reject_window(&mut app, |app| app.live(fire()).map(drop));
    let next = u64::MAX - cadence_core::material::LIVE_RING_STEPS;
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: next - 1,
        next_step: next,
        playing: true,
        ..Default::default()
    });
    app.live(fire()).unwrap();
    assert!(app.playback().stage().changes().is_none());
    assert!(app.document().flags().lane_muted(lane));
    assert_eq!(app.playback().performance().pending().len(), 2);
    reject_window(&mut app, |app| {
        app.live(crate::LiveOp::CancelPending { all: true })
            .map(drop)
    });
    let at = app.playback().performance().pending()[0].at;
    app.live(crate::LiveOp::Advance {
        steps: at + 1 - next,
    })
    .unwrap();
    assert_eq!(app.playback().performance().active().len(), 1);
    assert!(app.playback().performance().heard_flags().lane_muted(lane));
    assert_eq!(app.playback().current_take().unwrap().events.len(), 2);
}

#[test]
fn rejected_recovery_preserves_redo_and_accepted_recovery_replays() {
    let mut app = recording();
    app.author(crate::ScoreEdit::SetTempo { bpm: 142.0 })
        .unwrap();
    app.author(crate::HistoryStep::Undo).unwrap();
    let mut recovered = app.document().project().clone();
    recovered.bpm = cadence_core::domain::Bpm::new(153.0).unwrap();
    let mut flags = LiveFlags::default();
    flags.set_lane_muted(recovered.lanes[0].id, true);
    reject_window(&mut app, |app| {
        app.session(crate::SessionOp::Recover {
            checkpoint: app.document().save_path().clone(),
            project: Box::new(recovered.clone()),
            flags: flags.clone(),
        })
        .map(drop)
    });
    app.author(crate::HistoryStep::Redo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
    app.session(crate::SessionOp::Recover {
        checkpoint: app.document().save_path().clone(),
        project: Box::new(recovered.clone()),
        flags: flags.clone(),
    })
    .unwrap();
    assert_eq!(app.playback().performance().heard(), &recovered);
    assert_eq!(app.playback().performance().heard_flags(), &flags);
    let states = app.playback().current_take().unwrap().states().unwrap();
    let (_, state) = states.last().unwrap();
    assert_eq!(state.project.as_ref(), &recovered);
    assert_eq!(state.flags, flags);
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
}

#[test]
fn growth_retries_at_the_same_revision_and_replays_with_one_undo() {
    let mut app = recording();
    let original = app.document().project().clone();
    app.live(launch(&app)).unwrap();
    app.live(crate::LiveOp::Advance { steps: 4 }).unwrap();
    app.author(crate::ParamOp::KeepOverride { lane: None })
        .unwrap();
    app.live(crate::LiveOp::Advance { steps: 1 }).unwrap();
    let kept = app.document().revision();
    let count = app.playback().current_take().unwrap().events.len();
    let next = u64::MAX - 256;
    let position = app.playback().transport_step();
    let resume = app.playback().transport_next();
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: next - 1,
        next_step: next,
        playing: true,
        ..Default::default()
    });
    assert!(
        app.status().contains("window exceeds step range"),
        "{}",
        app.status()
    );
    assert_eq!(app.document().revision(), kept);
    assert_eq!(app.playback().current_take().unwrap().events.len(), count);
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: position,
        next_step: resume,
        playing: true,
        ..Default::default()
    });
    let rack = app.document().project().lanes[0].rack;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.studio(crate::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    app.press_key("Down").unwrap();
    assert!(app.editor().overlays().is_preview_browser());
    app.live(crate::LiveOp::Advance { steps: 16 }).unwrap();
    assert!(
        app.editor().overlays().is_preview_browser(),
        "background kept-passage ticks must preserve an active preview browser"
    );
    assert_eq!(app.document().revision(), kept);
    assert_eq!(
        app.document().authored_project().voice_patch(rack),
        original.voice_patch(rack)
    );
    app.press_key("Esc").unwrap();
    assert!(!app.editor().overlays().is_preview_browser());
    app.live(crate::LiveOp::Advance { steps: 1 }).unwrap();
    assert_eq!(
        app.document().project().voice_patch(rack),
        original.voice_patch(rack)
    );
    assert_eq!(app.document().revision(), kept + 1);
    let take = app.playback().current_take().unwrap();
    assert_eq!(take.events.len(), count + 1);
    assert!(matches!(
        take.events.last().unwrap().change,
        TakeChange::Edits { .. }
    ));
    assert_eq!(
        take.states().unwrap().last().unwrap().1.project.as_ref(),
        app.document().project()
    );
    assert_eq!(
        app.playback().performance().heard(),
        app.document().project()
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &original);
}

#[test]
fn rejected_flag_and_history_writes_leave_pending_changes_untouched() {
    let mut app = recording();
    app.author(crate::ScoreEdit::SetTempo { bpm: 144.0 })
        .unwrap();
    reject_window(&mut app, |app| {
        app.live(crate::LiveOp::set_rack_muted(RackRef::Master, true))
            .map(drop)
    });
    reject_window(&mut app, |app| {
        app.author(crate::HistoryStep::Undo).map(drop)
    });
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_ne!(app.document().project().bpm.as_f64(), 144.0);
    reject_window(&mut app, |app| {
        app.author(crate::HistoryStep::Redo).map(drop)
    });
    app.author(crate::HistoryStep::Redo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 144.0);
}

#[test]
fn arming_mid_ride_replays_the_initial_value_and_release() {
    let mut app = App::new_in_memory(Project::demo(), "held.json".into()).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.live(crate::LiveOp::LiveValue {
        target: GAIN,
        value: Some(0.4),
    })
    .unwrap();
    app.live(crate::LiveOp::Advance { steps: 6 }).unwrap();
    app.live(crate::LiveOp::set_take_armed(true)).unwrap();
    app.live(crate::LiveOp::Advance { steps: 3 }).unwrap();
    app.live(crate::LiveOp::ReleaseLiveValues).unwrap();
    app.live(crate::LiveOp::Advance { steps: 3 }).unwrap();
    app.live(crate::LiveOp::Stop).unwrap();
    let take = app.playback().current_take().unwrap();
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
    app.live(crate::LiveOp::set_take_armed(true)).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.live(crate::LiveOp::Advance { steps: 8 }).unwrap();
    app.author(crate::ScoreEdit::SetTitle {
        title: "Upcoming".into(),
    })
    .unwrap();
    assert_ne!(
        app.playback().performance().heard().title,
        app.document().project().title
    );
    app.live(crate::LiveOp::Stop).unwrap();
    assert_eq!(
        app.playback().performance().heard(),
        app.document().project()
    );
    assert!(app.playback().performance().pending().is_empty());
    assert!(app.playback().current_take().unwrap().events.is_empty());
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &project);
}

#[test]
fn mixed_pair_rejects_both_axes_and_coalesces_accepted_writes() {
    let mut app = recording();
    let pan = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Pan,
    };
    app.live(crate::LiveOp::LiveValue {
        target: GAIN,
        value: Some(0.75),
    })
    .unwrap();
    let original = app.document().project().clone();
    let move_to =
        |app: &mut App, value| app.author(crate::HandGesture::Pair((GAIN, value), (pan, value)));
    reject_window(&mut app, |app| move_to(app, 0.4).map(drop));
    assert_eq!(app.playback().performance().live_value(GAIN), Some(0.75));
    app.begin_drag();
    move_to(&mut app, 0.4).unwrap();
    move_to(&mut app, 0.3).unwrap();
    app.end_drag();
    assert_eq!(app.playback().performance().live_value(GAIN), Some(0.3));
    assert_ne!(app.document().project(), &original);
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &original);
    assert_eq!(app.playback().performance().live_value(GAIN), Some(0.3));
}
