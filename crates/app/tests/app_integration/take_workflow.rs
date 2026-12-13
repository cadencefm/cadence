//! End-to-end tests for explicit take arming, take journaling, visual range
//! marking in the Take deck, discard confirmation, and in-memory take recording.
use crate::common::{hermetic_app, snap_view};
use cadence_app::view::{DeckView, OverlayView};
use cadence_app::FileLookup;
use cadence_app::StudioCommand;
use cadence_app::{App, DeckKind, MemoryHostIo};
use cadence_core::material::Project;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn discard_confirmation_belongs_to_the_reviewed_performance() {
    let mut app = App::new_in_memory(Project::demo(), "takes.json".into()).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 141.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.session(cadence_app::SessionOp::DiscardTake).unwrap();
    assert!(app.bindings().confirming());
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 145.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    assert!(app.press_key("y").is_err());
    assert_eq!(app.playback().current_take().unwrap().events.len(), 2);

    app.session(cadence_app::SessionOp::DiscardTake).unwrap();
    assert!(app.bindings().confirming());
    app.live(cadence_app::LiveOp::Stop).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
    assert!(app.press_key("y").is_err());
    assert_eq!(app.playback().current_take().unwrap().end_step, 8);
    assert!(app.playback().playing());
}

#[test]
fn a_take_stem_does_not_authorize_replacing_the_expanded_path() {
    let io = Arc::new(MemoryHostIo::new("/studio"));
    let mut app = App::new_with_host_io(Project::demo(), "song.json".into(), io.clone()).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    let path = std::path::Path::new("/studio/takes/lead.take.jsonl");
    io.insert_file(path, b"other recording");
    assert!(app
        .session(cadence_app::SessionOp::SaveTake {
            path: Some("lead".into())
        })
        .is_err());
    assert_eq!(io.read_file(path).unwrap(), b"other recording");
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(path.into()),
    })
    .unwrap();
    assert_eq!(io.saved_take(path).unwrap().end_step, 16);
}

#[test]
fn unarmed_play_loop_mix_and_undo_redo_never_record_a_take() {
    let dir = tempfile::tempdir().unwrap();
    let takes_dir = dir.path().join("session-takes");
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    app.attach_session(takes_dir.clone(), None).unwrap();

    assert!(
        !app.config().auto_record_takes,
        "auto_record_takes must default to false"
    );
    assert!(
        !app.playback().takes().is_armed(),
        "take_armed must default to false"
    );

    // Start playback, loop, mute/unmute, edit BPM, Undo, Redo — all while unarmed.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    assert!(app.playback().playing());
    app.live(cadence_app::LiveOp::Advance { steps: 64 })
        .unwrap();

    let lead_lane = app.document().project().lanes[0].id;
    app.live(cadence_app::LiveOp::set_lane_muted(lead_lane, true))
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 142.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 32 })
        .unwrap();
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 32 })
        .unwrap();

    assert!(
        app.playback().takes().recording().is_none(),
        "unarmed play must not open a take"
    );
    assert!(
        app.playback().current_take().is_none(),
        "unarmed play must not create a take"
    );
    assert!(app.playback().takes().active_path().is_none());
    assert!(app.playback().takes().last_sealed_path().is_none());

    let fv = snap_view(&app);
    assert!(!fv.chrome.take_armed);
    assert_eq!(fv.chrome.take_recording, None);

    // Take deck reports clean unarmed empty state.
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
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
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert!(app.playback().current_take().is_none());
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
    app.attach_session(takes_dir, None).unwrap();

    // Arm while stopped via `t r t`: TAKE ARM badge (take_armed=true, take_recording=None).
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(app.playback().takes().is_armed());
    assert!(app.playback().takes().recording().is_none());
    let fv_arm = snap_view(&app);
    assert!(fv_arm.chrome.take_armed);
    assert_eq!(fv_arm.chrome.take_recording, None);

    // Disarm via `t r t`: badge disappears.
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(!app.playback().takes().is_armed());

    // Start playing UNARMED, advance 1 bar, then arm mid-playback via `t r t`.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    assert!(app.playback().takes().recording().is_none());
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(app.playback().takes().is_armed());
    assert!(
        app.playback().takes().recording().is_some(),
        "arming while playing must immediately open a TakeJournal"
    );

    // Record live events so the take is non-empty and unsaved.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 144.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 32 })
        .unwrap();
    let fv_rec = snap_view(&app);
    assert!(fv_rec.chrome.take_armed);
    assert!(
        fv_rec.chrome.take_recording.is_some_and(|n| n >= 1),
        "chrome must report live take event count: {:?}",
        fv_rec.chrome.take_recording
    );

    // Disarm while playing seals the active take cleanly.
    app.press_keys(["t", "r", "t"]).unwrap();
    assert!(!app.playback().takes().is_armed());
    assert!(app.playback().takes().recording().is_none());
    assert!(
        app.playback().current_take().is_some(),
        "sealed take stays inspectable in Take deck"
    );
    assert!(app.playback().takes().last_sealed_path().is_some());
    app.live(cadence_app::LiveOp::Stop).unwrap();

    // Open Take deck and press `X` (Discard Take): must confirm for unsaved take with events!
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "CONFIRM");
    // Cancel with Esc preserves the take.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.playback().current_take().is_some());

    // Press `X` again then `y` to confirm discard: clears take, sealed path, marks, visual anchor.
    app.press_keys(["X", "y"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.playback().current_take().is_none());
    assert!(app.playback().takes().last_sealed_path().is_none());
    assert_eq!(app.playback().takes().mark_range(), None);
    assert!(!app.playback().takes().extending_mark());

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
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    assert!(app.playback().takes().is_armed());
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    assert!(app.playback().takes().recording().is_some());
    app.session(cadence_app::SessionOp::DiscardTake).unwrap();
    assert!(app.playback().current_take().is_none());
    assert!(
        !app.playback().takes().is_armed(),
        "discarding an active playing take disarms cleanly"
    );
    app.live(cadence_app::LiveOp::Stop).unwrap();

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
    assert_eq!(app.bindings().mode_name(), "SETTINGS");
    assert!(app.config().auto_record_takes);
    assert!(app.playback().takes().is_armed());
    app.press_keys(["Left", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(!app.config().auto_record_takes);
    assert!(!app.playback().takes().is_armed());
}

#[test]
fn take_deck_visual_range_marking_sweeps_locks_clears_keeps_and_has_clean_hints() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));

    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    let lane = &app.document().project().lanes[0];
    app.live(cadence_app::LiveOp::Launch {
        lane: lane.id,
        entry: lane.launch[1],
        at: Some(cadence_core::material::Boundary::Now),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 80 })
        .unwrap(); // 6 bars total
    app.live(cadence_app::LiveOp::set_take_armed(false))
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();

    // Select bar 2 (0-based index 2 = B03) via PointerOp and extend mark across B03–B05 (indices 2..=4).
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 2,
        modifiers: cadence_app::KeyModifiers::NONE,
    })
    .unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 2,
        modifiers: cadence_app::KeyModifiers::SHIFT,
    })
    .unwrap();
    assert_eq!(app.playback().takes().mark_range(), Some((2, 2)));

    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 4,
        modifiers: cadence_app::KeyModifiers::SHIFT,
    })
    .unwrap();
    assert_eq!(app.playback().takes().cursor_bar(), 4);
    assert_eq!(app.playback().takes().mark_range(), Some((2, 4)));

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

    // Sweep backward across the original bar and keep it anchored.
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 0,
        modifiers: cadence_app::KeyModifiers::SHIFT,
    })
    .unwrap();
    assert_eq!(app.playback().takes().cursor_bar(), 0);
    assert_eq!(app.playback().takes().mark_range(), Some((0, 2)));

    // Esc clears range marks first without leaving Take deck!
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.playback().takes().mark_range(), None);

    // Mark bars 0..=1 and keep (`Enter`) into arrangement.
    let cleared = app.status().to_owned();
    let rev_before = app.document().revision();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 0,
        modifiers: cadence_app::KeyModifiers::NONE,
    })
    .unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 1,
        modifiers: cadence_app::KeyModifiers::SHIFT,
    })
    .unwrap();
    assert_ne!(app.status(), cleared);
    assert_eq!(app.playback().takes().mark_range(), Some((0, 1)));
    app.press_keys(["Enter"]).unwrap();
    assert!(!app.playback().takes().extending_mark());
    assert_eq!(app.playback().takes().mark_range(), Some((0, 1)));
    assert!(
        app.document().revision() > rev_before,
        "Enter must keep marked take range"
    );

    // Verify Take deck hints advertise `Enter`, `X`, and `T → R`.
    let hints = app.commands().hints();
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
    app.attach_session(PathBuf::from("/virtual/session_takes"), None)
        .unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 16,
        next_step: 16,
        playing: true,
        pending: false,
        ..Default::default()
    });
    // Stop seals the take journal into virtual MemoryHostIo.
    app.live(cadence_app::LiveOp::Stop).unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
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
    let rack0 = RackRef::Rack(app.document().project().racks[0].id);
    let pan_addr = ParamRef::Out {
        rack: rack0,
        param: OutParam::Pan,
    };
    let target_take_path = PathBuf::from("/virtual/target.take.jsonl");
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: pan_addr,
        value: Some(0.25),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(target_take_path.clone()),
    })
    .unwrap();
    assert!(
        !app.document().dirty(),
        "live values & take saves must not dirty project"
    );

    // Record a second unsaved take with a distinct live value (Pan = 0.85) while project stays clean!
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: pan_addr,
        value: Some(0.85),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert!(
        !app.document().dirty(),
        "project must remain clean to prove LoadTake SaveAndContinue does not gate on project dirty"
    );

    // Request loading target take via file dialog -> Confirm must guard the unsaved take.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::LoadTake,
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(target_take_path.clone())))
        .unwrap();
    match snap_view(&app).overlay {
        Some(OverlayView::Confirm { title, buttons, .. }) => {
            assert_eq!(title, "UNSAVED TAKE");
            let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
            assert_eq!(
                labels,
                vec!["Save Take & Load", "Discard Take & Load", "Cancel"]
            );
        }
        other => panic!("expected UNSAVED TAKE Confirm overlay, got {other:?}"),
    }

    // Confirm with `s` (SaveAndContinue): saves the unsaved take to takes/, leaves project untouched, loads target take.
    app.press_keys(["s"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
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
        app.playback().takes().last_sealed_path(),
        Some(target_take_path.as_path()),
        "target take must be loaded after saving the unsaved take"
    );
    assert_eq!(app.playback().current_take().unwrap().end_step, 8);

    // Also verify when the project is dirty & untitled, SaveAndContinue saves the take without opening Save As for project.
    app.session(cadence_app::SessionOp::New {
        title: Some("Untitled Jam".into()),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 135.0 })
        .unwrap();
    assert!(app.document().dirty());
    let master_pan = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Pan,
    };
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: master_pan,
        value: Some(0.65),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 12 })
        .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::LoadTake,
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(target_take_path.clone())))
        .unwrap();
    app.press_keys(["s"]).unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "STUDIO",
        "untitled dirty project must not hijack LoadTake SaveAndContinue into FileHub Save As"
    );
    assert!(
        app.document().dirty(),
        "project dirty flag must remain untouched"
    );
    assert_eq!(app.document().project().bpm.as_f64(), 135.0);
    assert_eq!(
        app.playback().takes().last_sealed_path(),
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
    app.attach_session(blocked, None).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    let clock = app.playback().live_state();
    let window = app.playback().audio_score().clone();
    let segment = app.playback().performance().heard_segment();
    assert!(app
        .live(cadence_app::LiveOp::CueSong {
            step: 8,
            play: true
        })
        .is_err());
    assert_eq!(app.playback().live_state(), clock);
    assert_eq!(app.playback().audio_score(), &window);
    assert_eq!(app.playback().performance().heard_segment(), segment);
    app.live(cadence_app::LiveOp::set_take_armed(false))
        .unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 12 })
        .unwrap();
    assert!(app.live(cadence_app::LiveOp::set_take_armed(true)).is_err());
    assert!(!app.playback().takes().is_armed());
    assert!(app.playback().takes().recording().is_none());

    let before = app.config().clone();
    let visible = app.editor().workspace().monitor_visible();
    let changed = cadence_core::config::UserConfig {
        auto_record_takes: true,
        show_output_monitor: !visible,
        default_preset: 3,
        ..before.clone()
    };
    app.set_status("Before settings");
    assert!(app.apply_config(changed.clone()).is_err());
    assert_eq!(app.config(), &before);
    assert_eq!(app.editor().workspace().monitor_visible(), visible);
    assert_eq!(app.status(), "Before settings");
    assert!(!app.config_dirty());
    assert!(!app.playback().takes().is_armed());
    assert!(app.playback().takes().recording().is_none());

    app.attach_session(dir.path().join("available"), None)
        .unwrap();
    app.apply_config(changed.clone()).unwrap();
    assert_eq!(app.config(), &changed);
    assert_eq!(app.editor().workspace().monitor_visible(), !visible);
    assert!(app.playback().takes().is_armed());
    assert_eq!(app.playback().takes().recording(), Some((12, 0)));
    app.live(cadence_app::LiveOp::Stop).unwrap();
}

#[test]
fn failed_take_saves_can_be_retried_after_stop_without_overwriting_the_performance() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("project.json"));
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 153.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 32 })
        .unwrap();
    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let invalid = blocked.join("take.jsonl");
    assert!(app
        .session(cadence_app::SessionOp::SaveTake {
            path: Some(invalid.clone())
        })
        .is_err());
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 155.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 32 })
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    let take = app.playback().current_take().unwrap();
    assert_eq!(take.events.len(), 2);
    for _ in 0..2 {
        assert!(app
            .session(cadence_app::SessionOp::SaveTake {
                path: Some(invalid.clone())
            })
            .is_err());
        assert!(app
            .live(cadence_app::LiveOp::Play { playing: true })
            .is_err());
        assert!(!app.studio(cadence_app::StudioCommand::Quit).unwrap().quit);
        assert_eq!(app.playback().current_take().unwrap().events.len(), 2);
    }
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    let recovery_required = |app: &App| {
        snap_view(app)
            .decks
            .iter()
            .any(|deck| matches!(&deck.view, DeckView::Take(view) if view.recovery_required))
    };
    assert!(recovery_required(&app));
    app.pointer_performance(cadence_app::pointer::PerformanceOp::OpenTakeSave)
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys(["Esc"]).unwrap();
    assert!(recovery_required(&app));
    let path = dir.path().join("rescued.take.jsonl");
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(path.clone()),
    })
    .unwrap();
    assert!(!recovery_required(&app));
    let saved = cadence_formats::take::load_take(&path).unwrap();
    assert_eq!(
        cadence_formats::take::write_take_jsonl(&saved).unwrap(),
        cadence_formats::take::write_take_jsonl(&take).unwrap()
    );
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    assert_eq!(app.playback().takes().recording(), Some((0, 0)));
}

fn record_pass(app: &mut App) -> PathBuf {
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let path = app.playback().takes().active_path().unwrap().to_owned();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert_eq!(
        app.playback().takes().last_sealed_path(),
        Some(path.as_path())
    );
    assert_eq!(app.playback().current_take().unwrap().end_step, 16);
    path
}

fn shared_directory_retention(root: &std::path::Path, io: Arc<dyn cadence_app::HostIo>) {
    use cadence_core::store::{journal_directory, WriteMode, DEFAULT_UNKEPT_TAKES};

    let dir = root.join("takes");
    let new_session = || {
        let mut app =
            App::new_with_host_io(Project::demo(), root.join("song.json"), Arc::clone(&io))
                .unwrap();
        app.attach_session(dir.clone(), None).unwrap();
        app
    };
    let mut app = new_session();
    let unrelated = dir.join("take-0000000000000000-1-0000.take.jsonl");
    let managed = journal_directory(&dir);
    let foreign = managed.join("take-00000000000000000000-abc-def.take.jsonl");
    for path in [&unrelated, &foreign] {
        io.write_atomic(path, 64, b"unrelated", WriteMode::CreateNew)
            .unwrap();
    }
    let first = record_pass(&mut app);
    assert_eq!(first.parent(), Some(managed.as_path()));
    app.session(cadence_app::SessionOp::SaveTake { path: None })
        .unwrap();
    let saved = io
        .read_dir(&dir)
        .unwrap()
        .into_iter()
        .find(|entry| entry.is_file && entry.path != unrelated)
        .unwrap()
        .path;
    let expected = io.load_take(&saved, false).unwrap();
    assert_eq!(expected.end_step, 16);
    // An explicit Save As must never turn into another rolling journal.
    assert!(app
        .session(cadence_app::SessionOp::SaveTake {
            path: Some(first.clone())
        })
        .is_err());
    assert_eq!(io.load_take(&first, false).unwrap().end_step, 16);

    drop(app);
    let mut app = new_session();
    for _ in 0..=DEFAULT_UNKEPT_TAKES {
        record_pass(&mut app);
    }
    let managed_count = io
        .read_dir(&managed)
        .unwrap()
        .iter()
        .filter(|entry| entry.is_file && entry.path != foreign)
        .count();
    if let Some(warning) = app.playback().takes().cleanup_warning() {
        assert!(warning.contains("File identity unavailable"), "{warning}");
        assert!(io.is_file(&first));
    } else {
        assert_eq!(managed_count, DEFAULT_UNKEPT_TAKES);
        assert!(!io.exists(&first));
    }
    for path in [&unrelated, &foreign] {
        assert_eq!(io.read_bounded(path, 64).unwrap(), b"unrelated");
    }
    let mut reopened = new_session();
    reopened
        .session(cadence_app::SessionOp::LoadTake {
            path: saved.clone(),
        })
        .unwrap();
    assert_eq!(
        reopened.playback().current_take().unwrap().end_step,
        expected.end_step
    );
    reopened
        .session(cadence_app::SessionOp::DiscardTake)
        .unwrap();
    assert!(
        io.is_file(&saved),
        "a loaded take is never a discardable journal"
    );
}

#[test]
fn disk_retention_preserves_named_performances_across_sessions() {
    let root = tempfile::tempdir().unwrap();
    shared_directory_retention(root.path(), crate::common::test_os_host_io());
}

#[test]
fn memory_retention_preserves_named_performances_across_sessions() {
    let root = std::path::Path::new("/virtual/studio");
    shared_directory_retention(root, Arc::new(MemoryHostIo::new(root)));
}

#[test]
fn discard_removes_only_the_displayed_writer_and_protects_replacements() {
    use cadence_core::store::WriteMode;

    let root = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), root.path().join("project.json"));
    app.attach_session(root.path().join("takes"), None).unwrap();
    let prior = record_pass(&mut app);
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
    let current = app.playback().takes().active_path().unwrap().to_owned();
    app.session(cadence_app::SessionOp::DiscardTake).unwrap();
    assert!(!current.exists());
    assert!(prior.is_file());
    app.live(cadence_app::LiveOp::Stop).unwrap();
    let replaced = record_pass(&mut app);
    crate::common::test_os_host_io()
        .write_atomic(&replaced, 64, b"unrelated", WriteMode::Replace)
        .unwrap();
    app.session(cadence_app::SessionOp::DiscardTake).unwrap();
    assert_eq!(
        crate::common::test_os_host_io()
            .read_bounded(&replaced, 64)
            .unwrap(),
        b"unrelated"
    );
    assert!(app.playback().takes().cleanup_warning().is_some());
    assert!(app.status().contains("cleanup failed"), "{}", app.status());
    assert!(app.playback().takes().require_saved_recovery().is_ok());
}

#[cfg(unix)]
#[test]
fn read_only_journal_cleanup_reports_a_warning_without_losing_a_sealed_take() {
    use cadence_core::store::DEFAULT_UNKEPT_TAKES;
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), root.path().join("project.json"));
    app.attach_session(root.path().join("takes"), None).unwrap();
    for _ in 0..DEFAULT_UNKEPT_TAKES {
        record_pass(&mut app);
    }
    let automatic_cleanup = app.playback().takes().cleanup_warning().is_none();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    let journal = app.playback().takes().active_path().unwrap().to_owned();
    let dir = journal.parent().unwrap();
    let original = std::fs::metadata(dir).unwrap().permissions();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Privileged CI users may still have permission to unlink files.
    let read_only = std::fs::File::create_new(dir.join("permission-probe")).is_err();
    let stopped = app.live(cadence_app::LiveOp::Stop);
    std::fs::set_permissions(dir, original).unwrap();
    stopped.unwrap();
    assert!(!app.playback().playing());
    assert_eq!(
        app.playback().takes().last_sealed_path(),
        Some(journal.as_path())
    );
    assert_eq!(
        crate::common::test_os_host_io()
            .load_take(&journal, false)
            .unwrap()
            .end_step,
        16
    );
    assert!(app.playback().takes().require_saved_recovery().is_ok());
    if read_only {
        assert!(app.status().contains("cleanup failed"), "{}", app.status());
        assert!(snap_view(&app).chrome.status_alert);
    }
    let copy = root.path().join("retained.take.jsonl");
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(copy.clone()),
    })
    .unwrap();
    assert_eq!(
        crate::common::test_os_host_io()
            .load_take(&copy, false)
            .unwrap()
            .end_step,
        16
    );
    record_pass(&mut app);
    assert_eq!(
        app.playback().takes().cleanup_warning().is_none(),
        automatic_cleanup
    );
}

#[test]
fn suggested_take_destination_cannot_overwrite_a_file_created_during_selection() {
    use cadence_core::store::WriteMode;

    let root = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), root.path().join("song.json"));
    app.attach_session(root.path().join("takes"), None).unwrap();
    record_pass(&mut app);
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::SaveTake,
    ))
    .unwrap();
    let Some(OverlayView::FileHub(hub)) = snap_view(&app).overlay else {
        panic!("Choose a destination for the take");
    };
    let path = PathBuf::from(&hub.rows[hub.cursor].value);
    crate::common::test_os_host_io()
        .write_atomic(&path, 64, b"other recording", WriteMode::CreateNew)
        .unwrap();
    assert!(app.press_keys(["Enter"]).is_err());
    assert_eq!(
        crate::common::test_os_host_io()
            .read_bounded(&path, 64)
            .unwrap(),
        b"other recording"
    );
    assert!(app.playback().takes().require_saved_recovery().is_err());
    assert_eq!(app.playback().current_take().unwrap().end_step, 16);
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys(["Esc"]).unwrap();
    app.session(cadence_app::SessionOp::SaveTake { path: None })
        .unwrap();
    assert!(app.playback().takes().require_saved_recovery().is_ok());
    assert_eq!(
        crate::common::test_os_host_io()
            .read_bounded(&path, 64)
            .unwrap(),
        b"other recording"
    );
    // The native Save As dialog can grant replacement authority.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::SaveTake,
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(path.clone()))).unwrap();
    assert_eq!(
        crate::common::test_os_host_io()
            .load_take(&path, false)
            .unwrap()
            .end_step,
        16
    );
}

#[test]
fn memory_take_creation_respects_file_identity_at_publication() {
    use cadence_app::HostIo;
    use cadence_core::store::WriteMode;

    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::new_with_host_io(Project::demo(), "song.json".into(), io.clone()).unwrap();
    app.attach_session("takes".into(), None).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    let active = app.playback().takes().active_path().unwrap().to_owned();
    io.insert_file(&active, b"someone else's file");
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert!(app.playback().takes().last_sealed_path().is_none());
    assert!(app.playback().takes().require_saved_recovery().is_err());
    assert_eq!(
        io.read_bounded(&active, 64).unwrap(),
        b"someone else's file"
    );

    let take = app.playback().current_take().unwrap();
    let dest = std::path::Path::new("takes/name.take.jsonl");
    io.insert_file(dest, b"other recording");
    assert!(io.save_take(dest, &take, WriteMode::CreateNew).is_err());
    assert_eq!(io.read_bounded(dest, 64).unwrap(), b"other recording");
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(dest.into()),
    })
    .unwrap();
    assert_eq!(io.load_take(dest, false).unwrap().end_step, 16);

    let managed = record_pass(&mut app);
    io.insert_take(&managed, take);
    app.session(cadence_app::SessionOp::DiscardTake).unwrap();
    assert_eq!(io.load_take(&managed, false).unwrap().end_step, 16);
    assert!(app.playback().takes().cleanup_warning().is_some());
}
