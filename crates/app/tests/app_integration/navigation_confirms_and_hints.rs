//! Integration tests covering Arrange placement duplication (`d`), unified edge/page
//! navigation across decks and overlays, destructive confirmation guards, overlay `Space`
//! transport, Placement & Song Properties exact `ValueInput`, GrooveBrowser `s` save,
//! contextual hints, Picker bounds, inline Draft `/` search, and MIDI repeat guards.
use super::common::demo_app;
use cadence_app::drafts::{
    Draft, DraftField, DraftOutcome, WorkflowContext, WorkflowDraft, WorkflowKind, WorkflowOutcome,
};
use cadence_app::pointer::{ViewportOp, ViewportTarget};
use cadence_app::view::OverlayView;
use cadence_app::StudioCommand;
use cadence_app::{
    Action, App, DeckKind, Detail, FileHubTab, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    MemoryHostIo, RackTab,
};
use cadence_core::material::{Edit, NodeBody, Project};
use cadence_core::mixer::{EffectKind, EffectParam, OutParam, RackRef};
use cadence_core::music::{NoteEvent, StepChange};
use cadence_core::params::ParamRef;
use cadence_core::presets::PresetCatalog;
use cadence_core::runtime::AudioSnapshot;
use std::path::PathBuf;
use std::sync::Arc;

fn memory_app(project: Project) -> (App, Arc<MemoryHostIo>) {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let app = App::new_with_host_io(
        project,
        PathBuf::from("/virtual/project.json"),
        Arc::clone(&io) as Arc<dyn cadence_app::HostIo>,
    )
    .unwrap();
    (app, io)
}

#[test]
fn arrange_d_duplicates_placement_preserving_exceptions_extending_bars_and_empty_bar_status() {
    let mut app = demo_app();
    app.press_keys(["1"]).unwrap();

    // Add a local exception onto lane 0's last placement (free space right after its end bar)
    // so we prove exceptions are preserved and bars auto-extend cleanly!
    let lane0_id = app.project().lanes[0].id;
    let orig = app.project().lanes[0].placements.last().unwrap().clone();
    let mut with_exc = orig.clone();
    with_exc
        .exceptions
        .push(StepChange::events(0, vec![NoteEvent::degree(0, 1)]));
    app.apply(Action::Edit {
        edit: Edit::PutPlacement {
            lane: lane0_id,
            placement: with_exc.clone(),
        },
    })
    .unwrap();

    // Focus the trailing placement in Arrange and press `d`.
    app.apply(cadence_app::Cursor::Score(
        Some(lane0_id),
        with_exc.start_step as u32,
    ));

    let count_before = app.lane(lane0_id).unwrap().placements.len();
    let bars_before = app.project().bars.get();
    app.press_keys(["d"]).unwrap();

    let placements = &app.lane(lane0_id).unwrap().placements;
    assert_eq!(placements.len(), count_before + 1);
    let dup = placements.last().expect("duplicated placement");
    assert_ne!(dup.id, with_exc.id);
    assert_eq!(dup.node, with_exc.node);
    assert_eq!(
        dup.start_step,
        with_exc.start_step + with_exc.length_steps as i32
    );
    assert_eq!(dup.length_steps, with_exc.length_steps);
    assert_eq!(dup.phase, with_exc.phase);
    assert_eq!(dup.offset_steps, with_exc.offset_steps);
    assert_eq!(dup.exceptions, with_exc.exceptions);
    assert_eq!(app.selected_placement(), Some(dup.id));
    assert_eq!(app.arrange_ui().step as i32, dup.start_step);
    assert!(app.status().contains("Duplicated"));
    assert!(
        app.project().bars.get() > bars_before,
        "duplicating trailing placement past end of song must auto-extend bars"
    );

    // Single atomic undo removes the duplicate AND restores the previous bar length!
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.lane(lane0_id).unwrap().placements.len(), count_before);
    assert_eq!(app.project().bars.get(), bars_before);

    // Duplicating a placement whose next bar is already occupied rejects cleanly without mutating state.
    if app.lane(lane0_id).unwrap().placements.len() >= 2 {
        let first = app.lane(lane0_id).unwrap().placements[0].clone();
        app.apply(cadence_app::Cursor::Score(
            Some(lane0_id),
            first.start_step as u32,
        ));
        let rev_before = app.revision();
        assert!(app.press_keys(["d"]).is_err());
        assert_eq!(app.revision(), rev_before);
    }

    // On an empty bar with no placement under cursor, `d` reports a helpful status and does not fail.
    app.apply(Action::SetBars { bars: 64 }).unwrap();
    app.apply(cadence_app::Cursor::Score(Some(lane0_id), 63 * 16));
    assert_eq!(app.selected_placement(), None);
    let rev_before = app.revision();
    app.press_keys(["d"]).unwrap();
    assert_eq!(app.revision(), rev_before);
    assert!(app.status().contains("No placement under cursor"));
}

#[test]
fn unified_edge_and_page_navigation_across_graph_take_macros_song_props_and_overlays() {
    let (mut app, _) = memory_app(Project::demo());

    // 1. Signal Graph: pointer scroll pans `graph_row_scroll` without mutating `graph_row` selection.
    app.press_keys(["g", "e", "2"]).unwrap();
    assert!(app.graph_focused());
    let row0 = app.graph_position().1;
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Graph),
        delta_x: 0.0,
        delta_y: 20.0,
    })
    .unwrap();
    assert_eq!(app.graph_position().1, row0);
    assert!(
        app.frame_view(&Default::default(), "").decks.iter().any(|slot| {
            matches!(&slot.view, cadence_app::view::DeckView::Graph(view) if view.viewport.row.unwrap_or(0) > 0)
        }),
        "expected vertical scroll offset in Signal Graph column 0"
    );
    app.apply_pointer_op(crate::common::focused_source(&app).graph(
        cadence_app::pointer::GraphOp::SelectNode {
            col: 0,
            row: 0,
            open: false,
        },
    ))
    .unwrap();
    assert_eq!(app.graph_position().1, 0);

    // 2. Take deck: pointer bar selection & wheel scrolling pan `bar_scroll_offset` without moving `cursor_bar`.
    app.press_keys([cadence_app::KeyStep::text("trt ")])
        .unwrap();
    app.apply(Action::Advance { steps: 128 }).unwrap(); // 8 bars
    app.press_keys(["t", "r", "t", "Home", "g", "e", "3"])
        .unwrap();
    assert!(app.take_focused());
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 7,
        extend_mark: false,
    })
    .unwrap();
    assert_eq!(app.takes().cursor_bar, 7);
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 0,
        extend_mark: false,
    })
    .unwrap();
    assert_eq!(app.takes().cursor_bar, 0);
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Take),
        delta_x: 4.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(app.takes().cursor_bar, 0);
    assert_eq!(app.takes().bar_scroll_offset, Some(4));

    // 3. Macros deck: pointer macro/binding selection & wheel scrolling pan `macro_binding_scroll` without clearing selection!
    let saw_id = app.project().voice_racks().next().unwrap().id;
    let saw_ref = RackRef::Rack(saw_id);
    let addr0 = ParamRef::Out {
        rack: saw_ref,
        param: OutParam::Gain,
    };
    let addr1 = ParamRef::Out {
        rack: saw_ref,
        param: OutParam::Pan,
    };
    let addr2 = ParamRef::Rack {
        rack: saw_id,
        param: cadence_core::rack::RackParam::Gain,
    };
    for addr in [addr0, addr1, addr2] {
        app.apply(Action::BindMacro {
            index: 0,
            target: addr,
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
    }
    app.press_keys(["g", "e", "1"]).unwrap();
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectMacro { index: 7 })
        .unwrap();
    assert_eq!(app.macro_ui().slot(), 7);
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectMacro { index: 0 })
        .unwrap();
    assert_eq!(app.macro_ui().slot(), 0);
    assert_eq!(app.macro_ui().binding(), None);
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
        index: 0,
        binding: 2,
    })
    .unwrap();
    assert_eq!(app.macro_ui().binding(), Some(2));
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Macros),
        delta_x: 0.0,
        delta_y: -1.0,
    })
    .unwrap();
    assert_eq!(app.macro_ui().binding(), Some(2));
    assert_eq!(app.macro_ui().binding_scroll(), Some(1));

    // 4. Song Properties: End / PgUp / PgDn + Enter ValueInput on Late Tolerance + printable title guard.
    app.press_keys(["Ctrl+i"]).unwrap();
    assert_eq!(app.mode_name(), "SONG PROPS");
    app.press_keys(["End"]).unwrap();
    let sp_end = app
        .song_properties_view()
        .unwrap()
        .rows
        .iter()
        .position(|r| r.selected)
        .unwrap();
    assert_eq!(
        sp_end, 11,
        "last Song Properties row is Late Tolerance (index 11)"
    );
    // Enter on Late Tolerance opens ValueInput, commits 3, and returns cleanly to Song Properties!
    app.press_keys(["Enter", "3", "Enter"]).unwrap();
    assert_eq!(app.mode_name(), "SONG PROPS");
    assert_eq!(app.project().timing.late_tolerance_steps, 3);
    app.press_keys(["PageUp", "PageUp"]).unwrap();
    assert!(app.song_properties_view().unwrap().rows[0].selected);
    app.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE))
        .unwrap();
    assert!(app.song_properties_view().unwrap().rows[6].selected);
    app.handle_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE))
        .unwrap();
    assert!(app.song_properties_view().unwrap().rows[0].selected);
    app.press_keys(["Esc"]).unwrap();

    // 5. Overlays: Help, Inspect (scroll clamped!), FileHub edge & page nav.
    app.press_keys(["?"]).unwrap();
    assert_eq!(app.mode_name(), "HELP");
    app.press_keys(["End"]).unwrap();
    let card_scroll = |app: &App| match app.frame_view(&AudioSnapshot::default(), "").overlay {
        Some(OverlayView::Help(help)) => help.scroll,
        Some(OverlayView::Inspect { scroll, .. }) => scroll,
        other => panic!("expected Help or Inspect card, got {other:?}"),
    };
    let help_end = card_scroll(&app);
    assert!(help_end > 0);
    app.press_keys(["0"]).unwrap();
    assert_eq!(card_scroll(&app), 0);
    app.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE))
        .unwrap();
    assert!(card_scroll(&app) > 0);
    app.handle_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE))
        .unwrap();
    assert_eq!(card_scroll(&app), 0);
    app.press_keys(["Esc"]).unwrap();

    // Inspect overlay clamps scroll against inspect_overlay_lines()!
    app.apply(StudioCommand::OpenPalette).unwrap();
    app.type_text("Inspect Node Dependencies").unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.mode_name(), "INSPECT");
    let snap = AudioSnapshot::default();
    let total_lines = match app.frame_view(&snap, "test").overlay {
        Some(OverlayView::Inspect { lines, .. }) => lines.len(),
        other => panic!("expected Inspect overlay, got {other:?}"),
    };
    app.press_keys(["End"]).unwrap();
    assert_eq!(card_scroll(&app), total_lines.saturating_sub(1));
    // Pressing `Down` and `PageDown` at bottom MUST stay clamped and never overflow!
    app.press_keys(["Down", "Down", "Down"]).unwrap();
    app.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE))
        .unwrap();
    assert_eq!(card_scroll(&app), total_lines.saturating_sub(1));
    app.press_keys(["0"]).unwrap();
    assert_eq!(card_scroll(&app), 0);
    app.press_keys(["Esc"]).unwrap();

    // FileHub Save tab navigation (6 rows: 0..=5).
    app.apply(cadence_app::FileHubTarget::Tab(FileHubTab::Save))
        .unwrap();
    for _ in 0..8 {
        app.press_keys(["Down"]).unwrap();
    }
    let save_cursor = match app.frame_view(&snap, "test").overlay {
        Some(OverlayView::FileHub(fh)) => fh.cursor,
        other => panic!("expected FileHub, got {other:?}"),
    };
    assert_eq!(save_cursor, 5);
    for _ in 0..8 {
        app.press_keys(["Up"]).unwrap();
    }
    let save_cursor_top = match app.frame_view(&snap, "test").overlay {
        Some(OverlayView::FileHub(fh)) => fh.cursor,
        other => panic!("expected FileHub, got {other:?}"),
    };
    assert_eq!(save_cursor_top, 0);
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn palette_discard_take_and_bounce_and_x_confirm_guards_on_section_and_effect() {
    let (mut app, io) = memory_app(Project::demo());
    app.set_session_takes_dir(PathBuf::from("/virtual/session_takes"));

    // 1. Record a non-empty unsaved session take, seal it, then invoke Palette -> Discard Take!
    app.press_keys([cadence_app::KeyStep::text("trt ")])
        .unwrap();
    app.apply(Action::SetTempo { bpm: 133.0 }).unwrap();
    app.apply(Action::Advance { steps: 32 }).unwrap();
    app.press_keys(["t", "r", "t", "Home"]).unwrap();
    let session_files_before: Vec<PathBuf> = io
        .file_paths()
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".take.jsonl"))
        .collect();
    assert_eq!(session_files_before.len(), 1);

    app.press_keys([
        cadence_app::KeyStep::text("`Discard Take"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.mode_name(),
        "CONFIRM",
        "Palette DiscardTake must guard unsaved take behind Confirm overlay"
    );
    app.press_keys(["Esc"]).unwrap();
    assert!(app.current_take().is_some(), "Esc preserves take");
    assert!(io.saved_take(&session_files_before[0]).is_some());

    // Confirming discard clears take AND calls HostIo::remove_file on the unkept session file!
    app.press_keys([
        cadence_app::KeyStep::text("`Discard Take"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("y"),
    ])
    .unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(app.current_take().is_none());
    assert!(
        io.saved_take(&session_files_before[0]).is_none(),
        "DiscardTake must remove unkept session take journal via HostIo::remove_file"
    );

    // 2. Palette BounceSelection opens the Bounce modal dialog (not silent immediate bounce).
    app.press_keys([
        cadence_app::KeyStep::text("`Bounce"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.mode_name(),
        "WORKFLOW",
        "Palette BounceSelection must open the Bounce dialog"
    );
    app.press_keys(["Esc"]).unwrap();

    // 3. `X` on Arrange Section opens Confirm overlay with section name & bar range.
    app.press_keys(["1"]).unwrap();
    let sec = app.project().sections[0].clone();
    app.apply(cadence_app::Cursor::Score(
        None,
        app.project().instances_of(sec.id)[0].start_step,
    ));
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    let (_, prompt) = app.confirm_prompt().unwrap();
    assert!(
        prompt.contains(&sec.name),
        "Section confirm must name the section, got: {prompt}"
    );
    app.press_keys(["Esc"]).unwrap();
    assert!(app.project().sections.iter().any(|s| s.id == sec.id));
    app.press_keys(["X", "y"]).unwrap();
    assert!(!app.project().sections.iter().any(|s| s.id == sec.id));
    app.apply(Action::Undo).unwrap();
    assert!(app.project().sections.iter().any(|s| s.id == sec.id));

    // 4. `X` on Detail::Effect opens Confirm overlay reporting dependent mod/macro counts!
    let delay_id = app
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert")
        .id;
    app.apply(Action::BindMacro {
        index: 0,
        target: ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Mix,
        },
        min: 0.0,
        max: 1.0,
    })
    .unwrap();
    app.apply(StudioCommand::OpenEffect(delay_id)).unwrap();
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.mode_name(), "CONFIRM");
    let (_, fx_prompt) = app.confirm_prompt().unwrap();
    assert!(
        fx_prompt.contains("1 macro binding"),
        "Effect confirm must report dependent macro bindings, got: {fx_prompt}"
    );
    app.press_keys(["Esc"]).unwrap();
    assert!(app.effect(delay_id).is_some());
    app.press_keys(["X", "y"]).unwrap();
    assert!(app.effect(delay_id).is_none());
    assert!(app.project().macro_control(0).unwrap().bindings.is_empty());
}

#[test]
fn space_play_pause_placement_value_input_and_groove_browser_save() {
    let mut app = demo_app();

    // 1. Space toggles play/pause inside SampleBrowser, FileHub, and Help.
    assert!(!app.playing());
    app.press_keys(["Ctrl+b"]).unwrap();
    assert_eq!(app.mode_name(), "SAMPLES");
    app.press_keys([cadence_app::KeyStep::text(" ")]).unwrap();
    assert!(app.playing(), "Space must start playback in SampleBrowser");
    // Repeat Space must NOT double-toggle!
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char(' '),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    assert!(app.playing());
    app.press_keys([
        cadence_app::KeyStep::text(" "),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert!(!app.playing());

    app.press_keys(["Ctrl+f"]).unwrap();
    assert_eq!(app.mode_name(), "FILES");
    app.press_keys([cadence_app::KeyStep::text(" ")]).unwrap();
    assert!(app.playing(), "Space must start playback in FileHub");
    app.press_keys([
        cadence_app::KeyStep::text(" "),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert!(!app.playing());

    app.press_keys(["?"]).unwrap();
    assert_eq!(app.mode_name(), "HELP");
    app.press_keys([cadence_app::KeyStep::text(" ")]).unwrap();
    assert!(app.playing(), "Space must start playback in Help");
    app.press_keys([
        cadence_app::KeyStep::text(" "),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert!(!app.playing());

    // 2. Score `Starts` exact ValueInput via `e` on a selected placement + `ResizeArrangePlacement`!
    let pl_id = app.project().lanes[0].placements.last().unwrap().id;
    let pl_lane = app.project().lanes[0].id;
    let pl_step = app.project().lanes[0].placements.last().unwrap().start_step;
    app.press_keys(["1"]).unwrap();
    app.apply(cadence_app::Cursor::Score(
        Some(pl_lane),
        pl_step.max(0) as u32,
    ));
    app.apply(Action::SelectPlacement { placement: pl_id })
        .unwrap();
    assert_eq!(app.selected_placement(), Some(pl_id));
    app.press_keys(["1"]).unwrap();
    app.press_keys(["e", "2", "0", "b", "Enter"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert_eq!(app.placement(pl_id).unwrap().1.start_step, 19 * 16);

    app.apply_pointer_op(cadence_app::pointer::DragOp::ResizeArrangePlacement {
        lane_id: pl_lane,
        placement_id: pl_id,
        new_length_steps: 24,
    })
    .unwrap();
    assert_eq!(app.placement(pl_id).unwrap().1.length_steps, 24);

    // 3. GrooveBrowser `s` restores preview and opens Save Filter Groove ValueInput!
    let mut app = App::with_host_io(
        Project::demo(),
        cadence_core::mixer::LiveFlags::default(),
        cadence_app::DocumentPath::Opened(PathBuf::from("ux-demo.json")),
        cadence_core::sampler::SampleLibrary::from_roots(&[], None),
        crate::common::test_os_host_io(),
    )
    .unwrap();
    app.apply(Action::AddEffect {
        rack: RackRef::Master,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let filter_id = app.project().master.chain.last().unwrap().id;
    app.apply(StudioCommand::OpenEffect(filter_id)).unwrap();
    let orig_groove = match app.effect(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp.env_pattern,
        _ => panic!("expected Filter"),
    };
    app.press_keys(["q", "g"]).unwrap();
    assert_eq!(app.mode_name(), "FILTER GROOVES");
    assert!(
        app.hints()
            .iter()
            .any(|(k, d)| k == "s" && d.contains("save")),
        "GrooveBrowser hints must advertise s save groove"
    );
    app.press_keys(["Down", "Down", "s"]).unwrap();
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    assert!(app.status().contains("Save Filter Groove"));
    assert!(
        matches!(app.effect(filter_id).unwrap().1.kind, EffectKind::Filter(fp) if fp.env_pattern == orig_groove),
        "GrooveBrowser `s` must restore untouched original groove before saving"
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn rhythm_staging_links_nonliteral_filehub_hints_and_help_rename_coverage() {
    let mut app = demo_app();

    // 1. NodeBody::Rhythm dedicated hints branch (`Click / X` toggle hit, NOT Notes `voice`/`pitch`).
    let rhythm_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Rhythm { .. }))
        .map(|n| n.id)
        .unwrap_or_else(|| {
            app.press_keys(["2"]).unwrap();
            app.press_keys([
                cadence_app::KeyStep::stroke("Ctrl+n"),
                cadence_app::KeyStep::text("rTestRhy"),
                cadence_app::KeyStep::stroke("Enter"),
                cadence_app::KeyStep::stroke("1"),
                cadence_app::KeyStep::stroke("6"),
                cadence_app::KeyStep::stroke("Enter"),
            ])
            .unwrap();
            app.selected_node().unwrap()
        });
    app.apply(Action::SelectNode { node: rhythm_id }).unwrap();
    let rhy_hints = app.hints();
    assert!(
        rhy_hints
            .iter()
            .any(|(k, d)| k.contains('X') && d.contains("toggle hit")),
        "Rhythm hints must show toggle hit, got: {rhy_hints:?}"
    );
    assert!(
        !rhy_hints.iter().any(|(_, d)| d == "pitch" || d == "voice"),
        "Rhythm hints must NOT fall through to Notes hints: {rhy_hints:?}"
    );

    // Empty staging exits directly. Staged changes require a finish decision.
    app.press_keys(["Alt+Enter"]).unwrap();
    let stage_hints = app.hints();
    let finish = stage_hints
        .iter()
        .find(|(_, label)| label == "finish staging")
        .map(|(keys, _)| keys.as_str())
        .expect("staging finish command");
    assert_eq!(finish, "Alt+Enter");
    assert!(app.staging().is_some());
    app.press_keys([finish]).unwrap();
    assert!(app.staging().is_none());
    app.press_keys([finish]).unwrap();
    let undo = stage_hints
        .iter()
        .find(|(_, label)| label == "pop")
        .map(|(keys, _)| cadence_app::parse_key_stroke(keys).unwrap());
    assert_eq!(undo, Some(cadence_app::parse_key_stroke("Ctrl+z").unwrap()));
    assert!(stage_hints
        .iter()
        .any(|(k, d)| k == "Esc" && d == "discard"));
    app.press_keys(["Esc"]).unwrap();

    // 3. Modeless rotary/exact/reset and Q bind pie cues on Detail::Effect, Detail::Lane, and Rack Panel/Patchbay/Zones.
    let delay_id = app
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .unwrap()
        .id;
    app.apply(StudioCommand::OpenEffect(delay_id)).unwrap();
    assert!(app.hints().iter().any(|(k, _)| k.contains("E / 0")));
    assert!(app
        .hints()
        .iter()
        .any(|(k, d)| k.contains('Q') && d.contains("pie")));

    let lane0 = app.project().lanes[0].id;
    app.apply(StudioCommand::InspectLane(lane0)).unwrap();
    assert!(app.hints().iter().any(|(k, _)| k.contains("E / 0")));
    assert!(app
        .hints()
        .iter()
        .any(|(k, d)| k.contains('Q') && d.contains("pie")));

    let saw_id = app.project().voice_racks().next().unwrap().id;
    app.apply(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    for tab in [RackTab::Panel, RackTab::Patchbay, RackTab::Zones] {
        app.apply(StudioCommand::SetRackTab(tab)).unwrap();
        let h = app.hints();
        assert!(
            h.iter().any(|(k, _)| k.contains("E / 0")),
            "Rack {tab:?} hints must advertise E / 0 exact/reset, got: {h:?}"
        );
        assert!(
            h.iter().any(|(k, d)| k.contains('Q') && d.contains("pie")),
            "Rack {tab:?} hints must advertise Q pie, got: {h:?}"
        );
    }

    // 4. Bypass/fork/edit/pie cues on Derived nodes.
    app.press_keys(["2"]).unwrap();
    let derived_id = app
        .project()
        .nodes
        .iter()
        .find(|n| !n.body.sources().is_empty())
        .expect("derived node in demo")
        .id;
    app.apply(Action::SelectNode { node: derived_id }).unwrap();
    assert!(app
        .hints()
        .iter()
        .any(|(k, d)| k.contains("D / R") && d.contains("fork")));

    // 5. Bank Launch uses `Click / Enter` (not `S-Enter`).
    app.press_keys(["g", "w"]).unwrap();
    let bank_hints = app.hints();
    assert!(bank_hints.iter().any(|(k, _)| k == "Click / Enter"));
    assert!(!bank_hints.iter().any(|(k, _)| k.contains("S-Enter")));

    // 6. FileHub `R` reload hint appears ONLY on Import tab; `Bksp` appears on Browse/Import only.
    app.apply(cadence_app::FileHubTarget::Tab(FileHubTab::Quick))
        .unwrap();
    assert!(!app.hints().iter().any(|(k, _)| k == "R"));
    assert!(!app.hints().iter().any(|(k, _)| k == "Bksp"));
    app.apply(cadence_app::FileHubTarget::Tab(FileHubTab::Browse))
        .unwrap();
    assert!(!app.hints().iter().any(|(k, _)| k == "R"));
    assert!(app.hints().iter().any(|(k, _)| k == "Bksp"));
    app.apply(cadence_app::FileHubTarget::Tab(FileHubTab::Import))
        .unwrap();
    assert!(app.hints().iter().any(|(k, _)| k == "R"));
    assert!(app.hints().iter().any(|(k, _)| k == "Bksp"));
    app.press_keys(["Esc"]).unwrap();

    // 7. `?` Help documents left-hand rename (`R rename/props`) cleanly.
    app.press_keys(["?"]).unwrap();
    let Some(OverlayView::Help(help)) = app.frame_view(&AudioSnapshot::default(), "").overlay
    else {
        panic!("Expected Help");
    };
    assert!(help
        .entries
        .iter()
        .any(|e| e.category == "LEFT-HAND CLUSTER" && e.keys.contains("R rename/props")));
}

#[test]
fn sheet_and_picker_edges_preserve_emergency_stop_and_text_entry() {
    let mut app = demo_app();
    let stop = |app: &mut App| {
        app.observe_transport(47, 48, true, false);
        app.press_keys(["Home"]).unwrap();
        assert!(!app.playing());
        assert_eq!(app.transport_step(), 0);
    };

    app.press_keys(["Ctrl+,", "End"]).unwrap();
    let last = app.settings_ui().cursor();
    assert!(last > 0);
    stop(&mut app);
    assert_eq!(app.settings_ui().cursor(), last);
    app.press_keys(["g"]).unwrap();
    assert_eq!(app.settings_ui().cursor(), 0);
    app.press_keys(["G"]).unwrap();
    assert_eq!(app.settings_ui().cursor(), last);

    app.press_keys(["Esc", "Ctrl+i", "G"]).unwrap();
    assert!(
        app.song_properties_view()
            .unwrap()
            .rows
            .last()
            .unwrap()
            .selected
    );
    app.press_keys(["g"]).unwrap();
    assert!(app.song_properties_view().unwrap().rows[0].selected);

    app.press_keys(["Esc", "4", "c", "G"]).unwrap();
    let last = app.picker_view().unwrap().items.len() - 1;
    assert!(last > 0);
    stop(&mut app);
    assert_eq!(app.picker_view().unwrap().cursor, last);
    app.press_keys(["g"]).unwrap();
    assert_eq!(app.picker_view().unwrap().cursor, 0);
    app.press_keys(["/", "g", "G", "0"]).unwrap();
    assert_eq!(app.picker_query(), "gG0");
}

#[test]
fn picker_out_of_range_digit_draft_slash_search_mod_command_and_midi_repeat_guard() {
    let mut app = demo_app();

    // 1. Picker out-of-range digit stays open cleanly (never aborts to Studio!).
    app.press_keys(["4"]).unwrap();
    app.press_keys(["c"]).unwrap(); // Mixer Add picker (3-4 items)
    assert_eq!(app.mode_name(), "PICK");
    let item_count = app.picker_view().unwrap().items.len();
    assert!(item_count < 9);
    app.press_keys(["9"]).unwrap();
    assert_eq!(
        app.mode_name(),
        "PICK",
        "out-of-range digit in Picker must keep Picker open"
    );
    assert!(app.status().contains("out of range"));
    // Picker edge/page nav works while open.
    app.press_keys(["End"]).unwrap();
    assert_eq!(app.picker_view().unwrap().cursor, item_count - 1);
    app.press_keys(["PageUp"]).unwrap();
    assert_eq!(app.picker_view().unwrap().cursor, 0);
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");

    // 2. Inline Pattern Draft `/` search: Enter locks filter, Esc clears locked filter before closing.
    let proj = app.project().clone();
    let mut pd = Draft::derive(None);
    for ch in "TestDer".chars() {
        pd.handle_key(&proj, KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    pd.handle_key(&proj, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    pd.handle_key(&proj, KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE)); // Transpose -> Notes field
    assert_eq!(pd.view(&proj).field, DraftField::Notes);
    pd.handle_key(&proj, KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    pd.handle_key(&proj, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    assert!(pd.view(&proj).searching);
    // Enter locks filter without leaving Notes field.
    assert_eq!(
        pd.handle_key(&proj, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        DraftOutcome::Continue
    );
    assert!(!pd.view(&proj).searching);
    assert_eq!(pd.view(&proj).query, "a");
    assert_eq!(pd.view(&proj).field, DraftField::Notes);
    // First Esc clears the locked filter without cancelling the draft.
    assert_eq!(
        pd.handle_key(&proj, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        DraftOutcome::Continue
    );
    assert!(pd.view(&proj).query.is_empty());
    // Second Esc cancels the draft cleanly.
    assert_eq!(
        pd.handle_key(&proj, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        DraftOutcome::Cancel
    );

    // 3. Inline Workflow Draft `/` search: Enter locks filter, Esc clears locked filter before closing.
    let presets = PresetCatalog::empty();
    let mut wd = WorkflowDraft::new(
        WorkflowKind::Send,
        &proj,
        WorkflowContext::default(),
        &presets,
    );
    wd.handle_key(&proj, KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    wd.handle_key(&proj, KeyEvent::new(KeyCode::Char('L'), KeyModifiers::NONE));
    assert!(wd.view(&proj).searching);
    assert_eq!(
        wd.handle_key(&proj, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        WorkflowOutcome::Continue
    );
    assert!(!wd.view(&proj).searching);
    assert_eq!(wd.view(&proj).field, DraftField::SendSource);
    assert_eq!(
        wd.handle_key(&proj, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        WorkflowOutcome::Continue
    );
    assert!(wd.view(&proj).query.is_empty());
    assert_eq!(
        wd.handle_key(&proj, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        WorkflowOutcome::Cancel
    );

    // 4. MIDI deck key-repeat guard prevents toggling Pickup row on repeated `w` keydowns.
    app.press_keys(["g", "e", "4", "v", "e"]).unwrap();
    assert!(app.devices_focused());
    app.apply_pointer_op(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 4,
        activate: false,
    })
    .unwrap(); // Pickup row (boolean toggle)
    let pickup_before = app.config().midi_pickup;
    assert_eq!(app.mode_name(), "STUDIO");
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('w'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    assert_eq!(
        app.config().midi_pickup,
        pickup_before,
        "repeated `w` in MIDI deck must not toggle Pickup row"
    );
    app.press_keys(["w"]).unwrap();
    assert_ne!(
        app.config().midi_pickup,
        pickup_before,
        "single-press `w` in MIDI deck must toggle Pickup"
    );
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.config().midi_pickup, pickup_before);
    assert_eq!(app.mode_name(), "STUDIO");
}

#[test]
fn settings_live_timing_and_audio_panic_propagate_outcomes_and_reset_recording() {
    let (mut app, _) = memory_app(Project::demo());

    // 1. Settings LaunchQuantize adjust & reset return Outcome { changed: true }.
    app.press_keys(["Ctrl+,"]).unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "ok");
    let Some(OverlayView::Settings(sv)) = fv.overlay else {
        panic!("expected Settings overlay");
    };
    let launch_row = sv
        .rows
        .iter()
        .position(|r| r.label == "Launch Quantize")
        .expect("Launch Quantize row");
    app.apply_pointer_op(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::SelectRow(launch_row)),
    )
    .unwrap();
    let out_adj = app
        .handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE))
        .unwrap();
    assert!(
        out_adj.changed,
        "Settings LaunchQuantize edit must return changed=true so audio syncs"
    );
    let out_rst = app
        .handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE))
        .unwrap();
    assert!(
        out_rst.changed,
        "Settings LaunchQuantize reset must return changed=true so audio syncs"
    );
    app.press_keys(["Esc"]).unwrap();

    // Panic silences playback and asks the recorder to finish any captured sound.
    app.apply(Action::ConfigureAudioInput {
        device: Some(Some("Virtual Mic".into())),
        mode: None,
        latency_ms: None,
        monitor: None,
    })
    .unwrap();
    let arm = app.apply(Action::ToggleAudioRecord).unwrap();
    let Some(cadence_app::RecordingHostCommand::Arm { request }) = arm.recording_command else {
        panic!("expected an arm request")
    };
    app.claim_recording_arm(&request).unwrap();
    app.observe_audio_recording(&AudioSnapshot {
        input: cadence_core::runtime::AudioInputTelemetry {
            capture_phase: cadence_core::runtime::CapturePhase::Recording,
            sample_rate: 48_000,
            captured_frames: 4096,
            dropped_frames: 12,
            ..Default::default()
        },
        ..Default::default()
    });
    app.set_recording_preview_peaks(&request, vec![(0.5, 0.5)]);
    assert_eq!(app.recording().captured_frames(), 4096);
    assert_eq!(app.recording().dropped_frames(), 12);
    assert!(!app.recording().live_peaks().is_empty());
    let panic_out = app.apply(Action::AudioPanic).unwrap();
    assert_eq!(
        app.recording().phase(),
        cadence_core::runtime::CapturePhase::Finishing
    );
    assert!(matches!(
        panic_out.recording_command,
        Some(cadence_app::RecordingHostCommand::Stop { .. })
    ));
}

#[test]
fn save_as_updates_asset_base_relativizes_preset_and_keeps_memory_samples_hermetic() {
    let (mut app, io) = memory_app(Project::demo());
    let sample_path = PathBuf::from("/virtual/samples/kick.wav");
    let wav_bytes = cadence_core::sampler::encode_wav_with_metadata_bytes(
        &[0.1; 128],
        Some(&[0.1; 128]),
        44_100,
        &cadence_core::sampler::SampleMetadata::default(),
    )
    .unwrap();
    io.insert_file(&sample_path, wav_bytes);

    let rack_id = app.project().voice_racks().next().unwrap().id;
    let mut voice = cadence_core::rack::RackPatch::default_sampler();
    for (_, _, smp) in voice.sampler_modules_mut() {
        smp.path = Some("./samples/kick.wav".into());
    }
    voice.validate().unwrap();
    app.apply(Action::Edit {
        edit: Edit::UpdateRackVoice { id: rack_id, voice },
    })
    .unwrap();

    // Save As into a nested directory updates asset_base and relativizes in-memory sample paths.
    let nested_save = PathBuf::from("/virtual/nested/remixed.json");
    let out = app
        .apply(Action::Save {
            path: nested_save.clone(),
        })
        .unwrap();
    assert!(out.samples_changed);
    assert_eq!(app.document().save_path(), &nested_save);
    assert_eq!(
        app.document().asset_base(),
        &PathBuf::from("/virtual/nested")
    );
    assert!(!app.dirty());
    let in_mem_path = app
        .voice_patch(rack_id)
        .unwrap()
        .sampler_modules()
        .next()
        .and_then(|(_, _, _, s)| s.path.as_deref())
        .unwrap();
    assert_eq!(in_mem_path, "../samples/kick.wav");

    // Save Preset into a sibling presets directory relativizes sample paths against preset parent.
    let preset_path = PathBuf::from("/virtual/presets/kick.preset.json");
    app.apply(Action::SavePreset {
        rack: rack_id,
        path: preset_path.clone(),
    })
    .unwrap();
    let parsed = io.saved_preset(&preset_path).expect("saved preset");
    let preset_smp = parsed
        .patch
        .sampler_modules()
        .next()
        .and_then(|(_, _, _, s)| s.path.as_deref())
        .unwrap();
    assert_eq!(preset_smp, "../samples/kick.wav");

    // MemoryHostIo::discover_samples scans virtual directories via SampleLibrary::rescan_with
    // while staying strictly hermetic (zero OS probes into host `/tmp`).
    let mut cfg = cadence_core::config::UserConfig::default();
    cfg.sample_dirs.push("/tmp".into());
    let lib = cadence_app::HostIo::discover_samples(
        io.as_ref(),
        &[PathBuf::from("/tmp")],
        Some(&nested_save),
        &cfg,
    );
    assert_eq!(lib.total_count(), 1);
    assert!(
        lib.visible_entries()
            .all(|(_, e)| e.path == std::path::Path::new("/virtual/samples/kick.wav")),
        "discover_samples must only index virtual samples and never probe host /tmp"
    );
    assert_eq!(
        lib.project_directory(),
        Some(std::path::Path::new("/virtual/nested"))
    );
}

#[test]
fn controller_lifecycle_guards_song_props_live_ride_and_modal_modifier_isolation() {
    use cadence_core::params::ConductorSlotParam;

    let (mut app, _) = memory_app(Project::demo());

    // 1. Delete Rack updates layout cleanly via show_detail (no dead shadow writes).
    let rack0 = app.project().racks[0].id;
    let rack1 = app.project().racks[1].id;
    app.apply(StudioCommand::OpenRack(RackRef::Rack(rack0)))
        .unwrap();
    assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(rack0)));
    app.press_keys(["X", "y"]).unwrap();
    assert_eq!(
        app.detail(),
        Detail::Rack(RackRef::Rack(rack1)),
        "deleting active rack must switch layout deck to next surviving rack"
    );

    // 2. SongProperties Tempo rides live when modulated instead of writing an unheard constant.
    let curve_id = app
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
    let tempo_addr = ParamRef::Song {
        slot: ConductorSlotParam::Tempo,
    };
    app.apply(Action::AddModulation {
        name: "Tempo Curve".into(),
        target: tempo_addr,
        node: curve_id,
    })
    .unwrap();
    let rev_before = app.revision();
    app.press_keys(["Ctrl+i", "Down", "Right", "Esc"]).unwrap();
    assert!(
        app.live().live_value(tempo_addr).is_some(),
        "nudging modulated Tempo in SongProperties must ride live value"
    );
    assert_eq!(app.revision(), rev_before);

    // 3. Unhandled Ctrl/Alt modifiers never leak into Palette or Create modals.
    app.press_keys(["`"]).unwrap();
    assert_eq!(app.mode_name(), "PALETTE");
    app.handle_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT))
        .unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "ok");
    if let Some(OverlayView::Palette(pv)) = fv.overlay {
        assert!(
            pv.query.is_empty(),
            "Alt+z must not type into Palette query"
        );
    } else {
        panic!("expected Palette overlay");
    }
    app.press_keys(["Esc"]).unwrap();

    app.press_keys(["Ctrl+n"]).unwrap();
    assert_eq!(app.mode_name(), "NEW");
    app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(
        app.mode_name(),
        "NEW",
        "unbound Ctrl+p must not trigger bare 'p' choice in Create modal"
    );
    app.press_keys(["Esc"]).unwrap();

    // 4. LoadTake via FileHub prompts Confirm overlay when an unsaved take has events.
    let saved_take = PathBuf::from("/virtual/saved.take.jsonl");
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::SetTempo { bpm: 128.0 }).unwrap();
    app.apply(cadence_app::Action::Advance { steps: 1 })
        .unwrap();
    app.apply(Action::Play { playing: false }).unwrap();
    app.apply(Action::SaveTake {
        path: Some(saved_take.clone()),
    })
    .unwrap();

    // Record a second unsaved take with a live event, then try loading the first take via Finder.
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
    app.apply(cadence_app::Action::Advance { steps: 1 })
        .unwrap();
    app.apply(Action::Play { playing: false }).unwrap();
    app.apply(cadence_app::FileHubTarget::LoadTake).unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.finish_file_dialog(&request, Some(saved_take)).unwrap();
    assert_eq!(
        app.mode_name(),
        "CONFIRM",
        "loading a take while an unsaved take has events must prompt Confirm"
    );
    app.press_keys(["Esc"]).unwrap();

    // 5. InspectAssets runs cleanly without clearing dirty state.
    let was_dirty = app.dirty();
    app.apply(Action::InspectAssets).unwrap();
    assert_eq!(app.dirty(), was_dirty);
}

#[test]
fn midi_learn_escape_cancels_with_oled_feedback_in_studio() {
    use cadence_core::midi_map::MidiFeedback;

    let (mut app, _) = memory_app(Project::demo());
    app.press_keys(["g", "e", "1"]).unwrap();

    // 1. Modeless Studio: `Q → t` arms MIDI Learn on M1, and Esc cancels armed MIDI Learn emitting OLED "Learn cancelled".
    app.press_keys(["q", "t"]).unwrap();
    assert!(app.midi().learn_target().is_some());
    let out_norm = app
        .handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
        .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert_eq!(app.mode_name(), "STUDIO");
    assert_eq!(app.status(), "MIDI Learn cancelled");
    assert!(out_norm.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "Learn cancelled"
    )));

    // 2. Parameter Bind Radial (`cadence_app::pointer::OverlayOp::OpenRadial` -> `t`): Esc cancels armed MIDI Learn cleanly in Studio.
    let rack0 = RackRef::Rack(app.project().racks[0].id);
    app.apply_pointer_op(cadence_app::pointer::OverlayOp::OpenRadial {
        target: cadence_app::RadialTarget::FocusedParam {
            address: ParamRef::Out {
                rack: rack0,
                param: OutParam::Gain,
            },
        },
        anchor_x: 120.0,
        anchor_y: 120.0,
    })
    .unwrap();
    app.press_keys(["t"]).unwrap();
    assert!(app.midi().learn_target().is_some());
    let out_param = app
        .handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
        .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(out_param.midi_feedback.iter().any(|f| matches!(
        f,
        MidiFeedback::Display { line2, .. } if line2 == "Learn cancelled"
    )));
}

#[test]
fn zone_load_preset_prunes_dangling_panel_pins_and_pad_kit_add_zone_preserves_bounds() {
    use cadence_core::params::InstrumentParam;
    use cadence_core::rack::{ModuleKind, RackPatch, RackZone};
    use cadence_core::sampler::{encode_wav_with_metadata_bytes, SampleMetadata};

    // 1. Loading a preset into a zone prunes panel_pins that pointed to replaced modules.
    let (mut app, _io) = memory_app(Project::demo());
    let rack_id = app.project().voice_racks().next().unwrap().id;
    let patch = app.voice_patch(rack_id).unwrap();
    let old_module_id = patch.zones[0]
        .modules
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("demo voice rack has Filter module")
        .id;
    assert!(
        patch.panel_pins.iter().any(|p| matches!(
            p.target,
            InstrumentParam::Module { module, .. } if module == old_module_id
        )),
        "demo voice rack starts with a panel pin targeting its Filter module"
    );
    app.apply(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.apply(Action::ZoneLoadPreset {
        rack: Some(rack_id),
        preset: "blank".into(),
    })
    .unwrap();
    let updated_patch = app.voice_patch(rack_id).unwrap();
    assert!(
        updated_patch.validate().is_ok(),
        "rack must remain valid after loading zone preset"
    );
    assert!(
        !updated_patch.panel_pins.iter().any(|p| matches!(
            p.target,
            InstrumentParam::Module { module, .. } if module == old_module_id
        )),
        "dangling panel_pin pointing to replaced module must be pruned"
    );

    // 2. Adding a sample with wide RIFF inst key bounds to a pad kit preserves single-key pad bounds.
    let tmp = tempfile::tempdir().unwrap();
    let wav_path = tmp.path().join("WideInst_C4.wav");
    let meta = SampleMetadata {
        root_midi: 60,
        has_root: true,
        low_midi: Some(24),
        high_midi: Some(96),
        ..Default::default()
    };
    let wav = encode_wav_with_metadata_bytes(&vec![0.1; 128], None, 48_000, &meta).unwrap();
    std::fs::write(&wav_path, wav).unwrap();

    let mut kit_app = crate::common::hermetic_app_with_roots(
        Project::demo(),
        tmp.path().join("kit.json"),
        &[tmp.path().to_path_buf()],
    );
    let kit_rack_id = kit_app.project().voice_racks().next().unwrap().id;
    let kit_voice = RackPatch {
        zones: vec![RackZone::sample_pad(1, "Kick", 36, "WideInst_C4.wav")],
        ..Default::default()
    };
    kit_app
        .apply(Action::Edit {
            edit: Edit::UpdateRackVoice {
                id: kit_rack_id,
                voice: kit_voice,
            },
        })
        .unwrap();
    kit_app
        .apply(StudioCommand::OpenRack(RackRef::Rack(kit_rack_id)))
        .unwrap();
    // Switch Panel -> Zones (`V → r`), open Add Zone (`c`), pick "Sample from library…" (`4`).
    kit_app.press_keys(["v", "r", "c", "4"]).unwrap();
    assert_eq!(kit_app.mode_name(), "SAMPLES");
    // Accept the WideInst_C4.wav entry and wait for background decode if needed.
    kit_app.press_keys(["Enter"]).unwrap();
    for _ in 0..80 {
        if kit_app.mode_name() != "SAMPLES" {
            break;
        }
        let _ = kit_app.poll_browser_updates();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let final_zones = &kit_app.voice_patch(kit_rack_id).unwrap().zones;
    assert_eq!(final_zones.len(), 2, "pad kit should now have 2 zones");
    let pad = &final_zones[1];
    assert_eq!(pad.low_midi, 37);
    assert_eq!(pad.high_midi, 37);
    assert_eq!(pad.root_midi, 37);
    let sampler_root = pad
        .modules
        .iter()
        .find_map(|m| match &m.kind {
            ModuleKind::Sampler(s) => Some(s.root_midi),
            _ => None,
        })
        .expect("pad zone sampler");
    assert_eq!(sampler_root, 37);
}
