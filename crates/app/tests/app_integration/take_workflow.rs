//! End-to-end tests for explicit take arming, take journaling, visual range
//! marking in the Take deck, discard confirmation, and in-memory take recording.
use crate::common::{hermetic_app, snap_view};
use cadence_app::view::{DeckView, OverlayView};
use cadence_app::{Action, App, DeckKind, MemoryHostIo};
use cadence_core::material::Project;
use cadence_core::store::{self, Destination};
use cadence_formats::take::load_take;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn unarmed_play_loop_mix_and_undo_redo_never_record_a_take() {
    let dir = tempfile::tempdir().unwrap();
    let takes_dir = dir.path().join("session-takes");
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    app.set_session_takes_dir(takes_dir.clone());

    assert!(
        !app.config().auto_record_takes,
        "auto_record_takes must default to false"
    );
    assert!(!app.takes().armed, "take_armed must default to false");

    // Start playback, loop, mute/unmute, edit BPM, Undo, Redo — all while unarmed.
    app.apply(Action::Play { playing: true }).unwrap();
    assert!(app.playing());
    app.apply(Action::Advance { steps: 64 }).unwrap();

    let lead_lane = app.project().lanes[0].id;
    app.apply(Action::SetLaneMuted {
        lane: lead_lane,
        muted: true,
    })
    .unwrap();
    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    app.apply(Action::Advance { steps: 32 }).unwrap();
    app.apply(Action::Undo).unwrap();
    app.apply(Action::Redo).unwrap();
    app.apply(Action::Advance { steps: 32 }).unwrap();

    assert!(
        app.take_recording().is_none(),
        "unarmed play must not open a take"
    );
    assert!(
        app.current_take().is_none(),
        "unarmed play must not create a take"
    );
    assert!(app.active_take_path().is_none());
    assert!(app.last_sealed_take_path().is_none());

    let fv = snap_view(&app);
    assert!(!fv.chrome.take_armed);
    assert_eq!(fv.chrome.take_recording, None);

    // Take deck reports clean unarmed empty state.
    app.open_deck(DeckKind::Take).unwrap();
    let fv_take = snap_view(&app);
    let take_view = fv_take
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(v) => Some(v),
            _ => None,
        })
        .expect("Take deck view");
    assert!(take_view.empty);
    assert!(!take_view.take_armed);

    // Stop playback: still zero takes recorded and zero session take files written.
    app.apply(Action::Stop).unwrap();
    assert!(app.current_take().is_none());
    assert!(
        !takes_dir.exists() || std::fs::read_dir(&takes_dir).unwrap().count() == 0,
        "unarmed session must not write session take files"
    );
}

#[test]
fn explicit_take_arming_mid_play_seal_discard_confirm_and_settings_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let takes_dir = dir.path().join("session-takes");
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    app.set_session_takes_dir(takes_dir);

    // Arm while stopped via `t r t`: TAKE ARM badge (take_armed=true, take_recording=None).
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(app.takes().armed);
    assert!(app.take_recording().is_none());
    let fv_arm = snap_view(&app);
    assert!(fv_arm.chrome.take_armed);
    assert_eq!(fv_arm.chrome.take_recording, None);

    // Disarm via `t r t`: badge disappears.
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(!app.takes().armed);

    // Start playing UNARMED, advance 1 bar, then arm mid-playback via `t r t`.
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Advance { steps: 16 }).unwrap();
    assert!(app.take_recording().is_none());
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(app.takes().armed);
    assert!(
        app.take_recording().is_some(),
        "arming while playing must immediately open a TakeJournal"
    );

    // Record live events so the take is non-empty and unsaved.
    app.apply(Action::SetTempo { bpm: 144.0 }).unwrap();
    app.apply(Action::Advance { steps: 32 }).unwrap();
    let fv_rec = snap_view(&app);
    assert!(fv_rec.chrome.take_armed);
    assert!(
        fv_rec.chrome.take_recording.is_some_and(|n| n >= 1),
        "chrome must report live take event count: {:?}",
        fv_rec.chrome.take_recording
    );

    // Disarm while playing seals the active take cleanly.
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(!app.takes().armed);
    assert!(app.take_recording().is_none());
    assert!(
        app.current_take().is_some(),
        "sealed take stays inspectable in Take deck"
    );
    assert!(app.last_sealed_take_path().is_some());
    app.apply(Action::Stop).unwrap();

    // Open Take deck and press `X` (Discard Take): must confirm for unsaved take with events!
    app.open_deck(DeckKind::Take).unwrap();
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    // Cancel with Esc preserves the take.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(app.current_take().is_some());

    // Press `X` again then `y` to confirm discard: clears take, sealed path, marks, visual anchor.
    app.press_keys(["X", "y"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(app.current_take().is_none());
    assert!(app.last_sealed_take_path().is_none());
    assert_eq!(app.takes().mark_start, None);
    assert_eq!(app.takes().mark_end, None);
    assert_eq!(app.takes().visual_anchor, None);

    let fv_empty = snap_view(&app);
    let tv = fv_empty
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert!(tv.empty);

    // Typed take arming and discard actions work identically.
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    assert!(app.takes().armed);
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Advance { steps: 16 }).unwrap();
    assert!(app.take_recording().is_some());
    app.apply(Action::DiscardTake).unwrap();
    assert!(app.current_take().is_none());
    assert!(
        !app.takes().armed,
        "discarding an active playing take disarms cleanly"
    );
    app.apply(Action::Stop).unwrap();

    // Settings (`Ctrl+,`) live toggle for `Auto-Record Takes` updates config AND `take_armed`.
    app.press_keys(["Ctrl+,"]).unwrap();
    let fv_settings = snap_view(&app);
    let auto_row = match &fv_settings.overlay {
        Some(OverlayView::Settings(sv)) => sv
            .rows
            .iter()
            .position(|r| r.label == "Auto-Record Takes")
            .expect("Auto-Record Takes row in Settings"),
        other => panic!("expected Settings overlay, got {other:?}"),
    };
    for _ in 0..auto_row {
        app.press_keys(["Down"]).unwrap();
    }
    app.press_keys(["Right"]).unwrap();
    assert_eq!(app.mode_name(), "SETTINGS");
    assert!(app.config().auto_record_takes);
    assert!(app.takes().armed);
    app.press_keys(["Left", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(!app.config().auto_record_takes);
    assert!(!app.takes().armed);
}

#[test]
fn take_deck_visual_range_marking_sweeps_locks_clears_keeps_and_has_clean_hints() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));

    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Advance { steps: 16 }).unwrap();
    let lane = &app.project().lanes[0];
    app.apply(Action::Launch {
        lane: lane.id,
        entry: lane.launch[1],
        at: Some(cadence_core::material::Boundary::Now),
    })
    .unwrap();
    app.apply(Action::SetTempo { bpm: 140.0 }).unwrap();
    app.apply(Action::Advance { steps: 80 }).unwrap(); // 6 bars total
    app.apply(Action::SetTakeArmed { armed: false }).unwrap();
    app.apply(Action::Stop).unwrap();
    app.open_deck(DeckKind::Take).unwrap();

    // Select bar 2 (0-based index 2 = B03) via PointerOp and extend mark across B03–B05 (indices 2..=4).
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 2,
        extend_mark: false,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 2,
        extend_mark: true,
    })
    .unwrap();
    assert_eq!(app.takes().mark_start, Some(2));
    assert_eq!(app.takes().mark_end, Some(2));

    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 4,
        extend_mark: true,
    })
    .unwrap();
    assert_eq!(app.takes().cursor_bar, 4);
    assert_eq!(app.takes().mark_start, Some(2));
    assert_eq!(app.takes().mark_end, Some(4));

    let fv_vis = snap_view(&app);
    let tv_vis = fv_vis
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert_eq!(tv_vis.mark_range, Some((2, 4)));

    // Sweep backward past anchor (`SelectTakeBar { bar_index: 0, extend_mark: true }`) → range 0..=2!
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 0,
        extend_mark: true,
    })
    .unwrap();
    assert_eq!(app.takes().cursor_bar, 0);
    assert_eq!(app.takes().mark_start, Some(0));
    assert_eq!(app.takes().mark_end, Some(2));

    // Esc clears range marks first without leaving Take deck!
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.takes().mark_start, None);
    assert_eq!(app.takes().mark_end, None);

    // Mark bars 0..=1 and keep (`Enter`) into arrangement.
    let rev_before = app.revision();
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 0,
        extend_mark: false,
    })
    .unwrap();
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 1,
        extend_mark: true,
    })
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(
        app.revision() > rev_before,
        "Enter must keep marked take range"
    );

    // Verify Take deck hints advertise `Enter`, `X`, and `T → R`.
    let hints = app.hints();
    let hint_keys: Vec<&str> = hints.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        hint_keys.iter().any(|k| k.contains("Enter")),
        "Take hints must advertise Enter: {hint_keys:?}"
    );
    assert!(
        hint_keys.iter().any(|k| k.contains("X")),
        "Take hints must advertise X: {hint_keys:?}"
    );
    assert!(
        hint_keys.iter().any(|k| k.contains("T")),
        "Take hints must advertise T pie: {hint_keys:?}"
    );
}

#[test]
fn take_journal_records_and_seals_purely_in_memory_host_io() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::new_with_host_io(
        Project::demo(),
        PathBuf::from("/virtual/project.json"),
        Arc::clone(&io) as Arc<dyn cadence_app::HostIo>,
    )
    .unwrap();
    app.set_session_takes_dir(PathBuf::from("/virtual/session_takes"));
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.observe_transport(16, 16, true, false);
    // Stop seals the take journal into virtual MemoryHostIo.
    app.apply(Action::Stop).unwrap();
    app.apply(Action::Stop).unwrap();
    let take_files: Vec<PathBuf> = io
        .file_paths()
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".take.jsonl"))
        .collect();
    assert_eq!(
        take_files.len(),
        1,
        "MemoryHostIo must receive sealed take JSONL in virtual memory: {take_files:?}"
    );
    let parsed_take = io.saved_take(&take_files[0]).unwrap();
    assert!(parsed_take.end_step >= 16);
}

#[test]
fn confirm_load_take_save_and_continue_saves_current_take_without_touching_project() {
    use cadence_core::mixer::{OutParam, RackRef};
    use cadence_core::params::ParamRef;

    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let project_path = PathBuf::from("/virtual/project.json");
    let mut app = App::new_with_host_io(
        Project::demo(),
        project_path.clone(),
        Arc::clone(&io) as Arc<dyn cadence_app::HostIo>,
    )
    .unwrap();

    // Create a saved target take on disk (with 1 live event at Pan = 0.25).
    let rack0 = RackRef::Rack(app.project().racks[0].id);
    let pan_addr = ParamRef::Out {
        rack: rack0,
        param: OutParam::Pan,
    };
    let target_take_path = PathBuf::from("/virtual/target.take.jsonl");
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::LiveValue {
        target: pan_addr,
        value: Some(0.25),
    })
    .unwrap();
    app.advance(8);
    app.apply(Action::Stop).unwrap();
    app.apply(Action::SaveTake {
        to: Some(Destination::unused(target_take_path.clone())),
    })
    .unwrap();
    assert!(
        !app.dirty(),
        "live values & take saves must not dirty project"
    );

    // Record a second unsaved take with a distinct live value (Pan = 0.85) while project stays clean!
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::LiveValue {
        target: pan_addr,
        value: Some(0.85),
    })
    .unwrap();
    app.advance(16);
    app.apply(Action::Stop).unwrap();
    assert!(
        !app.dirty(),
        "project must remain clean to prove LoadTake SaveAndContinue does not gate on project dirty"
    );

    // Request loading target take via file dialog -> Confirm must guard the unsaved take.
    app.apply_file_dialog_result(
        cadence_app::FileDialogRequest::OpenProject,
        target_take_path.clone(),
    )
    .unwrap();
    match snap_view(&app).overlay {
        Some(OverlayView::Confirm {
            title,
            confirm_label,
            save_label,
            ..
        }) => {
            assert_eq!(title, "UNSAVED TAKE");
            assert_eq!(confirm_label, "Discard Take & Load");
            assert_eq!(save_label, Some("Save Take & Load"));
        }
        other => panic!("expected UNSAVED TAKE Confirm overlay, got {other:?}"),
    }

    assert!(app
        .hints()
        .contains(&("Enter / S".into(), "save take & load".into())));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(
        io.read_file(&project_path).is_none(),
        "SaveAndContinue for LoadTake must never write project JSON"
    );
    let auto_saved_takes: Vec<PathBuf> = io
        .file_paths()
        .into_iter()
        .filter(|p| p.starts_with("/virtual/takes") && p.to_string_lossy().ends_with(".take.jsonl"))
        .collect();
    assert_eq!(
        auto_saved_takes.len(),
        1,
        "unsaved take must be saved into takes/: {auto_saved_takes:?}"
    );
    let saved_take = io.saved_take(&auto_saved_takes[0]).unwrap();
    assert!(
        !saved_take.events.is_empty(),
        "saved take must retain the recorded unsaved performance events"
    );
    assert_eq!(
        app.last_sealed_take_path(),
        Some(target_take_path.as_path()),
        "target take must be loaded after saving the unsaved take"
    );
    assert_eq!(app.current_take().unwrap().end_step, 8);

    // Also verify when the project is dirty & untitled, SaveAndContinue saves the take without opening Save As for project.
    app.apply(Action::New {
        title: Some("Untitled Jam".into()),
    })
    .unwrap();
    app.apply(Action::SetTempo { bpm: 135.0 }).unwrap();
    assert!(app.dirty());
    let master_pan = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Pan,
    };
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::LiveValue {
        target: master_pan,
        value: Some(0.65),
    })
    .unwrap();
    app.advance(12);
    app.apply_file_dialog_result(
        cadence_app::FileDialogRequest::OpenProject,
        target_take_path.clone(),
    )
    .unwrap();
    app.press_keys(["s"]).unwrap();
    assert_eq!(
        app.mode_name(),
        "STUDIO",
        "untitled dirty project must not hijack LoadTake SaveAndContinue into FileHub Save As"
    );
    assert!(app.dirty(), "project dirty flag must remain untouched");
    assert_eq!(app.project().bpm.as_f64(), 135.0);
    assert_eq!(
        app.last_sealed_take_path(),
        Some(target_take_path.as_path())
    );
}

#[test]
fn apply_config_preserves_initial_status_when_auto_record_takes_is_disabled() {
    let mut app = App::new_in_memory(Project::empty(), PathBuf::from("blank.json")).unwrap();
    app.set_status("Blank workspace ready");
    let cfg = cadence_core::config::UserConfig {
        auto_record_takes: false,
        ..Default::default()
    };
    app.apply_config(cfg).unwrap();
    assert_eq!(app.status(), "Blank workspace ready");
}

#[test]
fn unavailable_take_directory_keeps_arming_and_settings_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"not a directory").unwrap();
    app.set_session_takes_dir(blocked);
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    let clock = app.live_state();
    let window = app.audio_project().clone();
    let segment = app.live().heard_segment();
    assert!(app
        .apply(Action::CueSong {
            step: 8,
            play: true
        })
        .is_err());
    assert_eq!(app.live_state(), clock);
    assert_eq!(app.audio_project(), &window);
    assert_eq!(app.live().heard_segment(), segment);
    app.apply(Action::SetTakeArmed { armed: false }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(12);
    assert!(app.apply(Action::SetTakeArmed { armed: true }).is_err());
    assert!(!app.takes().armed);
    assert!(app.take_recording().is_none());

    let before = app.config().clone();
    let visible = app.monitor_visible();
    let changed = cadence_core::config::UserConfig {
        auto_record_takes: true,
        show_output_monitor: !visible,
        default_preset: 3,
        ..before.clone()
    };
    app.set_status("Before settings");
    assert!(app.apply_config(changed.clone()).is_err());
    assert_eq!(app.config(), &before);
    assert_eq!(app.monitor_visible(), visible);
    assert_eq!(app.status(), "Before settings");
    assert!(!app.config_dirty());
    assert!(!app.takes().armed);
    assert!(app.take_recording().is_none());

    app.set_session_takes_dir(dir.path().join("available"));
    app.apply_config(changed.clone()).unwrap();
    assert_eq!(app.config(), &changed);
    assert_eq!(app.monitor_visible(), !visible);
    assert!(app.takes().armed);
    assert_eq!(app.take_recording(), Some((12, 0)));
    app.apply(Action::Stop).unwrap();
}

#[test]
fn failed_take_saves_can_be_retried_after_stop_without_overwriting_the_performance() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::SetTempo { bpm: 153.0 }).unwrap();
    app.advance(32);
    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let invalid = blocked.join("take.jsonl");
    let to = Some(Destination::unused(&invalid));
    assert!(app.apply(Action::SaveTake { to }).is_err());
    app.apply(Action::SetTempo { bpm: 155.0 }).unwrap();
    app.advance(32);
    app.apply(Action::Stop).unwrap();
    let take = app.current_take().unwrap();
    assert_eq!(take.events.len(), 2);
    for _ in 0..2 {
        assert!(app
            .apply(Action::SaveTake {
                to: Some(Destination::unused(invalid.clone()))
            })
            .is_err());
        assert!(app.apply(Action::Play { playing: true }).is_err());
        assert!(!app.request_quit().quit);
        assert_eq!(app.current_take().unwrap().events.len(), 2);
    }
    app.open_deck(DeckKind::Take).unwrap();
    let recovery_required = |app: &App| {
        snap_view(app)
            .decks
            .iter()
            .any(|deck| matches!(&deck.view, DeckView::Take(view) if view.recovery_required))
    };
    assert!(recovery_required(&app));
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::OpenTakeSave)
        .unwrap();
    assert_eq!(app.mode_name(), "FILES");
    app.press_keys(["Esc"]).unwrap();
    assert!(recovery_required(&app));
    let path = dir.path().join("rescued.take.jsonl");
    app.apply(Action::SaveTake {
        to: Some(Destination::unused(path.clone())),
    })
    .unwrap();
    assert!(!recovery_required(&app));
    let saved = cadence_formats::take::load_take(&path).unwrap();
    assert_eq!(
        cadence_formats::take::write_take_jsonl(&saved).unwrap(),
        cadence_formats::take::write_take_jsonl(&take).unwrap()
    );
    app.apply(Action::Play { playing: true }).unwrap();
    assert_eq!(app.take_recording(), Some((0, 0)));
}

/// A folder that lets nothing in or out until dropped, as on a drive that has gone read-only.
#[cfg(unix)]
struct Locked<'a>(&'a std::path::Path);

#[cfg(unix)]
impl<'a> Locked<'a> {
    fn new(folder: &'a std::path::Path) -> Self {
        Self::set(folder, 0o555);
        Self(folder)
    }

    fn set(folder: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

#[cfg(unix)]
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        Self::set(self.0, 0o755);
    }
}

/// A song ready to record into a session folder that already holds as many recordings as it keeps.
#[cfg(unix)]
fn full_session(dir: &std::path::Path) -> (App, std::path::PathBuf) {
    let session = store::SessionDir::at(dir.join("session"));
    for _ in 0..store::DEFAULT_UNKEPT_TAKES {
        std::fs::write(session.next_take_path().unwrap(), b"{}\n").unwrap();
    }
    let mut app = hermetic_app(Project::demo(), dir.join("project.json"));
    app.set_session_takes_dir(session.takes_dir());
    (app, session.takes_dir())
}

fn record(app: &mut App, bpm: f64) {
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::SetTempo { bpm }).unwrap();
    app.advance(16);
}

#[cfg(unix)]
#[test]
fn a_recording_is_safe_when_old_ones_cannot_be_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, takes) = full_session(dir.path());
    let files = || std::fs::read_dir(&takes).unwrap().count();
    record(&mut app, 153.0);

    let locked = Locked::new(&takes);
    app.apply(Action::Stop).unwrap();
    assert!(app.status().starts_with("Stopped"), "{}", app.status());
    assert!(app.status().contains("1 old recording"), "{}", app.status());
    let recorded = app.last_sealed_take_path().unwrap().to_owned();
    assert_eq!(load_take(&recorded).unwrap().events.len(), 1);
    assert!(app.takes().require_saved_recovery().is_ok());

    app.apply(Action::DiscardTake).unwrap();
    assert!(app.current_take().is_none());
    let left = recorded.display().to_string();
    assert!(app.status().ends_with(&left), "{}", app.status());
    drop(locked);
    assert_eq!(files(), store::DEFAULT_UNKEPT_TAKES + 1);

    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(16);
    app.apply(Action::Stop).unwrap();
    assert_eq!(app.status(), "Stopped · song start");
    assert_eq!(files(), store::DEFAULT_UNKEPT_TAKES);
}

/// However a recording ends, the musician hears about an old one that would not go there and then,
/// and whatever ended the recording still happens.
#[cfg(unix)]
#[test]
fn every_way_to_end_a_recording_says_what_was_left_behind() {
    let other = tempfile::tempdir().unwrap();
    let saved = other.path().join("other.take.jsonl");
    {
        let mut app = hermetic_app(Project::demo(), other.path().join("song.json"));
        record(&mut app, 140.0);
        app.apply(Action::SaveTake {
            to: Some(Destination::unused(saved.clone())),
        })
        .unwrap();
    }
    type End = fn(&mut App, &std::path::Path);
    let ends: [(&str, End); 7] = [
        ("Stopped", |app, _| {
            app.apply(Action::Stop).unwrap();
        }),
        ("Take disarmed & sealed", |app, _| {
            app.apply(Action::SetTakeArmed { armed: false }).unwrap();
        }),
        ("Loaded take", |app, saved| {
            let path = saved.to_owned();
            app.apply(Action::LoadTake { path }).unwrap();
            app.press_keys(["y"]).unwrap();
        }),
        ("Settings reset", |app, _| {
            app.press_keys(["Ctrl+,", "r", "y"]).unwrap();
        }),
        ("Auto-record takes: off", |app, _| {
            app.press_keys(["Ctrl+,"]).unwrap();
            let Some(OverlayView::Settings(settings)) = snap_view(app).overlay else {
                panic!("Settings did not open");
            };
            let mut labels = settings.rows.iter().map(|row| &*row.label);
            let row = labels
                .position(|label| label == "Auto-Record Takes")
                .unwrap();
            app.press_keys(vec!["Down"; row]).unwrap();
            // On, since the setting starts off, and off again.
            app.press_keys(["Right", "Right"]).unwrap();
        }),
        ("New material workspace", |app, _| {
            app.apply(Action::New { title: None }).unwrap();
            app.press_keys(["y"]).unwrap();
        }),
        ("Landed", |app, _| {
            app.press_keys(["t"]).unwrap();
            let rule = cadence_core::music::EndRule::Stop;
            app.apply(Action::SetEndRule { rule }).unwrap();
            // The new rule takes hold at the next boundary.
            app.advance(64);
            app.advance(app.project().arrangement_steps() as u64);
            assert!(!app.playing());
            // The menu that was open closes without taking the message with it.
            app.press_keys(["Esc"]).unwrap();
        }),
    ];
    for (said, end) in ends {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, takes) = full_session(dir.path());
        record(&mut app, 153.0);
        let locked = Locked::new(&takes);
        end(&mut app, &saved);
        assert!(app.take_recording().is_none(), "{said}: still recording");
        let status = app.status().to_owned();
        assert!(status.starts_with(said), "{said}: {status}");
        assert!(status.contains("1 old recording"), "{said}: {status}");
        drop(locked);
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        assert!(!app.status().contains("old recording"), "{}", app.status());
    }
}

#[test]
fn discarding_what_is_rolling_leaves_the_take_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    app.set_session_takes_dir(dir.path().join("takes"));
    record(&mut app, 153.0);
    app.apply(Action::Stop).unwrap();
    let first = app.last_sealed_take_path().unwrap().to_owned();
    let kept = app.current_take().unwrap().end_step;

    record(&mut app, 91.0);
    app.advance(16);
    let rolling = app.active_take_path().unwrap().to_owned();
    app.apply(Action::DiscardTake).unwrap();
    assert!(!rolling.exists());
    assert!(first.exists());
    assert_eq!(app.last_sealed_take_path(), Some(first.as_path()));
    assert_eq!(app.current_take().unwrap().end_step, kept);

    app.apply(Action::DiscardTake).unwrap();
    assert!(!first.exists());
    assert!(app.current_take().is_none());
}

#[test]
fn a_question_about_the_rolling_take_never_costs_the_one_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    app.set_session_takes_dir(dir.path().join("takes"));
    app.open_deck(DeckKind::Take).unwrap();
    record(&mut app, 153.0);
    app.apply(Action::Stop).unwrap();
    let first = app.last_sealed_take_path().unwrap().to_owned();
    record(&mut app, 91.0);
    app.press_keys(["X"]).unwrap();
    assert!(app.in_confirm_mode());
    app.apply(Action::DiscardTake).unwrap();
    assert!(app.press_keys(["y"]).is_err());
    assert_eq!(app.last_sealed_take_path(), Some(first.as_path()));
    assert!(first.exists());
}

#[test]
fn discarding_a_take_you_saved_leaves_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    app.set_session_takes_dir(dir.path().join("takes"));
    record(&mut app, 153.0);
    app.apply(Action::Stop).unwrap();
    let recorded = app.last_sealed_take_path().unwrap().to_owned();
    let saved = dir.path().join("takes/night-drive.take.jsonl");
    let to = Some(Destination::unused(saved.clone()));
    app.apply(Action::SaveTake { to }).unwrap();
    app.apply(Action::DiscardTake).unwrap();
    assert!(app.current_take().is_none());
    assert!(saved.exists() && recorded.exists());
}

#[cfg(unix)]
#[test]
fn disarming_before_anything_plays_promises_no_take() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    let takes = dir.path().join("takes");
    app.set_session_takes_dir(takes.clone());
    for locked in [false, true] {
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        let empty = app.active_take_path().unwrap().display().to_string();
        let guard = locked.then(|| Locked::new(&takes));
        app.apply(Action::SetTakeArmed { armed: false }).unwrap();
        drop(guard);
        assert!(app.current_take().is_none());
        let status = app.status();
        assert!(status.starts_with("Take disarmed"), "{status}");
        assert!(!status.contains("review"), "{status}");
        assert_eq!(status.ends_with(&empty), locked, "{status}");
        app.apply(Action::Stop).unwrap();
    }
}
