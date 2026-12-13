//! Robustness tests: input panics, wrong-deck verbs, stray modifiers, key repeat,
//! document replacement, quit rules, and strict file/take validation.
use super::common::hermetic_app;
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::workflow::SoundChoice;
use cadence_app::StudioCommand;
use cadence_app::{App, RackTab};
use cadence_core::material::{Edit, NodeBody, NodeValue, Project};
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::rack::RackTemplate;
use cadence_core::runtime::MidiMessage;
use cadence_formats::project::load_project;
use cadence_formats::take::load_take;
use std::fs;

#[test]
fn midi_messages_never_panic_including_out_of_range_program_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    // Program changes 0..=127 must never panic, even past SECTION_KEYS.len() (10)
    for program in 0..=127u8 {
        let _ = app.hardware(MidiMessage::ProgramChange {
            channel: 0,
            program,
        });
    }
    for note in 0..=127u8 {
        let _ = app.hardware(MidiMessage::NoteOn {
            channel: 0,
            note,
            velocity: 100,
        });
        let _ = app.hardware(MidiMessage::NoteOff { channel: 0, note });
    }
    for cc in 0..=127u8 {
        let _ = app.hardware(MidiMessage::Control {
            channel: 0,
            controller: cc,
            value: 64,
        });
    }
}

#[test]
fn pinned_placement_with_focused_derived_node_ignores_x() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    let placements_before: usize = app
        .document()
        .project()
        .lanes
        .iter()
        .map(|l| l.placements.len())
        .sum();
    // Open a placement and pin its Placement deck
    app.press_keys(["g", "a", "Enter", "z", "p"]).unwrap();
    // Open a derived node (Moving lead = id 4 in demo) and select its second source with `j`
    let derived = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| !n.body.sources().is_empty())
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: derived })
        .unwrap();
    app.press_keys(["j"]).unwrap();
    // Pressing `x` on the derived node must NOT delete the pinned Placement
    app.press_keys(["x"]).unwrap();
    let placements_after: usize = app
        .document()
        .project()
        .lanes
        .iter()
        .map(|l| l.placements.len())
        .sum();
    assert_eq!(placements_before, placements_after);
}

#[test]
fn unhandled_alt_and_ctrl_chords_do_nothing_and_repeat_is_guarded() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    let before = app.document().project().clone();
    // Stray Alt-z does not open Layout Pie (`z`); Ctrl-x on Arrange with selected placement cuts (so test an unbound chord like Ctrl+l)
    app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT))
        .unwrap();
    assert!(!app.editor().is_window_prefix());
    app.key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(app.document().project(), &before);

    // Repeat on `\`, `?`, `a`, `P` does nothing
    for ch in ['\\', '?', 'a', 'P'] {
        let out = app
            .key(KeyEvent::new_with_kind(
                KeyCode::Char(ch),
                KeyModifiers::NONE,
                KeyEventKind::Repeat,
            ))
            .unwrap();
        assert!(!out.changed && !out.quit);
        assert!(!app.editor().show_help());
    }
}

#[test]
fn quit_rules_bare_q_ignored_ctrl_c_cancels_or_prompts_and_help_returns_to_jam() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));

    // Bare `q` does not quit (opens Target Pie, Esc closes)
    let out = app
        .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE))
        .unwrap();
    assert!(!out.quit);
    app.press_keys(["Esc"]).unwrap();

    // Help from Jam returns to Jam, and `qq` never quits
    app.press_keys(["Ctrl+j", "?", "Esc"]).unwrap();
    assert!(app.bindings().jamming());
    for _ in 0..2 {
        if let Ok(out) = app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)) {
            assert!(!out.quit);
        }
    }
    assert!(app.bindings().jamming());

    // Ctrl-c cancels Jam back to Normal without quitting
    let out = app
        .key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(!out.quit);
    assert!(!app.bindings().jamming());
    assert!(!app.bindings().confirming());

    // Ctrl-c in Studio is CUA Copy (never quits); Ctrl-q on dirty doc asks before quitting, where only y, Enter and Esc work
    let out = app
        .key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(!out.quit && !app.bindings().confirming());
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 138.0 })
        .unwrap();
    let out = app
        .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(!out.quit);
    assert!(app.bindings().confirming());
    // `q` and `s` are ignored in Confirm
    let out = app
        .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE))
        .unwrap();
    assert!(!out.quit && app.bindings().confirming());
    // Esc cancels, then Undo returns to clean doc
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
        .unwrap();
    assert!(!app.bindings().confirming());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(!app.document().dirty());

    // `request_quit` on clean doc quits directly; on dirty doc prompts, `y` confirms
    let out = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    assert!(out.quit);

    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    assert!(app.document().dirty());
    let out = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    assert!(!out.quit && app.bindings().confirming());
    let out = app
        .key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE))
        .unwrap();
    assert!(out.quit);
}

#[test]
fn document_replacement_resets_performance_tracks_save_path_and_seals_take_on_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.json");
    let second = dir.path().join("second.json");
    let session_takes = dir.path().join("session-takes");

    let mut p1 = Project::demo();
    p1.title = cadence_core::domain::SongName::parse("First Song").unwrap();
    let mut p2 = Project::demo();
    p2.title = cadence_core::domain::SongName::parse("Second Song").unwrap();

    let mut app1 = hermetic_app(p1.clone(), first.clone());
    app1.session(cadence_app::SessionOp::Save {
        path: (first).to_owned(),
    })
    .unwrap();
    let mut app2 = hermetic_app(p2.clone(), second.clone());
    app2.session(cadence_app::SessionOp::Save {
        path: (second).to_owned(),
    })
    .unwrap();

    // Open while performing silences the old song and seals the active take
    let mut app = hermetic_app(p1, first.clone());
    app.attach_session(session_takes, None).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let open_take_path = app.playback().takes().active_path().unwrap().to_path_buf();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();

    let out = app
        .session(cadence_app::SessionOp::Open {
            path: second.clone(),
        })
        .unwrap();
    assert!(!app.playback().playing());
    assert!(!app.playback().performance().overriding());
    assert!(out.project_boundary);
    assert_eq!(app.document().save_path(), &second);
    // Take was sealed cleanly on Open
    assert!(load_take(&open_take_path).is_ok());

    // Undo across Open restores first file's save path so saving writes to `first`
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().save_path(), &first);
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 144.0 })
        .unwrap();
    let restored_path = app.document().save_path().clone();
    app.session(cadence_app::SessionOp::Save {
        path: restored_path,
    })
    .unwrap();
    assert_eq!(load_project(&first).unwrap().bpm.as_f64(), 144.0);
    assert_eq!(load_project(&second).unwrap().bpm.as_f64(), 136.0);

    // `Action::New` starts untitled with a fresh default path (never overwriting `first`)
    app.session(cadence_app::SessionOp::New { title: None })
        .unwrap();
    assert!(app.document().is_untitled());
    assert_ne!(app.document().save_path(), &first);

    // Quitting mid-take via shutdown() leaves a loadable take on disk
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let shutdown_take = app.playback().takes().active_path().unwrap().to_path_buf();
    app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
    let out = app.shutdown();
    assert!(!app.playback().playing());
    assert!(out.audition.as_ref().is_some_and(|a| a.is_stop()));
    assert!(load_take(&shutdown_take).is_ok());
}

#[test]
fn armed_take_writes_minimal_undo_deltas_seals_at_stopping_end_and_recovers() {
    use cadence_core::music::EndRule;
    use cadence_core::take::TakeChange;

    let dir = tempfile::tempdir().unwrap();
    let session_takes = dir.path().join("takes");
    let mut project = Project::demo();
    project.bars = cadence_core::domain::BarCount::new(2).unwrap();
    project.end = EndRule::Stop;
    for lane in &mut project.lanes {
        lane.placements.retain(|p| p.start_step < 32);
        for p in &mut lane.placements {
            p.length_steps = p.length_steps.min((32 - p.start_step) as u32);
        }
    }
    project.sections.clear();
    project.instances.clear();

    let mut app = hermetic_app(project, dir.path().join("stop.json"));
    app.attach_session(session_takes, None).unwrap();
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let take_path = app.playback().takes().active_path().unwrap().to_path_buf();

    // Edit tempo and undo mid-take: journal must store compact Edits, never Replace!
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    // Advance past the 2-bar stopping end (32 steps): transport stops and seals the take!
    app.live(cadence_app::LiveOp::Advance { steps: 32 })
        .unwrap();
    assert!(!app.playback().playing());
    assert!(
        app.playback().takes().recording().is_none(),
        "stopping end must auto-seal the take"
    );
    let take = load_take(&take_path).unwrap();
    assert_eq!(take.end_step, 32);
    assert!(
        take.events
            .iter()
            .all(|e| !matches!(e.change, TakeChange::Replace { .. })),
        "undo must emit minimal Edits, never full-project Replace: {:?}",
        take.events
    );
    assert!(
        take.events
            .iter()
            .any(|e| matches!(e.change, TakeChange::Edits { .. })),
        "undo delta must be recorded as TakeChange::Edits"
    );

    // Crash-recovery restore marks dirty without touching disk and is undoable back to disk.
    let mut recovered = app.document().project().clone();
    recovered.bpm = cadence_core::domain::Bpm::new(152.0).unwrap();
    app.session(cadence_app::SessionOp::Recover {
        checkpoint: app.document().save_path().clone(),
        project: Box::new(recovered),
        flags: app.document().flags().clone(),
    })
    .unwrap();
    assert!(app.document().dirty());
    assert_eq!(app.document().project().bpm.as_f64(), 152.0);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 136.0);
}

#[test]
fn bad_projects_and_takes_are_rejected_without_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let bad_proj = dir.path().join("bad.json");
    for payload in ["", "{", "{\"version\":5}", "null", "\u{0}\u{1}\u{2}"] {
        fs::write(&bad_proj, payload).unwrap();
        assert!(load_project(&bad_proj).is_err());
    }

    // Valid take with trailing garbage after end record must be rejected
    let valid_take = dir.path().join("take.jsonl");
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.session(cadence_app::SessionOp::SaveTake {
        path: Some(valid_take.clone()),
    })
    .unwrap();
    assert!(load_take(&valid_take).is_ok());

    let mut content = fs::read_to_string(&valid_take).unwrap();
    content.push_str("{\"at\":32,\"label\":\"trailing\",\"change\":{\"op\":\"release_all\"}}\n");
    fs::write(&valid_take, content).unwrap();
    assert!(
        load_take(&valid_take).is_err(),
        "trailing line after end record must be rejected"
    );

    // Out-of-range normalized value edits are rejected cleanly without panicking.
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    let val_node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                NodeBody::Values {
                    unit: cadence_core::material::ValueUnit::Normalized,
                    ..
                }
            )
        })
        .unwrap()
        .id;
    assert!(app
        .author(cadence_app::MaterialEdit::Edit {
            edit: Edit::SetValue {
                node: val_node,
                step: 0,
                value: Some(1.5),
            },
        })
        .is_err());
    assert!(app
        .author(cadence_app::MaterialEdit::Edit {
            edit: Edit::SetValue {
                node: val_node,
                step: 0,
                value: Some(-0.2),
            },
        })
        .is_err());
    assert!(app.document().project().validate().is_ok());
}

#[test]
fn pointer_normalized_value_point_drags_clamp_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    let val_node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                NodeBody::Values {
                    unit: cadence_core::material::ValueUnit::Normalized,
                    ..
                }
            )
        })
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: val_node })
        .unwrap();
    let initial = match app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .value_at(0)
        .unwrap()
    {
        NodeValue::Value(v) => v,
        other => panic!("expected Value, got {other:?}"),
    };
    app.pointer_drag(cadence_app::pointer::DragOp::SetValuePoint {
        index: 0,
        value: 1.85,
    })
    .unwrap();
    let high = match app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .value_at(0)
        .unwrap()
    {
        NodeValue::Value(v) => v,
        other => panic!("expected Value, got {other:?}"),
    };
    assert!(
        high > initial,
        "pointer drag must raise value above initial {initial}, got {high}"
    );
    assert!(
        (high - 1.0).abs() < 1e-6,
        "normalized value drag must clamp cleanly at 1.0, got {high}"
    );
    app.pointer_drag(cadence_app::pointer::DragOp::SetValuePoint {
        index: 0,
        value: -0.75,
    })
    .unwrap();
    let low = match app
        .editor()
        .workspace()
        .material_context(app.document().project())
        .value_at(0)
        .unwrap()
    {
        NodeValue::Value(v) => v,
        other => panic!("expected Value, got {other:?}"),
    };
    assert!(
        low.abs() < 1e-6,
        "normalized value drag must clamp cleanly at 0.0, got {low}"
    );
    assert!(app.document().project().validate().is_ok());
}

#[test]
fn sampler_envelope_range_is_unified_and_held_nudges_coalesce_to_one_undo() {
    use cadence_core::{
        params::{apply_rack_modulation, InstrumentParam},
        rack::{ModuleKind, ModuleParam, RackPatch},
    };

    // Unified Rack Env range: Attack 0.1..=10000 ms, Decay/Release 1..=20000 ms
    let mut rack = RackPatch::default_sampler();
    let attack_p = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Attack,
    };
    let decay_p = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Decay,
    };
    let release_p = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Release,
    };
    apply_rack_modulation(&mut rack, attack_p, 1.0, 1000);
    apply_rack_modulation(&mut rack, decay_p, 1.0, 1000);
    apply_rack_modulation(&mut rack, release_p, 1.0, 1000);
    let ModuleKind::Env(env) = rack.first_zone().module(4).unwrap().kind else {
        panic!("expected Amp Env")
    };
    assert!((env.attack_ms - 10_000.0).abs() < 1e-2);
    assert!((env.decay_ms - 20_000.0).abs() < 1e-2);
    assert!((env.release_ms - 20_000.0).abs() < 1e-2);
    assert!(rack.validate().is_ok());
    assert!((rack.read_param_normalized(attack_p, 1000).unwrap() - 1.0).abs() < 1e-5);
    assert!((rack.read_param_normalized(decay_p, 1000).unwrap() - 1.0).abs() < 1e-5);
    assert!((rack.read_param_normalized(release_p, 1000).unwrap() - 1.0).abs() < 1e-5);

    // Coalesced pointer parameter drag updates collapse into ONE undo step
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let initial_patch = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .clone();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    let cutoff_param = InstrumentParam::parse_for_rack("cutoff", &initial_patch, false).unwrap();
    let cutoff_addr = cadence_core::params::ParamRef::from_voice(rack_id, cutoff_param);
    let base_norm = app.parameters().read_param_normalized(cutoff_addr).unwrap();
    app.begin_drag();
    for step in 1..=6 {
        app.pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
            address: cutoff_addr,
            norm: (base_norm + step as f32 * 0.05).min(1.0),
        })
        .unwrap();
    }
    app.end_drag();
    let before_cutoff = initial_patch.read_param_native(cutoff_param).unwrap();
    let after_cutoff = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .read_param_native(cutoff_param)
        .unwrap();
    assert!(after_cutoff > before_cutoff * 1.4);
    // One single undo restores exact pre-drag cutoff
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project().voice_patch(rack_id).unwrap(),
        &initial_patch
    );
}

#[test]
fn keys_in_graph_take_midi_and_macros_never_leak_into_arrange_pattern_or_mixer() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));
    let total_placements = |app: &App| -> usize {
        app.document()
            .project()
            .lanes
            .iter()
            .map(|l| l.placements.len())
            .sum()
    };

    app.press_keys(["1"]).unwrap();
    assert!(app.editor().workspace().selection().placement().is_some());
    let initial_placements = total_placements(&app);
    let initial_rev = app.document().revision();
    let initial_flags = app.document().flags().clone();

    // 1. Signal Graph (`g e 2`): unhandled keys must not delete an Arrange placement.
    app.press_keys(["g", "e", "2"]).unwrap();
    assert!(app.editor().graph_focused());
    app.press_keys([cadence_app::KeyStep::text("xHL[]'m")])
        .unwrap();
    assert_eq!(
        total_placements(&app),
        initial_placements,
        "`x` in Signal Graph must not delete an Arrange placement"
    );
    assert_eq!(app.document().revision(), initial_rev);
    assert_eq!(app.document().flags(), &initial_flags);

    // 2. Take Deck (`g e 3`): `x` clears marks only, never Arrange placements.
    app.press_keys(["g", "e", "3"]).unwrap();
    assert!(app.editor().take_focused());
    app.press_keys([cadence_app::KeyStep::text("xmHL")])
        .unwrap();
    assert_eq!(total_placements(&app), initial_placements);
    assert_eq!(app.document().revision(), initial_rev);
    assert_eq!(app.document().flags(), &initial_flags);

    // 3. Devices · MIDI Deck (`g e 4`): unhandled keys never mutate Arrange/Pattern/Mixer.
    app.press_keys(["g", "e", "4"]).unwrap();
    assert!(app.editor().devices_focused());
    app.press_keys([cadence_app::KeyStep::text("xmHL")])
        .unwrap();
    assert_eq!(total_placements(&app), initial_placements);
    assert_eq!(app.document().revision(), initial_rev);
    assert_eq!(app.document().flags(), &initial_flags);

    // 4. Macros Deck (`g e 1`): unhandled keys on unconfigured slot never mutate Arrange.
    app.press_keys(["g", "e", "1"]).unwrap();
    assert!(app.editor().macros_focused());
    app.press_keys([cadence_app::KeyStep::text("xm[]")])
        .unwrap();
    assert_eq!(total_placements(&app), initial_placements);
    assert_eq!(app.document().revision(), initial_rev);
    assert_eq!(app.document().flags(), &initial_flags);
}

#[test]
fn ctrl_r_redo_is_blocked_in_modal_overlays_and_repeat_nudges_coalesce() {
    use cadence_app::ControlTarget;
    use cadence_core::{params::ParamRef, rack::ModuleParam, sampler::SampleLoopMode};

    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("demo.json"));

    // 1. Ctrl-r does not fire Redo while inside Command/Palette or Help overlays.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 136.0);
    app.press_keys([cadence_app::KeyStep::text("`")]).unwrap();
    app.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(
        app.document().project().bpm.as_f64(),
        136.0,
        "Ctrl-r must not fire Redo while in Palette/Command mode"
    );
    app.press_keys(["Esc"]).unwrap();

    app.press_keys(["?"]).unwrap();
    app.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(
        app.document().project().bpm.as_f64(),
        136.0,
        "Ctrl-r must not fire Redo while in Help mode"
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Coalesced undo for Lane Transpose, Lane Dynamics, and ModuleParam::LoopMode.
    use cadence_core::params::VoiceSlotParam;
    let lane_id = app.document().project().lanes[0].id;
    let init_tr = app
        .document()
        .project()
        .lane(lane_id)
        .unwrap()
        .voice
        .transpose
        .unwrap_or(0);
    app.begin_drag();
    for _ in 0..4 {
        app.pointer_score(cadence_app::pointer::ScoreOp::NudgeLaneTranspose { lane_id, delta: 1 })
            .unwrap();
    }
    app.end_drag();
    assert_eq!(
        app.document()
            .project()
            .lane(lane_id)
            .unwrap()
            .voice
            .transpose
            .unwrap_or(0),
        init_tr + 4
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .lane(lane_id)
            .unwrap()
            .voice
            .transpose
            .unwrap_or(0),
        init_tr,
        "4 coalesced Lane Transpose drag updates must collapse into 1 undo step"
    );

    let init_dyn = app
        .document()
        .project()
        .lane(lane_id)
        .unwrap()
        .voice
        .dynamics
        .unwrap_or(1.0);
    let dyn_addr = ParamRef::Lane {
        lane: lane_id,
        slot: VoiceSlotParam::Dynamics,
    };
    app.begin_drag();
    for step in 1..=4 {
        app.pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
            address: dyn_addr,
            norm: (0.45 - step as f32 * 0.05).clamp(0.0, 1.0),
        })
        .unwrap();
    }
    app.end_drag();
    assert!(
        app.document()
            .project()
            .lane(lane_id)
            .unwrap()
            .voice
            .dynamics
            .unwrap_or(1.0)
            < init_dyn - 0.02
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.document()
            .project()
            .lane(lane_id)
            .unwrap()
            .voice
            .dynamics
            .unwrap_or(1.0)
            - init_dyn)
            .abs()
            < 1e-4
    );

    app.author(cadence_app::RackOp::CreateRack {
        name: "LoopSamp".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    let samp_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.view(cadence_app::Cursor::Panel(1)).unwrap();
    let loop_row = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Module {
                    param: ModuleParam::LoopMode,
                    ..
                })
            )
        })
        .unwrap();
    app.begin_drag();
    for _ in 0..2 {
        app.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
            row: loop_row,
            delta: 1,
        })
        .unwrap();
    }
    app.end_drag();
    let loop_mode_of = |app: &App| {
        app.document()
            .project()
            .voice_patch(samp_id)
            .unwrap()
            .sampler_modules()
            .next()
            .unwrap()
            .3
            .loop_mode
    };
    assert_eq!(loop_mode_of(&app), SampleLoopMode::PingPong);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        loop_mode_of(&app),
        SampleLoopMode::Off,
        "2 coalesced LoopMode nudges must collapse into 1 undo step"
    );
}

#[test]
fn frame_controls_report_authored_values_and_previous_frames_remain_immutable() {
    use cadence_app::layout::WorkspacePreset;
    use cadence_core::{mixer::OutParam, params::ParamRef, runtime::AudioSnapshot};
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("controls.json"));
    app.view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Mix,
    ))
    .unwrap();
    let address = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Pan,
    };
    let snapshot = AudioSnapshot::default();
    let before = app.frame_view(&snapshot, "ready");
    let original = app.parameters().read_param_normalized(address).unwrap();
    assert_eq!(before.control_norm(address), Some(original));
    app.pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
        address,
        norm: 0.875,
    })
    .unwrap();
    let after = app.frame_view(&snapshot, "ready");
    assert_eq!(after.control_norm(address), Some(0.875));
    assert_eq!(before.control_norm(address), Some(original));
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.frame_view(&snapshot, "ready").control_norm(address),
        Some(original)
    );
}
