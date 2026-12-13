use super::*;
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use crate::layout::DeckKind;
use crate::pointer::{ViewportOp, ViewportTarget};
use crate::StudioCommand;
use crate::{App, Detail};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::Project;
use cadence_core::mixer::RackRef;
use cadence_core::runtime::{AudioSnapshot, RackMeter};

fn demo_app() -> App {
    App::new_in_memory(Project::demo(), "demo.json".into()).unwrap()
}

#[test]
fn frame_view_projects_smooth_substep_playhead_and_chrome() {
    let app = demo_app();
    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 20,
        step_fraction: 0.625,
        sample_rate: 48_000,
        peak_left: 0.5,
        peak_right: 0.25,
        waveform: vec![0.1, -0.2, 0.3],
        rack_meters: vec![RackMeter {
            rack: RackRef::Master,
            input_peak: [0.55, 0.28],
            input_peak_hold: [0.65, 0.35],
            output_peak: [0.5, 0.25],
            output_peak_hold: [0.6, 0.3],
            hot: false,
            clipped: false,
            ..RackMeter::default()
        }],
        ..AudioSnapshot::default()
    };
    let fv = app.frame_view(&snap, "CoreAudio 48 kHz");
    assert!(fv.chrome.playing);
    assert_eq!(fv.chrome.song_step, 20);
    assert!((fv.chrome.song_step_smooth.unwrap() - 20.625).abs() < 1e-4);
    assert_eq!(fv.chrome.bar, 2);
    assert_eq!(fv.chrome.beat, 2);
    assert_eq!(fv.chrome.substep, 1);
    assert!(fv.chrome.output_observed);
    assert!(fv.decks.iter().any(|d| d.kind == DeckKind::Arrange));
    assert!(fv.decks.iter().any(|d| d.kind == DeckKind::Pattern));
    assert_eq!(fv.decks.len(), 2);

    let arrange = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("arrange deck");
    assert!((arrange.playhead_step.unwrap() - 20.625).abs() < 1e-4);
    assert!(!arrange.lanes.is_empty());
}

#[test]
fn zoom_bindings_adjust_arrange_and_pattern_zoom_with_clamping() {
    let mut app = demo_app();
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);

    // Z -> R -> W zooms in Arrange, Ctrl+- zooms out, Ctrl+0 resets.
    app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE))
        .unwrap();
    let fv_menu = app.frame_view(&AudioSnapshot::default(), "silent");
    assert!(matches!(fv_menu.overlay, Some(OverlayView::Radial(_))));

    app.press_keys(["r", "w"]).unwrap();
    assert!(app.editor().workspace().score_state().zoom > 1.2);

    // Ctrl+- zooms back down, Ctrl+0 resets cleanly.
    app.key(KeyEvent::new(KeyCode::Char('-'), KeyModifiers::CONTROL))
        .unwrap();
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-4);

    for _ in 0..20 {
        app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
            .unwrap();
    }
    assert!((app.editor().workspace().score_state().zoom - 16.0).abs() < 1e-4);
    assert_eq!(
        app.editor()
            .workspace()
            .score_state()
            .visible_bars(app.document().project()),
        1
    );

    app.key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::CONTROL))
        .unwrap();
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);

    // Ctrl+= in Arrange Overview & Lane Roll visibly changes page_steps on every press!
    app.view(crate::ViewOp::SetArrangeView {
        view: crate::ArrangeView::Overview,
    })
    .unwrap();
    let snap = AudioSnapshot::default();
    let bars_before = app
        .editor()
        .workspace()
        .score_state()
        .visible_bars(app.document().project());
    app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
        .unwrap();
    let bars_after = app
        .editor()
        .workspace()
        .score_state()
        .visible_bars(app.document().project());
    assert!(bars_after < bars_before);
    let fv_over = app.frame_view(&snap, "silent");
    let over_steps = fv_over
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a.page_steps),
            _ => None,
        })
        .expect("arrange deck");
    assert_eq!(over_steps, bars_after * 16);

    app.view(crate::ViewOp::SetArrangeView {
        view: crate::ArrangeView::Roll,
    })
    .unwrap();
    app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
        .unwrap();
    let bars_roll = app
        .editor()
        .workspace()
        .score_state()
        .visible_bars(app.document().project());
    assert!(bars_roll < bars_after);
    let fv_roll = app.frame_view(&snap, "silent");
    let roll_steps = fv_roll
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a.page_steps),
            _ => None,
        })
        .expect("arrange deck");
    assert_eq!(roll_steps, bars_roll * 16);

    // Reset Arrange zoom back to 100%, then switch to Pattern deck and confirm Pattern zoom is independent.
    app.key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::CONTROL))
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
        .unwrap();
    assert!(app.editor().workspace().pattern_state().pattern_zoom() > 1.2);
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);
}

#[test]
fn palette_quit_overlay_resume_and_window_state_persistence() {
    let mut app = demo_app();

    // 1. Quit is directly searchable and executable in Action Palette (dirty-checked).
    app.studio(StudioCommand::OpenPalette).unwrap();
    app.press_keys([crate::KeyStep::text("quit cad")]).unwrap();
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .unwrap();
    // Clean project quits cleanly via Outcome::quit (verify via handle_key directly).
    let mut clean_app = demo_app();
    clean_app.studio(StudioCommand::OpenPalette).unwrap();
    clean_app
        .press_keys([crate::KeyStep::text("quit cad")])
        .unwrap();
    let pv = clean_app
        .projection(&Default::default())
        .palette()
        .expect("palette open");
    assert!(
        pv.items.iter().any(|i| i.label == "Quit Cadence"),
        "Quit Cadence must appear in Action Palette"
    );
    let out = clean_app
        .key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .unwrap();
    assert!(out.quit, "clean project quits immediately from Palette");

    // Dirty project prompts Confirm::Quit instead of quitting silently.
    let mut dirty_app = demo_app();
    dirty_app
        .author(crate::ScoreEdit::SetTempo { bpm: 130.0 })
        .unwrap();
    assert!(dirty_app.document().dirty());
    dirty_app.studio(StudioCommand::OpenPalette).unwrap();
    dirty_app
        .press_keys([crate::KeyStep::text("quit cad")])
        .unwrap();
    let out = dirty_app
        .key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .unwrap();
    assert!(!out.quit, "dirty project must confirm before quitting");
    assert!(dirty_app
        .projection(&Default::default())
        .confirm_prompt()
        .is_some());

    // 2. Opening Help from Jam restores JAM workspace mode on Esc.
    let mut resume_app = demo_app();
    resume_app.press_keys(["Ctrl+j"]).unwrap();
    assert_eq!(resume_app.bindings().mode_name(), "JAM");
    resume_app.press_keys(["?"]).unwrap();
    assert_eq!(resume_app.bindings().mode_name(), "HELP");
    resume_app
        .key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
        .unwrap();
    assert_eq!(
        resume_app.bindings().mode_name(),
        "JAM",
        "Esc in Help must resume JAM when opened from Jam"
    );

    // 3. Derived node chips always indicate active source chip without Tabbing.
    let derived = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.body.sources().len() >= 2)
        .expect("derived node with >=2 sources")
        .id;
    app.view(crate::ViewOp::SelectNode { node: derived })
        .unwrap();
    let snap = AudioSnapshot::default();
    let fv0 = app.frame_view(&snap, "silent");
    let chips0 = fv0
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) if p.focused => Some(p.sources.clone()),
            _ => None,
        })
        .expect("focused derived pattern");
    assert!(chips0[0].selected && !chips0[1].selected);
    app.view(crate::Cursor::Source(1)).unwrap();
    let fv1 = app.frame_view(&snap, "silent");
    let chips1 = fv1
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) if p.focused => Some(p.sources.clone()),
            _ => None,
        })
        .expect("focused derived pattern");
    assert!(!chips1[0].selected && chips1[1].selected);

    // 4. Window state persists cleanly via MemoryHostIo when config persistence is active.
    let mem_io = std::sync::Arc::new(crate::MemoryHostIo::new("/workspace"));
    let mut win_app = App::with_host_io(
        Project::empty(),
        Default::default(),
        crate::DocumentPath::Opened("win_test.json".into()),
        cadence_core::sampler::SampleLibrary::empty_virtual("/workspace".into()),
        std::sync::Arc::clone(&mem_io) as std::sync::Arc<dyn crate::HostIo>,
    )
    .unwrap();
    win_app
        .apply_config(cadence_core::config::UserConfig::default())
        .unwrap();
    win_app.persist_window_state(1680, 1050, true, false);
    let saved = mem_io.saved_config().expect("config saved to MemoryHostIo");
    assert_eq!(saved.window_width, Some(1680));
    assert_eq!(saved.window_height, Some(1050));
    assert!(saved.window_maximized);
    assert!(!saved.window_fullscreen);

    // 5. Public request_quit() (used by OS window close & Cmd+Q/W):
    //    - Clean project quits immediately.
    let clean_out = win_app.studio(crate::StudioCommand::Quit).unwrap();
    assert!(clean_out.quit, "clean project closes immediately");

    //    - Dirty project (even with Help open!) dismisses Help, surfaces Confirm on top,
    //      and `s` saves & quits cleanly to MemoryHostIo.
    win_app
        .author(crate::ScoreEdit::SetTempo { bpm: 132.0 })
        .unwrap();
    win_app.studio(StudioCommand::HELP).unwrap();
    assert!(win_app.editor().show_help());
    let dirty_out = win_app.studio(crate::StudioCommand::Quit).unwrap();
    assert!(
        !dirty_out.quit,
        "dirty close must prompt instead of exiting"
    );
    assert!(!win_app.editor().show_help());
    let fv_confirm = win_app.frame_view(&AudioSnapshot::default(), "silent");
    assert!(
        matches!(fv_confirm.overlay, Some(OverlayView::Confirm { .. })),
        "Confirm overlay must take top priority over all other overlays"
    );
    let save_quit_out = win_app
        .key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE))
        .unwrap();
    assert!(save_quit_out.quit, "`s` in dirty quit prompt saves & quits");
    assert!(!win_app.document().dirty());
    assert!(
        mem_io.saved_document("win_test.json").is_some(),
        "saved project must exist on disk/io after save & quit"
    );
}

#[test]
fn frame_view_builds_every_deck_family_and_overlays() {
    let mut app = demo_app();
    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        step_fraction: 0.5,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };

    // Evaluated Overview & Roll views
    app.view(crate::ViewOp::SetArrangeView {
        view: crate::ArrangeView::Overview,
    })
    .unwrap();
    let fv_over = app.frame_view(&snap, "silent");
    let arr = fv_over
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .unwrap();
    assert!(arr.evaluated.as_ref().is_some_and(|e| !e.notes.is_empty()));

    // Pattern deck
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    let fv_pat = app.frame_view(&snap, "silent");
    let pat = fv_pat
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert!(!pat.empty);

    // Mixer deck
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let fv_mix = app.frame_view(&snap, "silent");
    let mix = fv_mix
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .unwrap();
    assert!(!mix.racks.is_empty());

    // Sound Rack lens (active-tab payload for Panel, Patchbay, and Zones)
    let rack_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .expect("selected voice rack");
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let fv_rack = app.frame_view(&snap, "silent");
    let rack_view = fv_rack
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(r) => Some(r.as_ref()),
            _ => None,
        })
        .unwrap();
    assert!(!rack_view.controls.is_empty());
    match &rack_view.visual {
        RackLensVisualView::Voice(voice) => {
            assert_eq!(voice.active_tab, RackTab::Panel);
            assert_eq!(voice.tabs.len(), 3);
            assert!(!voice.modules.is_empty());
            assert!(voice.zones.is_empty());
            assert!(voice.patchbay.nodes.is_empty());
            assert_eq!(voice.patchbay.feedback_badge, "z-1");
            match &voice.visual {
                ModuleVisualView::PinnedOverview {
                    osc_curve,
                    filter_curve,
                    env_curve,
                    ..
                } => {
                    assert_eq!(osc_curve.len(), 96);
                    assert_eq!(filter_curve.len(), 96);
                    assert_eq!(env_curve.len(), instrument::RACK_ENV_POINTS);
                }
                ModuleVisualView::Vco { curve, .. } => assert!(!curve.is_empty()),
                _ => {}
            }
        }
        other => panic!("expected Voice Rack visual, got {other:?}"),
    }
    app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
        .unwrap();
    let fv_pb = app.frame_view(&snap, "silent");
    match &fv_pb
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(r) => Some(r.as_ref()),
            _ => None,
        })
        .unwrap()
        .visual
    {
        RackLensVisualView::Voice(voice) => {
            assert_eq!(voice.active_tab, RackTab::Patchbay);
            assert_eq!(voice.patchbay.columns.len(), 4);
            assert!(!voice.patchbay.nodes.is_empty());
            assert_eq!(voice.patchbay.feedback_badge, "z-1");
            assert!(voice.zones.is_empty());
        }
        other => panic!("expected Voice Rack visual, got {other:?}"),
    }
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    let fv_zones = app.frame_view(&snap, "silent");
    match &fv_zones
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(r) => Some(r.as_ref()),
            _ => None,
        })
        .unwrap()
        .visual
    {
        RackLensVisualView::Voice(voice) => {
            assert_eq!(voice.active_tab, RackTab::Zones);
            assert!(!voice.zones.is_empty());
            assert!(voice.patchbay.nodes.is_empty());
        }
        other => panic!("expected Voice Rack visual, got {other:?}"),
    }

    // Help overlay
    app.studio(StudioCommand::HELP).unwrap();
    let fv_help = app.frame_view(&snap, "silent");
    assert!(matches!(fv_help.overlay, Some(OverlayView::Help { .. })));
}

#[test]
fn node_algebra_graph_deck_and_instrument_navigation() {
    use cadence_core::material::{ArpMode, NodeBody, TransformOp};
    use cadence_core::music::{ChordTone, NoteEvent, Pitch};

    let mut app = demo_app();
    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 8,
        step_fraction: 0.25,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };

    // Sparse Notes node projects fractional sub-step events and chords.
    let chord_ev = NoteEvent::midi(3, 60)
        .with_chord(vec![
            ChordTone {
                pitch: Pitch::Midi(64),
                velocity: Velocity::new(0.8).unwrap(),
                gate: NoteGate::new(0.75).unwrap(),
            },
            ChordTone {
                pitch: Pitch::Midi(67),
                velocity: Velocity::new(0.8).unwrap(),
                gate: NoteGate::new(0.75).unwrap(),
            },
        ])
        .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("Hook".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![
                NoteEvent::midi(0, 60),
                NoteEvent::midi(1, 64),
                NoteEvent::midi(1, 67).with_offset(0.5).unwrap(),
                chord_ev,
            ],
        },
    })
    .unwrap();
    let hook_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("Hook"))
        .unwrap()
        .id;
    app.view(crate::ViewOp::SelectNode { node: hook_id })
        .unwrap();
    let fv = app.frame_view(&snap, "silent");
    let pat = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("pattern deck");
    match &pat.content {
        PatternContentView::Notes { sub_notes, .. } => {
            assert!(
                sub_notes.iter().any(|n| n.offset > 0.4),
                "Sub-step NoteEvent must produce fractional sub-step notes"
            );
        }
        other => panic!("expected Notes content, got {other:?}"),
    }

    // Euclidean and derived algebra nodes
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("Tresillo".into()),
        body: NodeBody::Euclidean {
            pulses: 3,
            steps: 8,
            rotation: 0,
        },
    })
    .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("ArpHook".into()),
        body: NodeBody::Apply {
            op: TransformOp::Arp {
                mode: ArpMode::UpDown,
                rate: 2,
            },
            bypassed: false,
            main: hook_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("SwungHook".into()),
        body: NodeBody::Apply {
            op: TransformOp::Swing { amount: 0.20 },
            bypassed: false,
            main: hook_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("RollHook".into()),
        body: NodeBody::Apply {
            op: TransformOp::Ratchet { count: 3 },
            bypassed: false,
            main: hook_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("FastHook".into()),
        body: NodeBody::Apply {
            op: TransformOp::TimeScale { num: 3, den: 2 },
            bypassed: false,
            main: hook_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("BassFold".into()),
        body: NodeBody::Apply {
            op: TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 48,
            },
            bypassed: false,
            main: hook_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("RevHook".into()),
        body: NodeBody::Apply {
            op: TransformOp::Reverse,
            bypassed: false,
            main: hook_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    let rev_hook_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("RevHook"))
        .unwrap()
        .id;
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("EveryHook".into()),
        body: NodeBody::Apply {
            op: TransformOp::Every { interval: 4 },
            bypassed: false,
            main: hook_id,
            side: vec![rev_hook_id],
        },
    })
    .unwrap();

    // Signal Graph deck: 5 columns; pointer selection + Enter jumps directly into the selected deck!
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    assert!(app.editor().graph_focused());
    let fv_g = app.frame_view(&snap, "silent");
    let graph = fv_g
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .expect("graph deck");
    assert_eq!(graph.columns.len(), 5);
    assert!(!graph.edges.is_empty());
    assert!(graph.edges.iter().any(|e| e.highlighted));

    // Select Voice Racks column (col 3) via PointerOp and open -> opens Sound Rack lens!
    app.pointer_lens(crate::pointer::focused_test_source(&app).graph(
        crate::pointer::GraphOp::SelectNode {
            col: 3,
            row: 0,
            open: true,
        },
    ))
    .unwrap();
    assert!(app
        .layout()
        .focused()
        .is_some_and(|d| d.kind == DeckKind::Rack));
}

#[test]
fn loop_clear_tabbed_help_and_settings_modal() {
    let mut app = demo_app();
    let snap = AudioSnapshot::default();

    // 1. Loop Section via `T -> E`, then clear via `T -> X` and `Action::ClearLoop`.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.press_keys(["t", "e"]).unwrap();
    assert!(app.playback().loop_region().is_some());
    app.press_keys(["t", "x"]).unwrap();
    assert_eq!(app.playback().loop_region(), None);

    app.press_keys(["t", "e"]).unwrap();
    assert!(app.playback().loop_region().is_some());
    app.live(crate::LoopChange::Clear).unwrap();
    assert_eq!(app.playback().loop_region(), None);

    // 2. Tabbed + `/` searchable Help dialog (`?`)
    app.press_keys(["?"]).unwrap();
    let fv_all = app.frame_view(&snap, "silent");
    let total = match &fv_all.overlay {
        Some(OverlayView::Help(h)) => h.entries.len(),
        other => panic!("expected Help overlay, got {other:?}"),
    };
    assert!(total >= 20);
    app.press_keys(["Right"]).unwrap(); // Navigate tab
    let fv_tab = app.frame_view(&snap, "silent");
    let tab_count = match &fv_tab.overlay {
        Some(OverlayView::Help(h)) => {
            assert_eq!(h.active_tab, 1);
            h.entries.len()
        }
        other => panic!("expected Help overlay, got {other:?}"),
    };
    assert!(tab_count < total);
    app.press_keys([
        crate::KeyStep::text("/euclid"),
        crate::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let fv_search = app.frame_view(&snap, "silent");
    match &fv_search.overlay {
        Some(OverlayView::Help(h)) => {
            assert_eq!(h.query, "euclid");
            assert!(!h.entries.is_empty());
            assert!(h.entries.len() <= 4);
        }
        other => panic!("expected Help overlay, got {other:?}"),
    }
    app.press_keys(["Esc", "Esc"]).unwrap();

    // 3. Settings modal (`Ctrl+,`) switches live theme via `Right` & updates chrome.theme!
    app.press_keys(["Ctrl+,"]).unwrap();
    let fv_set = app.frame_view(&snap, "silent");
    assert!(matches!(fv_set.overlay, Some(OverlayView::Settings(_))));
    assert_eq!(
        fv_set.chrome.theme,
        cadence_core::config::ThemeId::CadenceDark
    );
    app.press_keys(["Right"]).unwrap();
    let fv_neon = app.frame_view(&snap, "silent");
    assert_eq!(
        fv_neon.chrome.theme,
        cadence_core::config::ThemeId::MidnightNeon
    );
    app.press_keys(["Right", "Esc"]).unwrap();
    let fv_light = app.frame_view(&snap, "silent");
    assert_eq!(
        fv_light.chrome.theme,
        cadence_core::config::ThemeId::StudioLight
    );
}

#[test]
fn rack_module_visual_curves_match_core_dsp_and_phase_bounds() {
    use cadence_core::dsp::{
        drive_transfer_sample, eval_modular_env_curve, filter_mix_magnitude_db,
        lofi_transfer_sample, norm_to_log, resonator_mode_descriptors,
    };
    use cadence_core::material::Edit;
    use cadence_core::rack::{
        DriveModule, EnvModule, FilterMode, FilterModule, InPort, LoFiModule, ModuleKind,
        PatchCable, PitchTracking, RackModule, RackPatch, ResonatorMode, ResonatorModule,
        TriggerMode, VcoModule, Waveform,
    };

    // Build a Rack with VCO A (Saw), VCO B (Saw), Filter (AcidLowPass), Env (Gate), Drive, and LoFi.
    let mut rack = RackPatch::default_synth();
    rack.clear_panel_pins();

    let vco_a = VcoModule {
        waveform: Waveform::Saw,
        ..Default::default()
    };
    let vco_b = VcoModule {
        waveform: Waveform::Saw,
        ..Default::default()
    };
    let filt = FilterModule {
        mode: FilterMode::AcidLowPass,
        cutoff_hz: 1_200.0,
        resonance: 0.72,
        mix: 0.85,
        ..FilterModule::default()
    };
    let env = EnvModule {
        attack_ms: 8.0,
        decay_ms: 220.0,
        sustain: 0.55,
        release_ms: 320.0,
        trigger_mode: TriggerMode::Gate,
        ..EnvModule::default()
    };
    let drive = DriveModule {
        drive: 0.65,
        asymmetry: 0.2,
        mix: 0.9,
        ..DriveModule::default()
    };
    let lofi = LoFiModule {
        bits: 6.0,
        rate_hz: 8_000.0,
        mix: 1.0,
    };
    let res = ResonatorModule {
        mode: ResonatorMode::Plate,
        pitch_tracking: PitchTracking::Fixed,
        fixed_hz: 520.0,
        structure: 0.5,
        decay_ms: 1_200.0,
        brightness: 0.72,
        position: 0.58,
        mix: 0.85,
        ..ResonatorModule::default()
    };
    rack.try_edit_zone_at(0, |z| {
        z.replace_graph(
            vec![
                RackModule::new(1, "VCO A", ModuleKind::Vco(vco_a)),
                RackModule::new(2, "VCO B", ModuleKind::Vco(vco_b)),
                RackModule::new(3, "Filter", ModuleKind::Filter(filt)),
                RackModule::new(4, "Amp Env", ModuleKind::Env(env)),
                RackModule::new(5, "Drive", ModuleKind::Drive(drive)),
                RackModule::new(6, "LoFi", ModuleKind::LoFi(lofi)),
                RackModule::new(8, "Plate Res", ModuleKind::Resonator(res)),
                RackModule::new(7, "Out", ModuleKind::Out(Default::default())),
            ],
            vec![
                PatchCable::new(1, 1, 3, InPort::In, 1.0),
                PatchCable::new(2, 3, 5, InPort::In, 1.0),
                PatchCable::new(3, 5, 6, InPort::In, 1.0),
                PatchCable::new(4, 6, 8, InPort::In, 1.0),
                PatchCable::new(6, 8, 7, InPort::In, 1.0),
                PatchCable::new(5, 4, 7, InPort::Cv, 1.0),
            ],
        )
    })
    .unwrap();

    let mut proj = Project::demo();
    let rack_id = proj.voice_racks().next().unwrap().id;
    proj.apply(Edit::UpdateRackVoice {
        id: rack_id,
        voice: rack.clone(),
    })
    .unwrap();
    let mut app = App::new_in_memory(proj, "rack-vis.json".into()).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let snap = AudioSnapshot {
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };

    let get_visual = |app: &mut App, mod_id: u16| {
        crate::pointer::select_module(app, rack_id, mod_id);
        match app
            .frame_view(&snap, "silent")
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Rack(r) => Some(r.visual),
                _ => None,
            })
            .unwrap()
        {
            RackLensVisualView::Voice(v) => v.visual,
            other => panic!("expected Voice Rack visual, got {other:?}"),
        }
    };

    // 1. VCO A Saw has NO right-edge wrap spike.
    match get_visual(&mut app, 1) {
        ModuleVisualView::Vco {
            curve, fm_active, ..
        } => {
            assert!(!fm_active);
            assert_eq!(curve.len(), 96);
            assert!((curve[0] - (-1.0)).abs() < 1e-5);
            assert!(
                *curve.last().unwrap() > 0.90,
                "Saw right edge must NOT wrap back to -1.0, got {}",
                curve.last().unwrap()
            );
            assert!(curve[95] > curve[94]);
        }
        other => panic!("expected Vco visual, got {other:?}"),
    }

    // 2. Filter curve matches cadence_core::dsp::filter_mix_magnitude_db with zero drift.
    match get_visual(&mut app, 3) {
        ModuleVisualView::Filter { curve, .. } => {
            let high_hz = 20_000.0_f32;
            for (i, &db) in curve.iter().enumerate() {
                let x = i as f32 / (curve.len() - 1) as f32;
                let f = norm_to_log(x, 20.0, high_hz);
                let expected = filter_mix_magnitude_db(
                    filt.mode,
                    filt.cutoff_hz,
                    filt.resonance,
                    filt.mix,
                    f64::from(f),
                    48_000.0,
                )
                .clamp(-48.0, 18.0) as f32;
                assert!(
                    (db - expected).abs() < 1e-4,
                    "Rack filter curve drift at i={i}: view={db} vs dsp={expected}"
                );
            }
        }
        other => panic!("expected Filter visual, got {other:?}"),
    }

    // 3. Env matches cadence_core::dsp::eval_modular_env_curve exactly.
    match get_visual(&mut app, 4) {
        ModuleVisualView::Env { curve, .. } => {
            let expected = eval_modular_env_curve(env.to_dsp_params(), instrument::RACK_ENV_POINTS);
            assert_eq!(curve, expected);
        }
        other => panic!("expected Env visual, got {other:?}"),
    }

    // 4. Drive & LoFi transfer curves match core DSP SPOTs exactly.
    match get_visual(&mut app, 5) {
        ModuleVisualView::Drive { transfer_curve, .. } => {
            let dp = drive.to_drive_patch();
            for (i, &y) in transfer_curve.iter().enumerate() {
                let x = (i as f32 / (transfer_curve.len() - 1) as f32) * 2.0 - 1.0;
                let expected = drive_transfer_sample(x, &dp).clamp(-1.5, 1.5);
                assert!((y - expected).abs() < 1e-5);
            }
        }
        other => panic!("expected Drive visual, got {other:?}"),
    }
    match get_visual(&mut app, 6) {
        ModuleVisualView::LoFi { transfer_curve, .. } => {
            for (i, &y) in transfer_curve.iter().enumerate() {
                let x = (i as f32 / (transfer_curve.len() - 1) as f32) * 2.0 - 1.0;
                let expected = lofi_transfer_sample(x, lofi.bits, lofi.mix).clamp(-1.2, 1.2);
                assert!((y - expected).abs() < 1e-5);
            }
        }
        other => panic!("expected LoFi visual, got {other:?}"),
    }
    match get_visual(&mut app, 8) {
        ModuleVisualView::Resonator {
            mode_label,
            base_hz,
            modes,
            ..
        } => {
            assert_eq!(mode_label, "Plate");
            assert!((base_hz - 520.0).abs() < 1e-3);
            let descs = resonator_mode_descriptors(
                res.mode,
                f64::from(res.fixed_hz),
                res.structure,
                res.decay_ms,
                res.brightness,
                res.position,
                48_000.0,
            );
            let active_count = descs.iter().filter(|d| d.active && d.gain > 0.0).count();
            assert_eq!(modes.len(), active_count);
            assert!(modes.iter().all(|(x, h, d)| {
                (0.0..=1.0).contains(x) && (0.0..=1.0).contains(h) && (0.0..=1.0).contains(d)
            }));
        }
        other => panic!("expected Resonator visual, got {other:?}"),
    }

    // 5. Patched FM (`VCO B -> VCO A.FmIn`) distinguishes 48st (16:1) vs 36st (8:1) and -36st vs -24st,
    //    and VCO phase_deg shifts waveform start (90° Triangle -> 0.0 rising, 180° -> +1.0 peak).
    let sample_fm = |semi: f32| {
        let mut r = rack.clone();
        r.try_edit_zone_at(0, |z| {
            z.update_module_kind(1, |kind| {
                if let ModuleKind::Vco(v) = kind {
                    v.waveform = Waveform::Sine;
                }
            })?;
            z.update_module_kind(2, |kind| {
                if let ModuleKind::Vco(v) = kind {
                    v.waveform = Waveform::Sine;
                    v.tune_semitones = semi;
                }
            })?;
            z.add_cable(PatchCable::new(9, 2, 1, InPort::FmIn, 0.65))
        })
        .unwrap();
        let mut p = Project::demo();
        p.apply(Edit::UpdateRackVoice {
            id: rack_id,
            voice: r,
        })
        .unwrap();
        let mut a = App::new_in_memory(p, "fm.json".into()).unwrap();
        a.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        crate::pointer::select_module(&mut a, rack_id, 1);
        match a
            .frame_view(&snap, "silent")
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Rack(rv) => Some(rv.visual),
                _ => None,
            })
            .unwrap()
        {
            RackLensVisualView::Voice(rv) => match rv.visual {
                ModuleVisualView::Vco {
                    curve, fm_active, ..
                } => {
                    assert!(fm_active);
                    curve
                }
                other => panic!("expected Vco, got {other:?}"),
            },
            other => panic!("expected Voice Rack, got {other:?}"),
        }
    };
    let fm_hi_8x = sample_fm(36.0);
    let fm_hi_16x = sample_fm(48.0);
    let fm_lo_qtr = sample_fm(-24.0);
    let fm_lo_eighth = sample_fm(-36.0);
    assert_ne!(fm_hi_8x, fm_hi_16x, "48 st (16:1) FM must not clamp to 8:1");
    assert_ne!(
        fm_lo_qtr, fm_lo_eighth,
        "-36 st (1:8) FM must not clamp to 1:4"
    );
    assert!(fm_hi_16x
        .iter()
        .chain(fm_lo_eighth.iter())
        .all(|v| v.is_finite() && (-1.2..=1.2).contains(v)));

    // Phase offset check (Triangle shares sin(2πφ) phase: 0°→0 rising, 90°→+1, 180°→0 falling)
    let mut r_ph = rack;
    r_ph.try_edit_zone_at(0, |z| {
        z.update_module_kind(1, |kind| {
            if let ModuleKind::Vco(v) = kind {
                v.waveform = Waveform::Triangle;
                v.phase_deg = 0.0;
            }
        })?;
        z.update_module_kind(2, |kind| {
            if let ModuleKind::Vco(v) = kind {
                v.waveform = Waveform::Triangle;
                v.phase_deg = 90.0;
            }
        })
    })
    .unwrap();
    let mut p_ph = Project::demo();
    p_ph.apply(Edit::UpdateRackVoice {
        id: rack_id,
        voice: r_ph,
    })
    .unwrap();
    let mut a_ph = App::new_in_memory(p_ph, "ph.json".into()).unwrap();
    a_ph.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    match get_visual(&mut a_ph, 1) {
        ModuleVisualView::Vco { curve, .. } => {
            assert!(
                curve[0].abs() < 1e-5 && curve[1] > curve[0],
                "0° Triangle must start at 0.0 rising: {:?}",
                &curve[..4]
            );
        }
        other => panic!("expected Vco, got {other:?}"),
    }
    match get_visual(&mut a_ph, 2) {
        ModuleVisualView::Vco { curve, .. } => {
            assert!(
                (curve[0] - 1.0).abs() < 1e-5 && curve[1] < curve[0],
                "90° Triangle must start at +1.0 falling: {:?}",
                &curve[..4]
            );
        }
        other => panic!("expected Vco, got {other:?}"),
    }
}

#[test]
fn float_metering_projects_chrome_mixer_gr_and_output_views() {
    use cadence_core::mixer::{CompressorPatch, EffectDevice, EffectKind, LimiterPatch};

    let mut project = Project::demo();
    let r0_id = project.racks[0].id;
    let comp_id = project.max_id() + 1;
    let lim_id = project.max_id() + 2;
    project.racks[0].chain.push(EffectDevice {
        id: comp_id,
        name: "Strip Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch::default()),
    });
    project.master.chain.push(EffectDevice {
        id: lim_id,
        name: "Master Lim".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch::default()),
    });

    let mut app = App::new_in_memory(project, "demo.json".into()).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();

    let mut snap = AudioSnapshot {
        playing: true,
        sample_rate: 48_000,
        peak_left: 0.92,
        peak_right: 0.89,
        rack_meters: vec![
            RackMeter {
                rack: RackRef::Master,
                input_peak: [1.35, 1.28],
                input_peak_hold: [1.50, 1.42],
                output_peak: [0.92, 0.89],
                output_peak_hold: [0.96, 0.94],
                hot: true,
                clipped: false,
                ..RackMeter::default()
            },
            RackMeter {
                rack: RackRef::Rack(r0_id),
                input_peak: [1.48, 1.40],
                input_peak_hold: [1.62, 1.54],
                output_peak: [0.74, 0.70],
                output_peak_hold: [0.81, 0.77],
                hot: true,
                clipped: false,
                ..RackMeter::default()
            },
        ],
        ..AudioSnapshot::default()
    };
    snap.set_effect_meter(comp_id, 4.3, 6.8);
    snap.set_effect_meter(lim_id, 2.9, 5.1);

    app.view(crate::ViewOp::set_monitor(true)).unwrap();
    let fv = app.frame_view(&snap, "CoreAudio 48 kHz");
    assert!(fv.chrome.master_hot && !fv.chrome.master_clipped);

    let mixer = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .expect("MixerDeckView");
    let strip0 = mixer
        .racks
        .iter()
        .find(|c| c.rack == RackRef::Rack(r0_id))
        .expect("r0 strip");
    assert_eq!(strip0.gr_tag, Some("CMP"));
    assert!((strip0.gr_db - 4.3).abs() < 1e-4);
    assert!((strip0.gr_hold_db - 6.8).abs() < 1e-4);
    assert!(strip0.meter.is_some_and(|m| m.hot && !m.clipped));

    let master_strip = mixer
        .racks
        .iter()
        .find(|c| c.rack == RackRef::Master)
        .expect("master strip");
    assert_eq!(master_strip.gr_tag, Some("LIM"));
    assert!((master_strip.gr_db - 2.9).abs() < 1e-4);
    assert!((master_strip.gr_hold_db - 5.1).abs() < 1e-4);

    let out = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Output(o) => Some(o),
            _ => None,
        })
        .expect("OutputDeckView");
    assert!(out.hot && !out.clipped);
    assert_eq!(out.input_left, Some(1.35));
    assert_eq!(out.input_hold_left, Some(1.50));
    assert_eq!(out.hold_left, Some(0.96));
    assert_eq!(out.master_gr_tag, Some("LIM"));
    assert!((out.master_gr_db - 2.9).abs() < 1e-4);
    assert!((out.master_gr_hold_db - 5.1).abs() < 1e-4);
}

#[test]
fn macro_bindings_project_live_curves_across_rack_effect_mixer_and_loop_wrap() {
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::{Modulation, Node, NodeBody, ValuePoint, ValueUnit};
    use cadence_core::mixer::{EffectDevice, EffectKind, EffectParam, FilterPatch, OutParam};
    use cadence_core::params::{ParamRef, ValueMode};
    use cadence_core::rack::{FilterMode, ModuleKind, ModuleParam};

    let mut project = Project::demo();
    // Pick the first Voice Rack that contains a Filter module.
    let (synth_id, zone_id, filter_mod_id) = project
        .voice_racks()
        .find_map(|r| {
            let z = r.voice_patch()?.first_zone();
            let fm = z
                .modules()
                .iter()
                .find(|m| matches!(m.kind, ModuleKind::Filter(_)))?;
            Some((r.id, z.id(), fm.id))
        })
        .expect("demo voice rack with Filter module");
    let r0_id = project.racks[0].id;
    let r0_ref = RackRef::Rack(r0_id);
    project.racks[0].set_out_gain(0.8).unwrap();
    project.racks[0].set_out_pan(0.0).unwrap();

    // Add a Filter effect on r0.
    let filt_id = project.max_id() + 1;
    project.racks[0].chain.push(EffectDevice {
        id: filt_id,
        name: "Macro Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            mode: FilterMode::LowPass,
            cutoff_hz: 400.0,
            resonance: 0.1,
            mix: 1.0,
            ..FilterPatch::default()
        }),
    });

    // Baseline static Rack Filter view before any Macro bindings.
    let mut base_app = App::new_in_memory(project.clone(), "demo.json".into()).unwrap();
    base_app
        .studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    crate::pointer::select_module(&mut base_app, synth_id, filter_mod_id);
    let base_snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        step_fraction: 0.5,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let base_filter_curve = match base_app
        .frame_view(&base_snap, "silent")
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Rack(r) => Some(r.visual),
            _ => None,
        })
        .unwrap()
    {
        RackLensVisualView::Voice(r) => match r.visual {
            ModuleVisualView::Filter {
                curve,
                mod_cutoff_norm,
                ..
            } => {
                assert!(mod_cutoff_norm.is_none());
                curve
            }
            other => panic!("expected Filter module visual, got {other:?}"),
        },
        other => panic!("expected Voice Rack visual, got {other:?}"),
    };

    // Static Macro M1 drives Rack Filter Mode -> HighPass, Cutoff -> high, Resonance -> 0.85,
    // plus Mixer Gain -> 0.5, Pan -> R100, and Insert Filter Cutoff -> high!
    let hp_norm = FilterMode::HighPass.to_index() as f32 / (FilterMode::ALL.len() - 1) as f32;
    project.macros.push(MacroControl {
        index: 0,
        name: "Tone".into(),
        value: 1.0,
        bindings: vec![
            MacroBinding {
                target: ParamRef::Module {
                    rack: synth_id,
                    zone: zone_id,
                    module: filter_mod_id,
                    param: ModuleParam::Cutoff,
                },
                min: 0.2,
                max: 0.9,
            },
            MacroBinding {
                target: ParamRef::Module {
                    rack: synth_id,
                    zone: zone_id,
                    module: filter_mod_id,
                    param: ModuleParam::Resonance,
                },
                min: 0.0,
                max: 0.85,
            },
            MacroBinding {
                target: ParamRef::Module {
                    rack: synth_id,
                    zone: zone_id,
                    module: filter_mod_id,
                    param: ModuleParam::FilterMode,
                },
                min: hp_norm,
                max: hp_norm,
            },
            MacroBinding {
                target: ParamRef::Out {
                    rack: r0_ref,
                    param: OutParam::Gain,
                },
                min: 0.0,
                max: 0.5,
            },
            MacroBinding {
                target: ParamRef::Out {
                    rack: r0_ref,
                    param: OutParam::Pan,
                },
                min: 0.5,
                max: 1.0,
            },
            MacroBinding {
                target: ParamRef::Effect {
                    device: filt_id,
                    param: EffectParam::Cutoff,
                },
                min: 0.1,
                max: 0.95,
            },
        ],
    });

    let mut app = App::new_in_memory(project.clone(), "demo.json".into()).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    crate::pointer::select_module(&mut app, synth_id, filter_mod_id);
    let fv_rack = app.frame_view(&base_snap, "silent");
    match fv_rack
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(r) => Some(&r.visual),
            _ => None,
        })
        .unwrap()
    {
        RackLensVisualView::Voice(r) => match &r.visual {
            ModuleVisualView::Filter {
                label,
                curve,
                mod_cutoff_norm,
                ..
            } => {
                assert!(
                    label.contains(FilterMode::HighPass.label()),
                    "static Macro FilterMode must update Filter label, got {label}"
                );
                assert!(
                    mod_cutoff_norm.is_some(),
                    "static Macro Cutoff must set mod_cutoff_norm"
                );
                assert_ne!(
                    *curve, base_filter_curve,
                    "Macro-driven Cutoff/Resonance/FilterMode must move Filter curve"
                );
            }
            other => panic!("expected Filter module visual, got {other:?}"),
        },
        other => panic!("expected Voice Rack visual, got {other:?}"),
    }

    // Mixer view reflects Macro Gain & Pan!
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let fv_mix = app.frame_view(&base_snap, "silent");
    let mix = fv_mix
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let r0_strip = mix.racks.iter().find(|c| c.rack == r0_ref).unwrap();
    assert!(
        (r0_strip.effective_gain.unwrap() - cadence_core::dsp::norm_to_channel_gain(0.5)).abs()
            < 1e-3
    );
    assert!(r0_strip.effective_gain_db.is_some());
    assert!(r0_strip.effective_pan.unwrap() > 0.95);
    assert!(r0_strip
        .pan_modulators
        .iter()
        .any(|m| m.contains("M1 Tone")));

    // Effect view reflects Macro Cutoff!
    app.studio(StudioCommand::OpenEffect(filt_id)).unwrap();
    let fv_fx = app.frame_view(&base_snap, "silent");
    match fv_fx
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Effect(e) => Some(&e.visual),
            _ => None,
        })
        .unwrap()
    {
        EffectVisualView::Filter {
            mod_cutoff_norm,
            mod_cutoff_hz,
            mod_curve_db,
            ..
        } => {
            assert!(mod_cutoff_norm.is_some());
            assert!(mod_cutoff_hz.unwrap() > 8_000.0);
            assert!(mod_curve_db.is_some());
        }
        other => panic!("expected Filter visual, got {other:?}"),
    }

    // Now automate Macro M1 with a 32-step ramp (0.0 at step 0 -> 1.0 at step 16 -> 0.0 at step 32)
    // and loop B01 (steps 0..16). At absolute_step = 20, raw absolute_step would read descending
    // value ~0.75, whereas smooth song_position wraps to song step 4 (ascending value 0.25)!
    let ramp_pat = project.max_id() + 2;
    project.nodes.push(Node::named(
        ramp_pat,
        "Macro Ramp",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 32,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 1.0,
                },
                ValuePoint {
                    step: 31,
                    value: 1.0,
                },
            ],
        },
    ));
    let m_id = project.max_id() + 3;
    project.modulations.push(Modulation {
        id: m_id,
        name: "M1 Ramp".into(),
        node: ramp_pat,
        target: ParamRef::Macro { index: 0 },
    });

    let mut loop_app = App::new_in_memory(project, "demo.json".into()).unwrap();
    loop_app
        .live(crate::LoopChange::Span {
            start: 0,
            length: 16,
        })
        .unwrap();
    loop_app
        .live(crate::LiveOp::Play { playing: true })
        .unwrap();
    assert_eq!(loop_app.playback().playing_loop(), Some((0, 16)));
    loop_app
        .studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    crate::pointer::select_module(&mut loop_app, synth_id, filter_mod_id);
    let snap_looped = AudioSnapshot {
        playing: true,
        absolute_step: 20, // wraps to song step 4 inside 0..16 loop!
        step_fraction: 0.0,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let snap_first_pass = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        step_fraction: 0.0,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let cutoff_at = |s: &AudioSnapshot| match loop_app
        .frame_view(s, "silent")
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Rack(r) => Some(r.visual),
            _ => None,
        })
        .unwrap()
    {
        RackLensVisualView::Voice(r) => match r.visual {
            ModuleVisualView::Filter {
                mod_cutoff_norm, ..
            } => mod_cutoff_norm.expect("modulated cutoff"),
            other => panic!("expected Filter module visual, got {other:?}"),
        },
        other => panic!("expected Voice Rack visual, got {other:?}"),
    };
    assert!(
        (cutoff_at(&snap_looped) - cutoff_at(&snap_first_pass)).abs() < 1e-4,
        "Rack view must use song_position_smooth across loops, not raw absolute_step"
    );
}

#[test]
fn direct_modulation_overrides_macro_and_last_write_wins_matching_compiler() {
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::{Modulation, Node, NodeBody, ValuePoint, ValueUnit};
    use cadence_core::mixer::{EffectDevice, EffectKind, EffectParam, FilterPatch, OutParam};
    use cadence_core::params::{ParamRef, ValueMode};
    use cadence_core::rack::{ModuleKind, ModuleParam};

    let mut project = Project::demo();
    let (synth_id, zone_id, filter_mod_id) = project
        .voice_racks()
        .find_map(|r| {
            let z = r.voice_patch()?.first_zone();
            let fm = z
                .modules()
                .iter()
                .find(|m| matches!(m.kind, ModuleKind::Filter(_)))?;
            Some((r.id, z.id(), fm.id))
        })
        .expect("demo voice rack with Filter module");
    let r0_id = project.racks[0].id;
    let r0_ref = RackRef::Rack(r0_id);
    project.racks[0].set_out_gain(0.8).unwrap();

    let filt_id = project.max_id() + 1;
    project.racks[0].chain.push(EffectDevice {
        id: filt_id,
        name: "Prec Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch::default()),
    });

    let mut next_id = project.max_id() + 2;
    let mut add_const_pat = |name: &str, val: f32| {
        let id = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            id,
            name,
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: val,
                }],
            },
        ));
        id
    };

    let pat_lo = add_const_pat("Lo 0.1", 0.1);
    let pat_mid = add_const_pat("Mid 0.5", 0.5);
    let pat_hi = add_const_pat("Hi 0.9", 0.9);
    let pat_scale = add_const_pat("Scale 0.5", 0.5);

    let mut push_mod = |name: &str, node: cadence_core::material::Id, target: ParamRef| {
        let id = next_id;
        next_id += 1;
        project.modulations.push(Modulation {
            id,
            name: name.into(),
            node,
            target,
        });
    };

    // Direct Filter Cutoff (0.5) must beat automated Macro Cutoff (0.9)!
    push_mod(
        "Direct Cutoff",
        pat_mid,
        ParamRef::Module {
            rack: synth_id,
            zone: zone_id,
            module: filter_mod_id,
            param: ModuleParam::Cutoff,
        },
    );
    // Direct Pan (0.1 -> -0.8) must beat automated Macro Pan (0.9 -> +0.8)!
    push_mod(
        "Direct Pan",
        pat_lo,
        ParamRef::Out {
            rack: r0_ref,
            param: OutParam::Pan,
        },
    );
    // Direct OutGainScale (0.5 scale) MULTIPLIES Macro's OutParam::Gain (0.9 * 0.8 = 0.72 -> 0.36)!
    push_mod(
        "Direct Gain Scale",
        pat_scale,
        ParamRef::Out {
            rack: r0_ref,
            param: OutParam::Gain,
        },
    );
    // Direct Effect Cutoff (0.5) must beat automated Macro Cutoff (0.9)!
    push_mod(
        "Direct Fx",
        pat_mid,
        ParamRef::Effect {
            device: filt_id,
            param: EffectParam::Cutoff,
        },
    );

    // Static M1 (0.2) vs Static M2 (0.7) both bound to Effect Resonance -> higher index M2 (0.7) wins!
    project.macros.push(MacroControl {
        index: 0,
        name: "Low Macro".into(),
        value: 0.2,
        bindings: vec![MacroBinding {
            target: ParamRef::Effect {
                device: filt_id,
                param: EffectParam::Resonance,
            },
            min: 0.0,
            max: 1.0,
        }],
    });
    project.macros.push(MacroControl {
        index: 1,
        name: "High Static".into(),
        value: 0.7,
        bindings: vec![
            MacroBinding {
                target: ParamRef::Effect {
                    device: filt_id,
                    param: EffectParam::Resonance,
                },
                min: 0.0,
                max: 1.0,
            },
            MacroBinding {
                target: ParamRef::Module {
                    rack: synth_id,
                    zone: zone_id,
                    module: filter_mod_id,
                    param: ModuleParam::Resonance,
                },
                min: 0.0,
                max: 1.0,
            },
        ],
    });
    // Automated M3 (index 2, automated to 0.9) binds Filter Cutoff/Resonance, Mixer Pan/Gain, Effect Cutoff
    // and comes AFTER all direct modulations in `project.modulations`.
    project.macros.push(MacroControl {
        index: 2,
        name: "Big Auto".into(),
        value: 0.0,
        bindings: vec![
            MacroBinding {
                target: ParamRef::Module {
                    rack: synth_id,
                    zone: zone_id,
                    module: filter_mod_id,
                    param: ModuleParam::Cutoff,
                },
                min: 0.0,
                max: 1.0,
            },
            MacroBinding {
                target: ParamRef::Module {
                    rack: synth_id,
                    zone: zone_id,
                    module: filter_mod_id,
                    param: ModuleParam::Resonance,
                },
                min: 0.0,
                max: 1.0,
            },
            MacroBinding {
                target: ParamRef::Out {
                    rack: r0_ref,
                    param: OutParam::Pan,
                },
                min: 0.0,
                max: 1.0,
            },
            MacroBinding {
                target: ParamRef::Out {
                    rack: r0_ref,
                    param: OutParam::Gain,
                },
                min: 0.0,
                max: 0.8,
            },
            MacroBinding {
                target: ParamRef::Effect {
                    device: filt_id,
                    param: EffectParam::Cutoff,
                },
                min: 0.0,
                max: 1.0,
            },
        ],
    });
    push_mod("M3 Auto", pat_hi, ParamRef::Macro { index: 2 });

    let mut app = App::new_in_memory(project, "demo.json".into()).unwrap();
    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 2,
        step_fraction: 0.0,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };

    // 1. Macros view: M3 reflects automated value 0.9!
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    let fv_mac = app.frame_view(&snap, "silent");
    let mview = fv_mac
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Macros(m) => Some(m),
            _ => None,
        })
        .unwrap();
    assert!((mview.slots[2].effective_value.unwrap() - 0.9).abs() < 1e-4);

    // 2. Direct Filter Cutoff (0.5) beats automated M3 (0.9);
    //    Automated M3 Filter Resonance (0.9) beats static M2 (0.7);
    //    Higher-index static M2 Effect Resonance (0.7) beats lower-index static M1 (0.2)!
    let qt = app
        .playback()
        .live_query_time(&snap, app.editor().workspace().arrange().step);
    let mut cache = super::live_params::LiveParamCache::for_snapshot(&snap);
    let synth_cutoff = app
        .projection(&Default::default())
        .evaluate_live_param_cached(
            ParamRef::Module {
                rack: synth_id,
                zone: zone_id,
                module: filter_mod_id,
                param: ModuleParam::Cutoff,
            },
            qt,
            &mut cache,
        )
        .unwrap();
    assert!((synth_cutoff - 0.5).abs() < 1e-4);
    let synth_res = app
        .projection(&Default::default())
        .evaluate_live_param_cached(
            ParamRef::Module {
                rack: synth_id,
                zone: zone_id,
                module: filter_mod_id,
                param: ModuleParam::Resonance,
            },
            qt,
            &mut cache,
        )
        .unwrap();
    assert!((synth_res - 0.9).abs() < 1e-4);
    let fx_res = app
        .projection(&Default::default())
        .evaluate_live_param_cached(
            ParamRef::Effect {
                device: filt_id,
                param: EffectParam::Resonance,
            },
            qt,
            &mut cache,
        )
        .unwrap();
    assert!((fx_res - 0.7).abs() < 1e-4);

    // 3. Mixer view: Direct Pan (0.1 -> -0.8) beats automated M3 Pan (0.9 -> +0.8),
    //    and M3 Gain (norm 0.9 * 0.8 = 0.72 -> norm_to_channel_gain(0.72)) * Direct GainScale (0.5)!
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let fv_mix = app.frame_view(&snap, "silent");
    let mix = fv_mix
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let r0_strip = mix.racks.iter().find(|c| c.rack == r0_ref).unwrap();
    assert!((r0_strip.effective_pan.unwrap() - (-0.8)).abs() < 1e-3);
    assert!((r0_strip.automated_gain_scale.unwrap() - 0.5).abs() < 1e-3);
    assert!(
        (r0_strip.effective_gain.unwrap() - cadence_core::dsp::norm_to_channel_gain(0.72) * 0.5)
            .abs()
            < 1e-3
    );

    // 4. Effect view: Direct Filter Cutoff (0.5) beats automated M3 Cutoff (0.9)!
    let fx_cutoff = app
        .projection(&Default::default())
        .evaluate_live_param_cached(
            ParamRef::Effect {
                device: filt_id,
                param: EffectParam::Cutoff,
            },
            qt,
            &mut cache,
        )
        .unwrap();
    assert!((fx_cutoff - 0.5).abs() < 1e-4);
}

#[test]
fn delay_and_drive_modes_have_full_app_symmetry_across_controls_actions_macros_mods_and_midi() {
    use cadence_core::material::{Node, NodeBody, ValuePoint, ValueUnit};
    use cadence_core::midi_map::MidiTarget;
    use cadence_core::mixer::{DelayMode, DriveMode, EffectDevice, EffectKind, EffectParam};
    use cadence_core::params::{ParamRef, ValueMode};

    let mut project = Project::demo();
    let delay_id = project.max_id() + 1;
    let drive_id = delay_id + 1;
    let pat_id = drive_id + 1;
    project.master.chain.clear();
    let mut delay_dev = EffectDevice::delay(delay_id);
    delay_dev.name = "ModeDelay".into();
    let mut drive_dev = EffectDevice::drive(drive_id);
    drive_dev.name = "ModeDrive".into();
    project.master.chain.push(delay_dev);
    project.master.chain.push(drive_dev);
    project.nodes.push(Node::named(
        pat_id,
        "ModeAuto",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 1.0,
            }],
        },
    ));
    project.validate().unwrap();

    let mut app = App::new_in_memory(project, "modes-sym.json".into()).unwrap();
    let snap = AudioSnapshot::default();

    // 1. Delay Effect deck: interactive Mode row, ParamRef parsing/setting, MIDI Learn.
    let delay_mode_addr = ParamRef::Effect {
        device: delay_id,
        param: EffectParam::DelayMode,
    };
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    let ctrls = app.controls().for_detail(Detail::Effect(delay_id));
    assert_eq!(ctrls[0].label, "Mode");
    assert_eq!(ctrls[0].display, "Ping-Pong");
    app.view(crate::Cursor::Control(0)).unwrap();
    assert_eq!(
        app.midi_surface().learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: delay_mode_addr
        })
    );
    let stereo_val = app
        .parameters()
        .parse_param_native(delay_mode_addr, "stereo")
        .unwrap();
    app.author(crate::ParamOp::SetParam {
        address: delay_mode_addr,
        value: stereo_val,
    })
    .unwrap();
    assert!(matches!(
        app.document().project().device(delay_id).unwrap().1.kind,
        EffectKind::Delay(p) if p.mode == DelayMode::Stereo
    ));
    let pp_val = app
        .parameters()
        .parse_param_native(delay_mode_addr, "ping_pong")
        .unwrap();
    app.author(crate::ParamOp::SetParam {
        address: delay_mode_addr,
        value: pp_val,
    })
    .unwrap();
    assert!(matches!(
        app.document().project().device(delay_id).unwrap().1.kind,
        EffectKind::Delay(p) if p.mode == DelayMode::PingPong
    ));

    // 2. Drive Effect deck: interactive Mode row, ParamRef parsing/setting, MIDI Learn.
    let drive_mode_addr = ParamRef::Effect {
        device: drive_id,
        param: EffectParam::DriveMode,
    };
    app.studio(StudioCommand::OpenEffect(drive_id)).unwrap();
    let dctrls = app.controls().for_detail(Detail::Effect(drive_id));
    assert_eq!(dctrls[0].label, "Mode");
    assert_eq!(dctrls[0].display, "Tape");
    app.view(crate::Cursor::Control(0)).unwrap();
    assert_eq!(
        app.midi_surface().learn_target_from_focus().map(|(t, _)| t),
        Some(MidiTarget::Param {
            address: drive_mode_addr
        })
    );
    let hard_val = app
        .parameters()
        .parse_param_native(drive_mode_addr, "hard_clip")
        .unwrap();
    app.author(crate::ParamOp::SetParam {
        address: drive_mode_addr,
        value: hard_val,
    })
    .unwrap();
    assert!(matches!(
        app.document().project().device(drive_id).unwrap().1.kind,
        EffectKind::Drive(p) if p.mode == DriveMode::HardClip
    ));
    let fold_val = app
        .parameters()
        .parse_param_native(drive_mode_addr, "fold")
        .unwrap();
    app.author(crate::ParamOp::SetParam {
        address: drive_mode_addr,
        value: fold_val,
    })
    .unwrap();
    assert!(matches!(
        app.document().project().device(drive_id).unwrap().1.kind,
        EffectKind::Drive(p) if p.mode == DriveMode::Fold
    ));

    // 3. Macro binding drives live DriveVisual mode via live_params!
    app.author(crate::ParamOp::BindMacro {
        index: 0,
        target: drive_mode_addr,
        min: 0.0,
        max: 1.0,
    })
    .unwrap();
    for (val, expected) in [
        (0.0_f32, DriveMode::Tape),
        (0.5, DriveMode::HardClip),
        (1.0, DriveMode::Fold),
    ] {
        app.author(crate::ParamOp::SetMacro {
            index: 0,
            value: val,
        })
        .unwrap();
        let fv_macro = app.frame_view(&snap, "ok");
        let vis = fv_macro
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Effect(e) => Some(&e.visual),
                _ => None,
            })
            .expect("Drive EffectDeckView");
        assert!(
            matches!(vis, EffectVisualView::Drive { mode, .. } if *mode == expected),
            "macro 1 {val} must project DriveMode::{expected:?}, got {vis:?}"
        );
    }

    // 4. Modulation targeting DelayMode drives live DelayVisual mode!
    app.author(crate::ParamOp::AddModulation {
        name: "DelayModeMod".into(),
        target: ParamRef::Effect {
            device: delay_id,
            param: EffectParam::DelayMode,
        },
        node: pat_id,
    })
    .unwrap();
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    let fv_mod = app.frame_view(&snap, "ok");
    let dvis = fv_mod
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Effect(e) => Some(&e.visual),
            _ => None,
        })
        .expect("Delay EffectDeckView");
    assert!(matches!(
        dvis,
        EffectVisualView::Delay {
            mode: DelayMode::Stereo,
            ..
        }
    ));
}

#[test]
fn arrange_and_pattern_zoom_are_monotonic_across_short_and_long_horizons_and_focus_gated() {
    use cadence_core::material::{Node, NodeBody};

    // 1. Short 4-bar and 12-bar songs: `-` at full song stays 100%, `=` zooms in monotonically, `-` returns to 100%.
    for song_bars in [4usize, 12] {
        let mut proj = Project::empty();
        proj.bars = song_bars.try_into().unwrap();
        let mut app = App::new_in_memory(proj, "short-zoom.json".into()).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .score_state()
                .visible_bars(app.document().project()),
            song_bars
        );
        assert!(
            (crate::layout::ScoreLensState::effective_zoom(
                app.document().project().bars.get(),
                app.editor()
                    .workspace()
                    .score_state()
                    .visible_bars(app.document().project())
            ) - 1.0)
                .abs()
                < 1e-6
        );

        app.studio(crate::StudioCommand::ZoomViewOut).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .score_state()
                .visible_bars(app.document().project()),
            song_bars
        );
        assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);
        assert!(
            app.status().contains("100%")
                && app
                    .status()
                    .contains(&format!("full song ({song_bars} bars)")),
            "unexpected full-song zoom status on {song_bars} bars: {}",
            app.status()
        );

        let mut prev_bars = song_bars;
        let mut prev_zoom = app.editor().workspace().score_state().zoom;
        while prev_bars > 1 {
            app.studio(crate::StudioCommand::ZoomViewIn).unwrap();
            let cur_bars = app
                .editor()
                .workspace()
                .score_state()
                .visible_bars(app.document().project());
            assert!(cur_bars < prev_bars, "zoom in must reduce visible bars");
            assert!(
                app.editor().workspace().score_state().zoom > prev_zoom,
                "zoom in must increase zoom factor"
            );
            prev_bars = cur_bars;
            prev_zoom = app.editor().workspace().score_state().zoom;
        }
        assert_eq!(prev_bars, 1);

        while prev_bars < song_bars {
            app.studio(crate::StudioCommand::ZoomViewOut).unwrap();
            let cur_bars = app
                .editor()
                .workspace()
                .score_state()
                .visible_bars(app.document().project());
            assert!(cur_bars > prev_bars, "zoom out must increase visible bars");
            assert!(
                app.editor().workspace().score_state().zoom < prev_zoom,
                "zoom out must decrease zoom factor"
            );
            prev_bars = cur_bars;
            prev_zoom = app.editor().workspace().score_state().zoom;
        }
        assert_eq!(prev_bars, song_bars);
        assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-4);
        assert!(app.status().contains("100%") && app.status().contains("full song"));
    }

    // 2. Long 80-bar and 128-bar songs: zoom out past 64 bars cleanly with accurate status and page_steps.
    for (song_bars, expect_max, expect_full) in [
        (80usize, 80usize, true),
        (128, 128, true),
        (160, 128, false),
    ] {
        let mut proj = Project::empty();
        proj.bars = song_bars.try_into().unwrap();
        let mut app = App::new_in_memory(proj, "long-zoom.json".into()).unwrap();
        assert_eq!(
            app.editor()
                .workspace()
                .score_state()
                .visible_bars(app.document().project()),
            16
        );
        assert_eq!(
            app.editor()
                .workspace()
                .arrange_page_steps(app.document().project()),
            16 * 16
        );

        let mut prev_bars = 16;
        let mut prev_zoom = 1.0_f32;
        for _ in 0..20 {
            app.studio(crate::StudioCommand::ZoomViewOut).unwrap();
            let cur_bars = app
                .editor()
                .workspace()
                .score_state()
                .visible_bars(app.document().project());
            assert!(cur_bars >= prev_bars);
            assert!(app.editor().workspace().score_state().zoom <= prev_zoom + 1e-6);
            assert_eq!(
                app.editor()
                    .workspace()
                    .arrange_page_steps(app.document().project()),
                cur_bars * 16
            );
            prev_bars = cur_bars;
            prev_zoom = app.editor().workspace().score_state().zoom;
            if cur_bars == expect_max {
                break;
            }
        }
        assert_eq!(
            prev_bars, expect_max,
            "song_bars={song_bars} must reach {expect_max} visible bars"
        );
        let fv = app.frame_view(&AudioSnapshot::default(), "silent");
        let arrange = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("arrange deck");
        assert_eq!(arrange.page_steps, expect_max * 16);
        assert_eq!(
            app.status().contains("full song"),
            expect_full,
            "status={}",
            app.status()
        );
    }

    // 3. Short 8-step Pattern: `-` at full pattern stays 100%, `=` zooms in monotonically to one step, `-` returns to 100%.
    let mut pat_proj = Project::demo();
    let short_id = pat_proj.max_id() + 1;
    pat_proj.nodes.push(Node::named(
        short_id,
        "EightStep",
        NodeBody::Notes {
            length_steps: 8,
            events: Vec::new(),
        },
    ));
    let mut app = App::new_in_memory(pat_proj, "short-pat.json".into()).unwrap();
    app.view(crate::ViewOp::SelectNode { node: short_id })
        .unwrap();
    assert_eq!(
        crate::WorkspaceController::pattern_window(
            8,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom()
        )
        .0,
        8
    );
    app.studio(crate::StudioCommand::ZoomViewOut).unwrap();
    assert_eq!(
        crate::WorkspaceController::pattern_window(
            8,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom()
        )
        .0,
        8
    );
    assert!((app.editor().workspace().pattern_state().pattern_zoom() - 1.0).abs() < 1e-6);
    assert!(
        app.status().contains("100%") && app.status().contains("full pattern (8 steps)"),
        "unexpected 8-step full pattern status: {}",
        app.status()
    );

    let mut prev_steps = 8;
    let mut prev_zoom = app.editor().workspace().pattern_state().pattern_zoom();
    while prev_steps > 1 {
        app.studio(crate::StudioCommand::ZoomViewIn).unwrap();
        let cur = crate::WorkspaceController::pattern_window(
            8,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom(),
        )
        .0;
        assert!(cur < prev_steps);
        assert!(app.editor().workspace().pattern_state().pattern_zoom() > prev_zoom);
        prev_steps = cur;
        prev_zoom = app.editor().workspace().pattern_state().pattern_zoom();
    }
    assert_eq!(prev_steps, 1);
    while prev_steps < 8 {
        app.studio(crate::StudioCommand::ZoomViewOut).unwrap();
        let cur = crate::WorkspaceController::pattern_window(
            8,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom(),
        )
        .0;
        assert!(cur > prev_steps);
        assert!(app.editor().workspace().pattern_state().pattern_zoom() < prev_zoom);
        prev_steps = cur;
        prev_zoom = app.editor().workspace().pattern_state().pattern_zoom();
    }
    assert!((app.editor().workspace().pattern_state().pattern_zoom() - 1.0).abs() < 1e-4);

    // 4. Focus gating: zoom keys and helpers must not mutate Arrange/Pattern when other decks are focused.
    let mut app = demo_app();
    let rack_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .expect("selected voice rack");
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.view(crate::WorkspaceOp::ToggleTilePin(tile)).unwrap();
    for target in [
        ViewportTarget::active(DeckKind::Arrange),
        ViewportTarget::tile(tile, DeckKind::Pattern),
    ] {
        app.view(ViewportOp::ZoomDeckHorizontal {
            target,
            factor: 2.0,
            anchor: None,
        })
        .unwrap();
    }
    for deck in [
        DeckKind::Mixer,
        DeckKind::Bank,
        DeckKind::Rack,
        DeckKind::Macros,
    ] {
        if deck == DeckKind::Rack {
            app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
                .unwrap();
        } else {
            app.studio(StudioCommand::GoDeck(deck)).unwrap();
        }
        app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
            .unwrap();
        app.key(KeyEvent::new(KeyCode::Char('-'), KeyModifiers::CONTROL))
            .unwrap();
        app.key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::CONTROL))
            .unwrap();
        assert!(
            (app.editor().workspace().score_state().zoom - 2.0).abs() < 1e-6,
            "focus {deck:?} must not mutate arrange zoom"
        );
        assert!(
            (app.editor().workspace().pattern_state().pattern_zoom() - 2.0).abs() < 1e-6,
            "focus {deck:?} must not mutate pattern zoom"
        );
        assert!(
            if matches!(deck, DeckKind::Mixer | DeckKind::Bank | DeckKind::Macros) {
                app.status().contains("horizontal zoom 100%")
            } else {
                app.status().contains("Zoom applies to")
            },
            "focus {deck:?} must report zoom hint, got {}",
            app.status()
        );
    }

    // Graph and Rack Patchbay zoom independently on Ctrl+=/−/0 without mutating Arrange/Pattern.
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    app.view(ViewportOp::ZoomDeckVertical {
        target: ViewportTarget::active(DeckKind::Graph),
        factor: 1.4,
    })
    .unwrap();
    app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
        .unwrap();
    assert!(
        app.editor()
            .workspace()
            .graph()
            .current()
            .viewport()
            .horizontal
            > 1.0
    );
    app.key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(
        (app.editor()
            .workspace()
            .graph()
            .current()
            .viewport()
            .horizontal
            - 1.0)
            .abs()
            < 1e-6
    );
    assert!(
        (app.editor()
            .workspace()
            .graph()
            .current()
            .viewport()
            .vertical
            - 1.0)
            .abs()
            < 1e-6
    );
    assert!((app.editor().workspace().score_state().zoom - 2.0).abs() < 1e-6);
    assert!((app.editor().workspace().pattern_state().pattern_zoom() - 2.0).abs() < 1e-6);

    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(crate::RackTab::Patchbay))
        .unwrap();
    app.view(ViewportOp::ZoomDeckVertical {
        target: ViewportTarget::active(DeckKind::Rack),
        factor: 1.4,
    })
    .unwrap();
    app.key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::CONTROL))
        .unwrap();
    assert!(
        app.editor()
            .workspace()
            .rack_ui()
            .patchbay_viewport()
            .horizontal
            > 1.0
    );
    app.key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(
        (app.editor()
            .workspace()
            .rack_ui()
            .patchbay_viewport()
            .horizontal
            - 1.0)
            .abs()
            < 1e-6
    );
    assert!(
        (app.editor()
            .workspace()
            .rack_ui()
            .patchbay_viewport()
            .vertical
            - 1.0)
            .abs()
            < 1e-6
    );
}

#[test]
fn arrange_tail_clamping_and_paging_stride_match_visible_bars() {
    let mut proj = Project::empty();
    proj.bars = cadence_core::domain::BarCount::new(12).unwrap();
    let mut app = App::new_in_memory(proj, "tail-clamp.json".into()).unwrap();
    // Zoom in once from 12 bars -> 10 bars.
    app.studio(crate::StudioCommand::ZoomViewIn).unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .score_state()
            .visible_bars(app.document().project()),
        10
    );
    assert_eq!(
        app.editor()
            .workspace()
            .arrange_page_steps(app.document().project()),
        160
    );

    // Cursor on bar 11 (step 160): viewport clamps back to bar 3 (step 32), showing bars 3..=12 full width.
    app.view(crate::Cursor::Score(None, 160)).unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "silent");
    let arrange = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("arrange deck");
    assert_eq!(arrange.page_start_step, 32);
    assert_eq!(arrange.page_steps, 160);

    // ScrollDeck horizontal panning in Overview pans `viewport_start_step` while keeping `arrange_ui.step` stationary.
    app.view(crate::ViewOp::SetArrangeView {
        view: crate::ArrangeView::Overview,
    })
    .unwrap();
    app.view(crate::Cursor::Score(None, 0)).unwrap();
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 100.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 0);
    assert_eq!(
        app.editor().workspace().score_state().viewport_start_step,
        32
    );
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: -100.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 0);
    assert_eq!(
        app.editor().workspace().score_state().viewport_start_step,
        0
    );
}

#[test]
fn arrange_smooth_scrolloff_tracks_cursor_walk_follow_and_handoff() {
    let mut proj = Project::empty();
    proj.bars = cadence_core::domain::BarCount::new(32).unwrap();
    let mut app = App::new_in_memory(proj, "scrolloff.json".into()).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    // Zoom in from 16 bars -> 8 bars (scrolloff = 2 bars).
    app.view(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Arrange),
        factor: 2.0,
        anchor: None,
    })
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .score_state()
            .visible_bars(app.document().project()),
        8
    );

    // 1. Walk cursor forward bar-by-bar from bar 1 (idx 0): viewport holds at 0 through bar 6 (idx 5),
    //    then glides +1 bar per bar keeping 2 bars of trailing lookahead.
    for bar in 0..10usize {
        if bar > 0 {
            app.view(crate::Cursor::Score(None, (bar * 16) as u32))
                .unwrap();
        }
        let fv = app.frame_view(&AudioSnapshot::default(), "silent");
        let arr = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("arrange deck");
        assert_eq!(arr.cursor_step, (bar * 16) as u32);
        assert_eq!(
            arr.page_start_step,
            bar.saturating_sub(5) * 16,
            "forward cursor walk at bar {}",
            bar + 1
        );
    }

    // 2. Reverse cursor 1 bar (bar 10 -> bar 9): stays inside interior dead-zone (viewport unchanged).
    app.view(crate::Cursor::Score(None, 8 * 16)).unwrap();
    let fv_back1 = app.frame_view(&AudioSnapshot::default(), "silent");
    let arr_back1 = fv_back1
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("arrange deck");
    assert_eq!(arr_back1.page_start_step, 4 * 16);

    // 3. Playhead Follow glides bar-by-bar and hands off seamlessly when scrolling suspends Follow.
    app.view(crate::Cursor::Score(None, 0)).unwrap();
    app.live(crate::LiveOp::set_follow(true)).unwrap();
    let mut last_start = 0usize;
    for bar in 0..12usize {
        let step = (bar * 16 + 4) as u64;
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: step,
            next_step: step + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let snap = AudioSnapshot {
            playing: true,
            absolute_step: step,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "silent");
        let arr = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("arrange deck");
        assert_eq!(arr.page_start_step, bar.saturating_sub(5) * 16);
        last_start = arr.page_start_step;
    }
    // Scrolling left 1 bar suspends Follow and pans viewport `-1` bar from `last_start` without moving `cursor_step`.
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: -1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(
        app.playback().follow_mode(),
        cadence_core::follow::FollowMode::Suspended
    );
    let fv_handoff = app.frame_view(&AudioSnapshot::default(), "silent");
    let arr_handoff = fv_handoff
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("arrange deck");
    assert_eq!(arr_handoff.cursor_step, 0);
    assert_eq!(
        arr_handoff.page_start_step,
        last_start.saturating_sub(16),
        "suspending Follow via scroll must hand off smoothly from live Follow viewport"
    );
}

#[test]
fn monitoring_ergonomics_auto_meter_and_arrange_lane_meters() {
    let mut app = demo_app();
    let r0 = app.document().project().voice_racks().next().unwrap().id;
    let snap = AudioSnapshot {
        sample_rate: 48_000,
        playing: true,
        peak_left: 0.72,
        peak_right: 0.65,
        health: cadence_core::runtime::AudioHealth {
            cpu_load: 0.24,
            peak_cpu_load: 0.41,
            overloaded: false,
            failed: false,
            xrun_count: 0,
            ..Default::default()
        },
        rack_meters: vec![cadence_core::runtime::RackMeter {
            rack: RackRef::Rack(r0),
            input_peak: [0.5, 0.4],
            input_peak_hold: [0.6, 0.5],
            output_peak: [0.78, 0.62],
            output_peak_hold: [0.82, 0.68],
            hot: false,
            clipped: false,
            ..RackMeter::default()
        }],
        ..AudioSnapshot::default()
    };

    // Default Compose preset (no Output Scope): Auto compact top-bar meter is visible,
    // Arrange lane meters are hidden.
    let fv_default = app.frame_view(&snap, "Metal · 48 kHz");
    assert!(fv_default.chrome.show_compact_meter);
    let arr0 = fv_default
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("arrange deck");
    assert!(!arr0.show_lane_meters);
    assert!(arr0.lanes.iter().all(|l| l.meter_peak.is_none()));

    // Opening Output Scope automatically hides the compact top-bar stereo meter under Auto!
    app.view(crate::ViewOp::set_monitor(true)).unwrap();
    let fv_with_out = app.frame_view(&snap, "Metal · 48 kHz");
    assert!(!fv_with_out.chrome.show_compact_meter);

    // Maximizing a sibling hides Output without removing it from the workspace.
    if !app.layout().zoomed() {
        app.studio(crate::StudioCommand::ToggleZoom).unwrap();
    }
    assert!(app.editor().workspace().monitor_visible());
    let maximized = app.frame_view(&snap, "Metal · 48 kHz");
    assert!(maximized.zoomed);
    assert!(maximized.chrome.show_compact_meter);
    if app.layout().zoomed() {
        app.studio(crate::StudioCommand::ToggleZoom).unwrap();
    }
    assert!(
        !app.frame_view(&snap, "Metal · 48 kHz")
            .chrome
            .show_compact_meter
    );

    // Hiding Output Scope reveals the compact top-bar stereo meter again under Auto!
    app.view(crate::ViewOp::set_monitor(false)).unwrap();
    let fv_hidden_out = app.frame_view(&snap, "Metal · 48 kHz");
    assert!(fv_hidden_out.chrome.show_compact_meter);

    // Restoring Output Scope hides the Auto compact meter again.
    app.view(crate::ViewOp::set_monitor(true)).unwrap();
    assert!(
        !app.frame_view(&snap, "Metal · 48 kHz")
            .chrome
            .show_compact_meter
    );

    // Palette / helpers toggle Always/Off meter and Arrange lane meters cleanly.
    app.studio(crate::StudioCommand::CycleTopBarMeter).unwrap();
    assert_eq!(
        app.config().top_bar_meter,
        cadence_core::config::TopBarMeterMode::Always
    );
    assert!(
        app.frame_view(&snap, "Metal · 48 kHz")
            .chrome
            .show_compact_meter
    );
    app.studio(crate::StudioCommand::CycleTopBarMeter).unwrap();
    assert_eq!(
        app.config().top_bar_meter,
        cadence_core::config::TopBarMeterMode::Off
    );
    app.view(crate::ViewOp::set_monitor(false)).unwrap();
    assert!(
        !app.frame_view(&snap, "Metal · 48 kHz")
            .chrome
            .show_compact_meter
    );

    if !app.config().show_arrange_lane_meters {
        app.studio(crate::StudioCommand::ToggleArrangeLaneMeters)
            .unwrap();
    }
    let fv_lane_meters = app.frame_view(&snap, "Metal · 48 kHz");
    let arr1 = fv_lane_meters
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("arrange deck");
    assert!(arr1.show_lane_meters);
    assert!(
        arr1.lanes
            .iter()
            .any(|l| l.meter_peak == Some([0.78, 0.62])),
        "lane routed to ch0 must expose live stereo peak meter"
    );
}

#[test]
fn pattern_follow_stays_active_and_tracks_playhead_while_zoomed() {
    let mut app = demo_app();
    // Node 4 = Moving lead (period 320, active across bars 5..=16, steps 64..256).
    app.view(crate::ViewOp::SelectNode { node: 4 }).unwrap();
    app.view(crate::Cursor::Step(0)).unwrap();
    app.live(crate::LiveOp::set_follow(true)).unwrap();
    assert_eq!(
        app.playback().follow_mode(),
        cadence_core::follow::FollowMode::Active
    );

    // Zoom in with `Ctrl+=` to 8 steps — Follow must remain active!
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    for _ in 0..32 {
        if crate::WorkspaceController::pattern_window(
            320,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom(),
        )
        .0 <= 8
        {
            break;
        }
        app.press_keys(["Ctrl+="]).unwrap();
    }
    assert_eq!(
        crate::WorkspaceController::pattern_window(
            320,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom()
        )
        .0,
        8
    );
    assert_eq!(
        app.playback().follow_mode(),
        cadence_core::follow::FollowMode::Active
    );

    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 83,
        step_fraction: 0.25,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let fv_in = app.frame_view(&snap, "silent");
    let pat_in = fv_in
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("pattern deck");
    assert_eq!(pat_in.page_steps, 8);
    assert_eq!(pat_in.page_start, 80);

    // Zoom out past 32 steps with `Ctrl+-` — Follow tracks playhead 83 onto its zoomed-out page cleanly.
    for _ in 0..32 {
        if crate::WorkspaceController::pattern_window(
            320,
            app.document().project().time_signature.steps_per_bar(),
            app.editor().workspace().pattern_state().pattern_zoom(),
        )
        .0 >= 32
        {
            break;
        }
        app.press_keys(["Ctrl+-"]).unwrap();
    }
    let vis_out = crate::WorkspaceController::pattern_window(
        320,
        app.document().project().time_signature.steps_per_bar(),
        app.editor().workspace().pattern_state().pattern_zoom(),
    )
    .0;
    assert!(vis_out >= 32);
    assert_eq!(
        app.playback().follow_mode(),
        cadence_core::follow::FollowMode::Active
    );

    let fv_out = app.frame_view(&snap, "silent");
    let pat_out = fv_out
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("pattern deck");
    assert_eq!(pat_out.page_steps, vis_out);
    assert_eq!(pat_out.page_start, (83 / vis_out) * vis_out);
}

#[test]
fn pattern_view_projects_paused_next_step_and_distinguishes_song_usage_states() {
    use cadence_core::material::{Edit, MacroControl, Modulation, Node, NodeBody, Placement};
    use cadence_core::mixer::{EffectDevice, EffectKind};
    use cadence_core::music::EndRule;
    use cadence_core::params::ParamRef;
    use cadence_core::playback::PlaybackUse;

    let pattern_view_of = |app: &App, snap: &AudioSnapshot| -> PatternDeckView {
        app.frame_view(snap, "silent")
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("pattern deck")
    };

    let mut app = demo_app();
    // 1. Placed at bars 5..=16 while paused at bar 1 -> "Placed (bars 5–16)", never "No active song use".
    app.view(crate::ViewOp::SelectNode { node: 4 }).unwrap();
    let paused_snap = AudioSnapshot {
        playing: false,
        absolute_step: 0,
        ..AudioSnapshot::default()
    };
    let idle = pattern_view_of(&app, &paused_snap);
    assert_eq!(idle.playback_status, "Placed (bars 5–16)");
    assert!(idle.playheads.is_empty());

    // 2. Cueing while paused advances transport_next() to 0-based bar 4 (1-based bar 5, step 64)
    //    even while snapshot.absolute_step stays 0.
    app.live(crate::LiveOp::CueBar { bar: 4 }).unwrap();
    let cued = pattern_view_of(&app, &paused_snap);
    assert_eq!(cued.playback_status, "∥ PAUSED step 65");
    assert_eq!(cued.playheads.len(), 1);
    assert!((cued.playheads[0].position - 64.0).abs() < 1e-6);

    // 3. Muting the active lane at bar 5 reports "Lane muted".
    app.live(crate::LiveOp::set_lane_muted(1, true)).unwrap();
    let muted = pattern_view_of(&app, &paused_snap);
    assert_eq!(muted.playback_status, "Lane muted");
    app.live(crate::LiveOp::set_lane_muted(1, false)).unwrap();

    // 4. EndRule::Stop past song end reports "At song end".
    app.author(crate::MaterialEdit::Edit {
        edit: Edit::SetEndRule { end: EndRule::Stop },
    })
    .unwrap();
    let past_end_snap = AudioSnapshot {
        playing: true,
        absolute_step: 300,
        ..AudioSnapshot::default()
    };
    let at_end = pattern_view_of(&app, &past_end_snap);
    assert_eq!(at_end.playback_status, "At song end");

    // 5. Truly unreferenced node reports "Unused in song".
    let unused_id = app.document().project().max_id() + 1;
    app.author(crate::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                unused_id,
                "Spare",
                NodeBody::Notes {
                    length_steps: 16,
                    events: Vec::new(),
                },
            ),
        },
    })
    .unwrap();
    app.view(crate::ViewOp::SelectNode { node: unused_id })
        .unwrap();
    let unused = pattern_view_of(&app, &paused_snap);
    assert_eq!(unused.playback_status, "Unused in song");

    // 6. Disjoint placements report "Placed · idle here" when playhead sits in the gap.
    let mut disjoint_proj = Project::demo();
    disjoint_proj.lanes[0].placements = vec![
        Placement::new(101, 1, 0, 16),
        Placement::new(102, 1, 64, 16),
    ];
    let mut disjoint_app = App::new_in_memory(disjoint_proj, "disjoint.json".into()).unwrap();
    disjoint_app
        .view(crate::ViewOp::SelectNode { node: 1 })
        .unwrap();
    let gap_snap = AudioSnapshot {
        playing: true,
        absolute_step: 32,
        ..AudioSnapshot::default()
    };
    assert_eq!(
        pattern_view_of(&disjoint_app, &gap_snap).playback_status,
        "Placed · idle here"
    );

    // 7. Filter.env_node_id shows live playhead in Song clock and "At song end · Filter Env" at PastEnd.
    let mut fx_proj = Project::demo();
    fx_proj.end = EndRule::Stop;
    let env_pat_id = fx_proj.max_id() + 1;
    fx_proj.nodes.push(Node::named(
        env_pat_id,
        "PumpEnv",
        NodeBody::Rhythm {
            steps: (0..16).map(|i| i % 4 == 0).collect(),
        },
    ));
    let flt_id = env_pat_id + 1;
    let mut flt = EffectDevice::filter(flt_id);
    if let EffectKind::Filter(ref mut fp) = flt.kind {
        fp.env_node_id = Some(env_pat_id);
    }
    fx_proj.racks[0].chain.push(flt);

    let macro_pat_id = flt_id + 1;
    fx_proj.nodes.push(Node::named(
        macro_pat_id,
        "MacroRamp",
        NodeBody::Values {
            unit: cadence_core::material::ValueUnit::Normalized,
            period: 16,
            mode: cadence_core::params::ValueMode::Ramp,
            points: vec![cadence_core::material::ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    fx_proj.macros.push(MacroControl::new(0, "Tone"));
    fx_proj.modulations.push(Modulation {
        id: macro_pat_id + 1,
        name: "DriveM1".into(),
        target: ParamRef::Macro { index: 0 },
        node: macro_pat_id,
    });
    let mut fx_app = App::new_in_memory(fx_proj, "fx-status.json".into()).unwrap();
    fx_app
        .view(crate::ViewOp::SelectNode { node: env_pat_id })
        .unwrap();
    let playing_snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        ..AudioSnapshot::default()
    };
    let flt_live = pattern_view_of(&fx_app, &playing_snap);
    assert_eq!(flt_live.playback_status, "▶ PLAY step 5");
    assert_eq!(flt_live.playheads.len(), 1);
    assert_eq!(flt_live.playheads[0].kind, PlaybackUse::Modulation);

    assert_eq!(
        pattern_view_of(&fx_app, &past_end_snap).playback_status,
        "At song end · Filter Env"
    );
    fx_app
        .view(crate::ViewOp::SelectNode { node: macro_pat_id })
        .unwrap();
    assert_eq!(
        pattern_view_of(&fx_app, &past_end_snap).playback_status,
        "At song end · drives M1"
    );
}

#[test]
fn live_params_transform_control_respects_placement_bounds_and_syncs_visuals() {
    use cadence_core::material::{
        ContextMode, Lane, Node, NodeBody, PhaseMode, Placement, TransformOp, ValuePoint,
        ValueUnit, VoiceSlots,
    };
    use cadence_core::params::{ModuleParam, ParamRef, ValueMode};
    use cadence_core::rack::ModuleKind;

    let mut project = Project::demo();
    let rack = project
        .voice_racks()
        .find(|r| {
            r.voice_patch().is_some_and(|v| {
                v.first_zone()
                    .modules()
                    .iter()
                    .any(|m| matches!(m.kind, ModuleKind::Filter(_)))
            })
        })
        .expect("demo voice rack with Filter")
        .clone();
    let rack_id = rack.id;
    let zone = rack.voice_patch().unwrap().first_zone();
    let zone_id = zone.id();
    let filter_mod = zone
        .modules()
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("Filter module");
    let filter_id = filter_mod.id;

    // Replace existing lanes for this rack with a single bounded placement [16, 32)
    // carrying nested TransformOp::Control stages targeting cutoff (outer=0.85, inner=0.20).
    project.lanes.retain(|l| l.rack != rack_id);
    for sec in &mut project.sections {
        sec.items
            .retain(|item| project.lanes.iter().any(|l| l.id == item.lane()));
    }
    let inner_curve_id = project.max_id() + 1;
    let outer_curve_id = project.max_id() + 2;
    let base_notes_id = project.max_id() + 3;
    let inner_ctrl_id = project.max_id() + 4;
    let outer_ctrl_id = project.max_id() + 5;
    let lane_id = project.max_id() + 6;
    let place_id = project.max_id() + 7;

    project.nodes.push(Node::named(
        inner_curve_id,
        "InnerCutoff",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.20,
            }],
        },
    ));
    project.nodes.push(Node::named(
        outer_curve_id,
        "OuterCutoff",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.85,
            }],
        },
    ));
    project.nodes.push(Node::named(
        base_notes_id,
        "CtrlNotes",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![cadence_core::material::NoteEvent::degree(0, 0)],
        },
    ));
    project.nodes.push(Node::named(
        inner_ctrl_id,
        "InnerCtrl",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "cutoff".into(),
            },
            bypassed: false,
            main: base_notes_id,
            side: vec![inner_curve_id],
        },
    ));
    project.nodes.push(Node::named(
        outer_ctrl_id,
        "OuterCtrl",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "cutoff".into(),
            },
            bypassed: false,
            main: inner_ctrl_id,
            side: vec![outer_curve_id],
        },
    ));
    project.lanes.push(Lane {
        id: lane_id,
        name: "CtrlLane".into(),
        rack: rack_id,
        voice: VoiceSlots::default(),
        placements: vec![Placement {
            id: place_id,
            node: outer_ctrl_id,
            start_step: 16,
            length_steps: 16,
            phase: PhaseMode::Song,
            offset_steps: 0,
            context: ContextMode::Follow,
            voice: VoiceSlots::default(),
            exceptions: Vec::new(),
        }],
        launch: Vec::new(),
    });

    let mut app = App::new_in_memory(project, "ctrl-bounds.json".into()).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    crate::pointer::select_module(&mut app, rack_id, filter_id);

    let cutoff_addr = ParamRef::Module {
        rack: rack_id,
        zone: zone_id,
        module: filter_id,
        param: ModuleParam::Cutoff,
    };
    // Outside placement span [0..16): must remain static (None).
    let mut cache = super::live_params::LiveParamCache::default();
    assert_eq!(
        app.projection(&Default::default())
            .evaluate_live_param_cached(cutoff_addr, 4.0, &mut cache),
        None
    );
    // Inside placement span [16..32): outermost TransformOp::Control (0.85) wins over inner (0.20).
    let live_inside = app
        .projection(&Default::default())
        .evaluate_live_param_cached(cutoff_addr, 20.0, &mut cache)
        .expect("Control curve inside placement must evaluate live");
    assert!((live_inside - 0.85).abs() < 1e-4);

    // ControlView and ModuleVisualView::Filter must stay synchronized inside the placement.
    let snap_inside = AudioSnapshot {
        playing: true,
        absolute_step: 20,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let fv_in = app.frame_view(&snap_inside, "silent");
    let rv_in = fv_in
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => Some(rv.as_ref()),
            _ => None,
        })
        .expect("RackLensView");
    let cutoff_ctrl = rv_in
        .controls
        .iter()
        .find(|c| c.label == "Cutoff")
        .expect("Cutoff control");
    assert!(cutoff_ctrl.controlled);
    assert!((cutoff_ctrl.normalized.unwrap() - 0.85).abs() < 1e-3);
    let expected_hz = ModuleParam::Cutoff.denormalize(0.85, 0);
    let expected_norm = cadence_core::dsp::log_to_norm(expected_hz, 20.0, 20_000.0);
    match &rv_in.visual {
        RackLensVisualView::Voice(r) => match &r.visual {
            ModuleVisualView::Filter {
                mod_cutoff_norm: Some(norm),
                ..
            } => assert!(
                (norm - expected_norm).abs() < 0.02,
                "Filter visual cutoff norm ({norm}) must match live_params ({expected_norm})"
            ),
            other => panic!("expected modulated Filter visual, got {other:?}"),
        },
        other => panic!("expected Voice Rack visual, got {other:?}"),
    }

    // Outside placement span [32..): Filter visual is unmodulated again.
    let snap_outside = AudioSnapshot {
        playing: true,
        absolute_step: 40,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let fv_out = app.frame_view(&snap_outside, "silent");
    let rv_out = fv_out
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => Some(rv.as_ref()),
            _ => None,
        })
        .expect("RackLensView");
    match &rv_out.visual {
        RackLensVisualView::Voice(r) => match &r.visual {
            ModuleVisualView::Filter {
                mod_cutoff_norm: None,
                ..
            } => {}
            other => panic!("expected static Filter visual outside placement, got {other:?}"),
        },
        other => panic!("expected Voice Rack visual, got {other:?}"),
    }
}

#[test]
fn midi_deck_evaluates_live_macro_tiles_and_gates_inactive_tab() {
    use cadence_core::material::{NodeBody, ValuePoint, ValueUnit};
    use cadence_core::params::ValueMode;

    let mut project = Project::demo();
    // Ensure slot 0 resolves a focused parameter rather than a project macro.
    project.macros.clear();

    let mut app = App::new_in_memory(project, "midi-live.json".into()).unwrap();
    app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
        .unwrap();
    let (_, macro_target) = app
        .midi_surface()
        .focused_macro_targets()
        .first()
        .cloned()
        .expect("at least one focused Smart Macro target");
    // Drive the focused Smart Macro target with a live Modulation curve.
    let curve_id = app.document().project().max_id() + 1;
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("LiveMacroMod".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.40,
            }],
        },
    })
    .unwrap();
    let _ = curve_id;
    let mod_node_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("LiveMacroMod"))
        .expect("LiveMacroMod")
        .id;
    app.author(crate::ParamOp::AddModulation {
        name: "MacroMod".into(),
        target: macro_target,
        node: mod_node_id,
    })
    .unwrap();
    app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
        .unwrap();

    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let fv_midi = app.frame_view(&snap, "silent");
    let mv_midi = fv_midi
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Midi(m) => Some(m),
            _ => None,
        })
        .expect("MidiDeckView");
    assert_eq!(mv_midi.active_tab, DevicesTab::Midi);
    assert!(
        mv_midi.audio.rows.is_empty(),
        "MIDI tab must skip building AudioDeckView rows"
    );
    assert!(
        mv_midi.macros.iter().any(|tile| tile.automated),
        "Modulated focused channel gain must mark Smart Macro tile as automated"
    );

    app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
        .unwrap();
    let fv_audio = app.frame_view(&snap, "silent");
    let mv_audio = fv_audio
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Midi(m) => Some(m),
            _ => None,
        })
        .expect("MidiDeckView on Audio tab");
    assert_eq!(mv_audio.active_tab, DevicesTab::Audio);
    assert!(!mv_audio.audio.rows.is_empty());
    assert!(
        mv_audio.pads.is_empty() && mv_audio.macros.is_empty() && mv_audio.mappings.is_empty(),
        "Audio tab must skip building MIDI pads/macros/mappings"
    );
}

#[test]
fn graph_and_mixer_reflect_live_rack_out_gain_and_driver_pills() {
    use cadence_core::material::{
        Modulation, Node, NodeBody, Section, SectionInstance, ValuePoint, ValueUnit,
    };
    use cadence_core::mixer::OutParam;
    use cadence_core::params::{ParamRef, ValueMode};

    let mut project = Project::demo();
    let r0 = project.racks[0].id;
    let r1 = project.racks[1].id;
    project.racks[0].set_out_gain(1.0).unwrap();

    // Add a direct OutGainScale modulation (0.5 => ~-6.0 dB) on r0.
    let duck_id = project.max_id() + 1;
    project.nodes.push(Node::named(
        duck_id,
        "DuckCurve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.50,
            }],
        },
    ));
    project.modulations.push(Modulation {
        id: duck_id + 1,
        name: "Duck".into(),
        node: duck_id,
        target: ParamRef::Out {
            rack: RackRef::Rack(r0),
            param: OutParam::Gain,
        },
    });

    // Add a covering Section default on r0 pan (`§Chorus`) and instance override on r1 pan (`‡Chorus`).
    let sec_id = duck_id + 2;
    let inst_id = duck_id + 3;
    project.sections.clear();
    project.instances.clear();
    let mut section = Section::new(sec_id, "Chorus", 32);
    section.values.push((
        ParamRef::Out {
            rack: RackRef::Rack(r0),
            param: OutParam::Pan,
        },
        0.35,
    ));
    project.sections.push(section);
    let mut instance = SectionInstance::new(inst_id, sec_id, 0);
    instance.values.push((
        ParamRef::Out {
            rack: RackRef::Rack(r1),
            param: OutParam::Pan,
        },
        -0.5,
    ));
    project.instances.push(instance);

    let mut app = App::new_in_memory(project, "graph-mixer-live.json".into()).unwrap();
    // Set a LIVE override on Master Gain.
    app.live(crate::LiveOp::LiveValue {
        target: ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        },
        value: Some(OutParam::Gain.normalize(0.5)),
    })
    .unwrap();

    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };

    // Graph deck must format live effective gain (~-6.0 dB) rather than static 0.0 dB.
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let fv_graph = app.frame_view(&snap, "silent");
    let graph = fv_graph
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .expect("GraphDeckView");
    let r0_node = graph
        .columns
        .iter()
        .flat_map(|c| &c.nodes)
        .find(|n| n.target == GraphTarget::Rack(RackRef::Rack(r0)))
        .expect("r0 graph node");
    assert!(
        r0_node.detail.contains("-6.0 dB"),
        "Graph rack detail must format live modulated gain (-6.0 dB), got {:?}",
        r0_node.detail
    );
    let master_node = graph
        .columns
        .iter()
        .flat_map(|c| &c.nodes)
        .find(|n| n.target == GraphTarget::Rack(RackRef::Master))
        .expect("Master graph node");
    assert!(
        master_node.detail.contains("-6.0 dB"),
        "Graph Master detail must format live gain override (-6.0 dB), got {:?}",
        master_node.detail
    );

    // Mixer deck must surface §Section, ‡Instance, and LIVE driver pills via driven_value_at.
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let fv_mix = app.frame_view(&snap, "silent");
    let mixer = fv_mix
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .expect("MixerDeckView");
    let s0 = mixer
        .racks
        .iter()
        .find(|s| s.rack == RackRef::Rack(r0))
        .expect("r0 strip");
    assert!(
        s0.pan_modulators.iter().any(|l| l == "§Chorus"),
        "expected §Chorus pill on r0 pan, got {:?}",
        s0.pan_modulators
    );
    let s1 = mixer
        .racks
        .iter()
        .find(|s| s.rack == RackRef::Rack(r1))
        .expect("r1 strip");
    assert!(
        s1.pan_modulators.iter().any(|l| l == "‡Chorus"),
        "expected ‡Chorus pill on r1 pan, got {:?}",
        s1.pan_modulators
    );
    let master_strip = mixer
        .racks
        .iter()
        .find(|s| s.rack == RackRef::Master)
        .expect("Master strip");
    assert!(
        master_strip.level_modulators.iter().any(|l| l == "LIVE"),
        "expected LIVE pill on Master gain, got {:?}",
        master_strip.level_modulators
    );
}

#[test]
fn output_deck_projects_master_rms_and_stereo_correlation() {
    let mut app = demo_app();
    let snap = AudioSnapshot {
        playing: true,
        sample_rate: 48_000,
        peak_left: 0.72,
        peak_right: 0.68,
        rack_meters: vec![RackMeter {
            rack: RackRef::Master,
            output_peak: [0.72, 0.68],
            output_rms: [0.41, 0.37],
            stereo_correlation: 0.84,
            ..RackMeter::default()
        }],
        ..AudioSnapshot::default()
    };
    app.view(crate::ViewOp::set_monitor(true)).unwrap();
    let fv = app.frame_view(&snap, "CoreAudio 48 kHz");
    let out = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Output(o) => Some(o),
            _ => None,
        })
        .expect("OutputDeckView");
    assert!((out.rms_left - 0.41).abs() < 1e-5);
    assert!((out.rms_right - 0.37).abs() < 1e-5);
    assert!((out.stereo_correlation - 0.84).abs() < 1e-5);
}

fn sample_window_app() -> (
    App,
    cadence_core::rack::ModuleSampleKey,
    std::sync::Arc<crate::MemoryHostIo>,
) {
    use cadence_core::rack::{module_sample_key, ModuleKindTag, RackPatch};
    use cadence_core::sampler::{SampleData, SampleMetadata};
    use std::path::PathBuf;
    use std::sync::Arc;

    let mut project = Project::demo();
    let rack_id = project.voice_racks().next().unwrap().id;
    let mut voice = RackPatch::default_sampler();
    voice
        .try_edit_zone_at(0, |z| {
            z.update_first_sampler(|smp| {
                smp.path = Some("sine.wav".into());
            })
        })
        .unwrap();
    let zone_id = voice.first_zone().id();
    let sampler_mod_id = voice
        .first_zone()
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Sampler)
        .expect("Sampler module")
        .id;
    project
        .apply(cadence_core::material::Edit::UpdateRackVoice { id: rack_id, voice })
        .unwrap();

    let io = Arc::new(crate::MemoryHostIo::new("/virtual"));
    let sr = 48_000u32;
    let frames = 48_000usize;
    let left: Box<[f32]> = (0..frames)
        .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin() * 0.8)
        .collect();
    let sample_v1 = Arc::new(SampleData {
        path_label: "sine.wav".into(),
        resolved_path: PathBuf::from("sine.wav"),
        name: "sine".into(),
        sample_rate: sr,
        channels: 1,
        frames,
        left,
        right: None,
        peaks: vec![(-0.8, 0.8); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    });
    let key = module_sample_key(rack_id, zone_id, sampler_mod_id);
    io.insert_sample("/virtual/sine.wav", sample_v1);
    let mut app =
        App::new_with_host_io(project, "/virtual/sample-cache.json".into(), io.clone()).unwrap();
    crate::pointer::open_waveform(
        &mut app,
        crate::module_sample_key(rack_id, zone_id, sampler_mod_id),
    );

    (app, key, io)
}

#[test]
fn sampler_frame_pins_match_the_rack_display_and_visual_across_a_visit() {
    use cadence_core::material::{Section, SectionInstance};
    use cadence_core::params::ParamRef;
    use cadence_core::rack::ModuleParam;

    let (fixture, key, _) = sample_window_app();
    let mut project = fixture.document().project().clone();
    project.sections.clear();
    project.instances.clear();
    project
        .racks
        .iter_mut()
        .find(|rack| rack.id == key.rack_id)
        .unwrap()
        .voice_patch_mut()
        .unwrap()
        .update_sampler(key.zone_id, key.module_id, |source| {
            source.sample_start = 120;
            source.sample_end = 800;
        })
        .unwrap();
    let target = |param| ParamRef::Module {
        rack: key.rack_id,
        zone: key.zone_id,
        module: key.module_id,
        param,
    };
    let mut section = Section::new(1, "Verse", 4);
    section
        .values
        .push((target(ModuleParam::SampleStart), 1_271.0));
    section
        .values
        .push((target(ModuleParam::SampleEnd), 2_371.0));
    project.sections.push(section);
    project.instances.push(SectionInstance::new(1, 1, 4));
    let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
    let mut app =
        App::new_with_host_io(project, "/virtual/frame-controls.json".into(), io.clone()).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(key.rack_id)))
        .unwrap();
    crate::pointer::select_module(&mut app, key.rack_id, key.module_id);
    let rack_at = |app: &App, step| {
        let snapshot = AudioSnapshot {
            playing: true,
            absolute_step: step,
            ..Default::default()
        };
        app.frame_view(&snapshot, "silent")
            .decks
            .into_iter()
            .find_map(|deck| match deck.view {
                DeckView::Rack(rack) => Some(rack),
                _ => None,
            })
            .unwrap()
    };
    let unloaded = rack_at(&app, 4);
    assert!(unloaded
        .controls
        .iter()
        .filter(|c| c.address.is_some_and(ParamRef::is_frame_based))
        .all(|c| c.normalized.is_none()));
    io.insert_sample(
        "/virtual/sine.wav",
        fixture.assets().resolved().sample(key).unwrap().clone(),
    );
    app.session(crate::SessionOp::ReloadSamples).unwrap();
    let revision = app.document().revision();
    for (step, first, last) in [(3, 120, 800), (4, 1_271, 2_371), (8, 120, 800)] {
        let rack = rack_at(&app, step);
        let RackLensVisualView::Voice(voice) = rack.visual else {
            panic!("Voice")
        };
        let ModuleVisualView::Sampler {
            sample_start,
            sample_end,
            frames,
            ..
        } = voice.visual
        else {
            panic!("Sampler")
        };
        assert_eq!(sample_start, first as f32 / frames as f32);
        assert_eq!(sample_end, last as f32 / frames as f32);
        for (param, position) in [
            (ModuleParam::SampleStart, first),
            (ModuleParam::SampleEnd, last),
        ] {
            let control = rack
                .controls
                .iter()
                .find(|c| c.address == Some(target(param)))
                .unwrap();
            assert_eq!(control.normalized, Some(position as f32 / frames as f32));
            assert!(
                control.display.ends_with(&position.to_string()),
                "{}",
                control.display
            );
            assert_eq!(
                control.compact_dial,
                app.parameters()
                    .format_param_compact_dial(target(param), position as f32)
            );
        }
    }
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn sample_cursor_exact_entry_rejects_the_exclusive_end_and_seeks_without_editing() {
    let (mut app, key, _) = sample_window_app();
    let revision = app.document().revision();
    let frames = app.assets().resolved().sample(key).unwrap().frames;
    app.press_keys(["e"]).unwrap();
    app.press_keys([
        crate::KeyStep::text(frames.to_string()),
        crate::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .projection(&Default::default())
        .value_entry()
        .unwrap()
        .error
        .is_some());
    app.press_keys(["Esc", "e", "1", "2", "3", "Enter"])
        .unwrap();
    assert_eq!(app.editor().workspace().sample().cursor_frame(), 123);
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn sample_exact_entry_expires_when_equal_length_audio_is_redecoded() {
    let (mut app, key, io) = sample_window_app();
    let (other, _, _) = sample_window_app();
    let replacement = std::sync::Arc::clone(other.assets().resolved().sample(key).unwrap());
    let revision = app.document().revision();
    let before = app.editor().workspace().sample().grid_divisions();
    app.pointer_lens(crate::pointer::focused_test_source(&app).sample(
        crate::pointer::SampleOp::OpenSampleToolbarValueInput {
            field_idx: crate::SampleToolbarField::GridDivisions.index(),
        },
    ))
    .unwrap();
    app.press_keys([crate::KeyStep::text("12")]).unwrap();
    assert!(app
        .projection(&Default::default())
        .value_entry()
        .unwrap()
        .live_preview
        .is_some());
    io.insert_sample("/virtual/sine.wav", replacement);
    app.session(crate::SessionOp::ReloadSamples).unwrap();
    let prompt = app.projection(&Default::default()).value_entry().unwrap();
    assert!(prompt.error.is_some());
    assert!(prompt.live_preview.is_none());
    app.press_keys(["Enter"]).unwrap();
    assert!(app.bindings().editing_value());
    assert_eq!(app.editor().workspace().sample().grid_divisions(), before);
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn pinned_sample_twins_keep_zoom_cursor_and_free_scroll_independent() {
    use crate::layout::{DeckKind, SplitAxis};
    use crate::pointer::{SampleOp, WorkspaceOp};
    let (mut app, _, _) = sample_window_app();
    let first = app.layout().focus();
    let configure = |app: &mut App, tile, frame, horizontal, vertical, pan| {
        let target = ViewportTarget::tile(tile, DeckKind::Sample);
        app.pointer_lens(
            crate::pointer::focused_test_source(app).sample(SampleOp::SetSampleCursor { frame }),
        )
        .unwrap();
        app.view(ViewportOp::ZoomDeckHorizontal {
            anchor: None,
            target,
            factor: horizontal,
        })
        .unwrap();
        app.view(ViewportOp::ZoomDeckVertical {
            target,
            factor: vertical,
        })
        .unwrap();
        app.view(ViewportOp::ScrollDeck {
            target,
            delta_x: pan,
            delta_y: 0.0,
        })
        .unwrap();
    };
    let window = |app: &App, tile| {
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let DeckView::Sample(s) = &frame
            .decks
            .iter()
            .find(|slot| slot.id == tile)
            .unwrap()
            .view
        else {
            panic!("expected sample lens")
        };
        (
            s.cursor_frame,
            s.zoom,
            s.v_zoom,
            s.view_start_frame,
            s.view_end_frame,
            std::sync::Arc::clone(&s.rms_peaks),
        )
    };
    app.view(WorkspaceOp::ToggleTilePin(first)).unwrap();
    configure(&mut app, first, 200, 4.0, 2.0, 2.0);
    let left = window(&app, first);
    assert_eq!((left.0, left.1, left.2), (200, 4.0, 2.0));
    assert!(
        left.3 > left.0,
        "the cursor should be outside the free-panned window"
    );
    app.view(WorkspaceOp::SplitTile {
        tile: first,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Sample),
    })
    .unwrap();
    let second = app.layout().focus();
    app.view(WorkspaceOp::ToggleTilePin(second)).unwrap();
    configure(&mut app, second, 700, 2.0, 0.75, 1.0);
    let right = window(&app, second);
    assert_eq!((right.0, right.1, right.2), (700, 2.0, 0.75));
    assert_ne!(left.4, right.4);
    for tile in [first, second, first] {
        app.view(WorkspaceOp::FocusTile(tile)).unwrap();
        assert!(!app.editor().workspace().sample().view_follow_cursor());
        for (id, expected) in [(first, &left), (second, &right)] {
            let current = window(&app, id);
            assert_eq!(&current, expected);
            assert!(std::sync::Arc::ptr_eq(&current.5, &expected.5));
        }
    }
    app.view(ViewportOp::ResetDeckZoom {
        target: ViewportTarget::tile(first, DeckKind::Sample),
    })
    .unwrap();
    let reset = window(&app, first);
    assert_eq!((reset.1, reset.2), (1.0, 1.0));
    assert_eq!(window(&app, second), right);
}

#[test]
fn sample_deck_projects_rms_envelope_labels_and_caches_waveform() {
    use cadence_core::sampler::{SampleData, SampleMetadata};
    use std::path::PathBuf;
    use std::sync::Arc;
    let (mut app, key, io) = sample_window_app();
    let sample = app.assets().resolved().sample(key).unwrap();
    let frames = sample.frames;
    let sr = sample.sample_rate;
    let snap = AudioSnapshot::default();
    let fv1 = app.frame_view(&snap, "silent");
    let sv1 = fv1
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(s) => Some(s),
            _ => None,
        })
        .expect("SampleDeckView");
    {
        use crate::SampleToolbarField;
        let mut controls = sv1.clone();
        controls.bpm = 120.0;
        controls.steps_per_bar = 16;
        assert_eq!(controls.crop_bars(), 0.5);
        controls.sample_rate = 0;
        assert_eq!(controls.crop_bars(), 0.0);
        controls.min_gap_ms = cadence_core::dsp::MIN_TRANSIENT_GAP_MS;
        assert_eq!(controls.toolbar_norm(SampleToolbarField::MinGap), Some(0.0));
        controls.min_gap_ms = cadence_core::dsp::MAX_TRANSIENT_GAP_MS;
        assert_eq!(controls.toolbar_norm(SampleToolbarField::MinGap), Some(1.0));
        controls.loop_xfade_ms = 75.0;
        assert_eq!(
            controls.toolbar_norm(SampleToolbarField::LoopXfade),
            Some(0.75)
        );
        controls.cursor_frame = frames - 1;
        assert_eq!(controls.toolbar_norm(SampleToolbarField::Cursor), Some(1.0));
        assert_eq!(controls.toolbar_norm(SampleToolbarField::SnapZero), None);
    }
    assert_eq!(sv1.peaks.len(), sv1.rms_peaks.len());
    assert!(!sv1.rms_peaks.is_empty());
    for (&(mn, mx), &rms) in sv1.peaks.iter().zip(sv1.rms_peaks.iter()) {
        let peak = mn.abs().max(mx.abs());
        assert!(
            rms >= 0.0 && rms <= peak + 1e-4,
            "RMS ({rms}) must lie in [0, peak={peak}]"
        );
    }
    assert!(!sv1.duration_label.is_empty());
    assert!(!sv1.cursor_time_label.is_empty());
    assert!(!sv1.root_note_label.is_empty());
    assert!(!sv1.crop_range_label.is_empty());

    let repeat = app.frame_view(&snap, "silent");
    let repeated = repeat
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(s) => Some(s),
            _ => None,
        })
        .unwrap();
    assert!(Arc::ptr_eq(&sv1.peaks, &repeated.peaks));
    assert!(Arc::ptr_eq(&sv1.rms_peaks, &repeated.rms_peaks));
    assert!(Arc::ptr_eq(&sv1.overview_peaks, &repeated.overview_peaks));

    let quiet_left: Box<[f32]> = vec![0.1; frames].into_boxed_slice();
    let sample_v2 = Arc::new(SampleData {
        path_label: "quiet.wav".into(),
        resolved_path: PathBuf::from("quiet.wav"),
        name: "quiet".into(),
        sample_rate: sr,
        channels: 1,
        frames,
        left: quiet_left,
        right: None,
        peaks: vec![(-0.1, 0.1); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    });
    let source = fv1.lens_source(fv1.focused).unwrap();
    io.insert_sample("/virtual/sine.wav", sample_v2);
    app.session(crate::SessionOp::ReloadSamples).unwrap();
    let cursor = app.editor().workspace().sample().cursor_frame();
    app.pointer_lens(
        source.sample(crate::pointer::SampleOp::SetSampleCursor { frame: frames / 2 }),
    )
    .unwrap();
    assert_eq!(
        app.editor().workspace().sample().cursor_frame(),
        cursor,
        "a pending seek cannot scrub replacement audio"
    );
    let fv2 = app.frame_view(&snap, "silent");
    let sv2 = fv2
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(s) => Some(s),
            _ => None,
        })
        .expect("SampleDeckView after reload");
    assert!(
        sv2.rms_peaks.iter().all(|&r| (r - 0.1).abs() < 1e-3),
        "replacing the decoded audio must invalidate the waveform even at the same frame count"
    );
}

#[test]
fn take_deck_caches_summary_replay_across_frames() {
    let mut app = demo_app();
    app.live(crate::LiveOp::set_take_armed(true)).unwrap();
    app.live(crate::LiveOp::Play { playing: true }).unwrap();
    app.live(crate::LiveOp::Advance { steps: 32 }).unwrap();
    app.live(crate::LiveOp::Stop).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();

    let snap = AudioSnapshot::default();
    let fv1 = app.frame_view(&snap, "silent");
    let tv1 = fv1
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(t) => Some(t),
            _ => None,
        })
        .expect("TakeDeckView");
    assert_eq!(tv1.total_bars, 2);
    assert!(tv1.bars[0].selected && !tv1.bars[1].selected);
    let bars_ptr_before = app
        .playback()
        .takes()
        .summary(app.playback().transport_next())
        .expect("take summary")
        .bars
        .as_ptr();

    // Moving cursor bar must reuse the cached replay buffer while updating selection flags.
    app.live(crate::TakeGesture::Move(1)).unwrap();
    let fv2 = app.frame_view(&snap, "silent");
    let tv2 = fv2
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(t) => Some(t),
            _ => None,
        })
        .expect("TakeDeckView frame 2");
    assert!(!tv2.bars[0].selected && tv2.bars[1].selected);
    let bars_ptr_after = app
        .playback()
        .takes()
        .summary(app.playback().transport_next())
        .expect("take summary")
        .bars
        .as_ptr();
    assert_eq!(
        bars_ptr_before, bars_ptr_after,
        "cursor navigation must reuse cached TakeSummaryCache replay without re-running Take::states()"
    );
}

#[test]
fn rack_visuals_respect_cable_attenuverters_and_section_tempo() {
    use cadence_core::material::{Edit, Section, SectionInstance};
    use cadence_core::rack::{InPort, LfoModule, ModuleKind, PatchCable, RackModule, RackPatch};

    let mut project = Project::demo();
    project.bpm = cadence_core::domain::Bpm::DEFAULT;
    let rack_id = project.voice_racks().next().unwrap().id;
    let mut voice = RackPatch::default_synth();
    // Add an LFO and patch it solely into Filter cutoff with negative attenuverter (-0.5),
    // plus scale the Env -> VCA CV cable amount to 0.5.
    let (lfo_id, vca_id) = voice
        .try_edit_zone_at(0, |zone| {
            let vca_id = zone
                .modules()
                .iter()
                .find(|m| matches!(m.kind, ModuleKind::Vca(_)))
                .expect("VCA")
                .id;
            let flt_id = zone
                .modules()
                .iter()
                .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
                .expect("Filter")
                .id;
            let lfo_id = zone.next_module_id();
            zone.add_module(RackModule::new(
                lfo_id,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    sync: true,
                    division_steps: 4.0,
                    bipolar: true,
                    ..LfoModule::default()
                }),
            ))?;
            let cab_id = zone.next_cable_id();
            // Filter::Cv spans ±6 octaves; -3.0 octaves maps to -0.5 normalized attenuverter depth.
            zone.add_cable(PatchCable::new(cab_id, lfo_id, flt_id, InPort::Cv, -3.0))?;
            let vca_cv_ids: Vec<u16> = zone
                .cables()
                .iter()
                .filter(|c| c.to_module == vca_id && c.to_port == InPort::Cv)
                .map(|c| c.id)
                .collect();
            for cid in vca_cv_ids {
                zone.set_cable_amount(cid, 0.5)?;
            }
            Ok((lfo_id, vca_id))
        })
        .unwrap();
    project
        .apply(Edit::UpdateRackVoice { id: rack_id, voice })
        .unwrap();

    // Add a covering section with tempo override 160 BPM so LFO sync reports 160 BPM rate (2.67 Hz).
    let sec_id = project.max_id() + 1;
    let inst_sec_id = project.max_id() + 2;
    project.sections.clear();
    project.instances.clear();
    let mut section = Section::new(sec_id, "Fast", 32);
    section.conductor.tempo = Some(160.0);
    project.sections.push(section);
    project
        .instances
        .push(SectionInstance::new(inst_sec_id, sec_id, 0));

    let mut app = App::new_in_memory(project, "rack-atten.json".into()).unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    let snap = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };

    // LFO visual must invert polarity and scale amplitude by -0.5, and report 160 BPM (2.67 Hz).
    crate::pointer::select_module(&mut app, rack_id, lfo_id);
    let fv_lfo = app.frame_view(&snap, "silent");
    let lfo_vis = fv_lfo
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => match &rv.visual {
                RackLensVisualView::Voice(r) => Some(r.visual.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("LFO visual");
    match lfo_vis {
        ModuleVisualView::Lfo {
            curve, rate_label, ..
        } => {
            assert!(
                rate_label.contains("2.67 Hz"),
                "Quarter-note LFO at 160 BPM must show 2.67 Hz, got {rate_label:?}"
            );
            let peak = curve.iter().map(|v| v.abs()).fold(0.0_f32, f32::max);
            assert!(
                (peak - 0.5).abs() < 0.06,
                "LFO curve with -0.5 cable attenuverter must scale peak to ~0.5, got {peak}"
            );
            assert!(
                curve[1] < 0.0,
                "Negative cable attenuverter must invert rising sine phase: {:?}",
                &curve[..4]
            );
        }
        other => panic!("expected Lfo visual, got {other:?}"),
    }

    // VCA visual must scale effective transfer curve by incoming CV cable amount (0.5).
    crate::pointer::select_module(&mut app, rack_id, vca_id);
    let fv_vca = app.frame_view(&snap, "silent");
    let vca_vis = fv_vca
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => match &rv.visual {
                RackLensVisualView::Voice(r) => Some(r.visual.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("VCA visual");
    match vca_vis {
        ModuleVisualView::Vca { transfer_curve, .. } => {
            let max_y = transfer_curve.last().copied().unwrap_or(0.0);
            assert!(
                max_y <= 0.60,
                "VCA transfer max with 0.5 CV cable attenuverter must scale below 0.60, got {max_y}"
            );
        }
        other => panic!("expected Vca visual, got {other:?}"),
    }
}

#[test]
fn placement_density_bins_and_host_viewport_setters() {
    use cadence_core::material::{Node, NodeBody, ValuePoint, ValueUnit};
    use cadence_core::params::ValueMode;

    let mut project = Project::demo();
    let rhy_id = project.max_id() + 1;
    let val_id = project.max_id() + 2;
    let mut steps = vec![false; 16];
    steps[0] = true;
    steps[8] = true;
    project
        .nodes
        .push(Node::named(rhy_id, "HalfBeat", NodeBody::Rhythm { steps }));
    project.nodes.push(Node::named(
        val_id,
        "RampVal",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 15,
                    value: 1.0,
                },
            ],
        },
    ));

    let rhy_bins = compute_placement_density_bins(&project, rhy_id, 16);
    assert_eq!(rhy_bins.len(), PLACEMENT_DENSITY_BINS);
    assert_eq!(rhy_bins[0], 255);
    assert_eq!(rhy_bins[8], 255);
    assert_eq!(rhy_bins[4], 0);

    let val_bins = compute_placement_density_bins(&project, val_id, 16);
    assert_eq!(val_bins.len(), PLACEMENT_DENSITY_BINS);
    assert!(
        val_bins[15] > val_bins[0],
        "Ramp Values node density bins must rise across the placement: {val_bins:?}"
    );

    let mut app = App::new_in_memory(project, "host-setters.json".into()).unwrap();
    app.studio(StudioCommand::GoDeck(crate::layout::DeckKind::Mixer))
        .unwrap();
    app.observe_panes(
        Default::default(),
        [(
            app.layout().focus(),
            crate::view::PaneCapacity::Mixer(MixerCapacity::new(8, 5, true)),
        )],
    );
    assert_eq!(app.editor().workspace().mixer().page_size(), 8);
    assert_eq!(app.editor().workspace().mixer().detail_rows(), 5);
    app.set_status("Audio ready");
    assert_eq!(app.status(), "Audio ready");
}

#[test]
fn header_device_readout_uses_only_observed_output_metadata() {
    let mut app = demo_app();
    app.apply_config(cadence_core::config::UserConfig {
        audio_sample_rate: Some(96_000),
        audio_buffer_size: Some(512),
        audio_output_device: Some("Preferred".into()),
        ..app.config().clone()
    })
    .unwrap();

    let diagnostics = "wgpu · ctl /tmp/cadence.sock · not device information";
    let mut snapshot = AudioSnapshot::default();
    let chrome = app.frame_view(&snapshot, diagnostics).chrome;
    assert_eq!(chrome.audio_status, diagnostics);
    assert_eq!(chrome.audio_device.name, "Silent");
    assert!(chrome.audio_device.details.is_empty());
    assert!(chrome.audio_device.compact.is_empty());
    assert_eq!(chrome.master_peak_db, "-- dB");
    app.observe_audio_inventory(cadence_core::runtime::AudioInventory {
        active_output: Some("Actual interface".into()),
        active_sample_rate: 48_000,
        active_buffer_frames: 256,
        ..Default::default()
    });
    let chrome = app.frame_view(&snapshot, diagnostics).chrome;
    assert_eq!(chrome.audio_device.name, "Actual interface");
    assert_eq!(chrome.audio_device.compact, "48 kHz · 256 fr");
    assert_eq!(chrome.audio_device.details, "48 kHz · 256 fr · 5.3 ms");
    snapshot.sample_rate = 44_056;
    snapshot.health.status = AudioStreamStatus::Running;
    let changed = app.frame_view(&snapshot, diagnostics).chrome;
    assert_eq!(changed.audio_device.compact, "44.056 kHz");
    assert_eq!(changed.audio_device.details, "44.056 kHz");
    snapshot.health.buffer_frames = 128;
    let current = app.frame_view(&snapshot, diagnostics).chrome;
    assert_eq!(current.audio_device.details, "44.056 kHz · 128 fr · 2.9 ms");
}

#[test]
fn header_uses_the_transport_clock_and_the_louder_output_channel() {
    let mut app = demo_app();
    app.view(crate::Cursor::Score(None, 64)).unwrap();
    let mut snapshot = AudioSnapshot {
        sample_rate: 48_000,
        absolute_step: 1,
        ..Default::default()
    };
    let chrome = app.frame_view(&snapshot, "").chrome;
    assert_eq!(chrome.section_name.as_deref(), Some("Seed"));
    assert_eq!(app.editor().workspace().arrange().step, 64);
    assert_eq!(chrome.master_peak_db, "-- dB");
    snapshot.playing = true;
    for (left, right) in [(1.2, 0.2), (0.2, 1.2)] {
        snapshot.peak_left = left;
        snapshot.peak_right = right;
        let chrome = app.frame_view(&snapshot, "").chrome;
        assert_eq!(chrome.section_name.as_deref(), Some("Seed"));
        assert_eq!(
            chrome.master_peak_db,
            cadence_core::dsp::format_gain_db(1.2)
        );
    }
}

fn recording_snapshot() -> AudioSnapshot {
    use cadence_core::runtime::{AudioHealth, AudioInputTelemetry};
    AudioSnapshot {
        sample_rate: 96_000,
        health: AudioHealth {
            buffer_frames: 960,
            pdc_latency_frames: 192,
            ..Default::default()
        },
        input: AudioInputTelemetry {
            status: AudioInputStatus::Running,
            sample_rate: 44_100,
            channels: 2,
            buffer_frames: 441,
            capture_phase: CapturePhase::Recording,
            captured_frames: 44_100,
            dropped_frames: 7,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn arm_input(
    app: &mut App,
    mode: crate::RecordingMode,
    trim_ms: f32,
) -> std::sync::Arc<crate::RecordingRequest> {
    use crate::RecordingHostCommand;
    app.hardware(crate::HardwareOp::ConfigureAudioInput {
        device: crate::AudioInputDeviceChoice::Named("Test Input".into()),
        mode: None,
        latency_ms: Some(trim_ms),
        monitor: None,
    })
    .unwrap();
    let out = app
        .hardware(crate::HardwareOp::StartAudioRecord(
            crate::StartRecordingOpts {
                mode: Some(mode),
                target: Some(crate::BounceTarget::NewSampler),
                name: None,
                place_in_arrange: Some(false),
                bars: None,
            },
        ))
        .unwrap();
    let Some(RecordingHostCommand::Arm { request }) = out.recording_command else {
        panic!("Expected a recording arm request");
    };
    app.recording_input().claim(&request).unwrap();
    request
}

#[test]
fn header_sample_monitor_and_devices_use_the_clock_of_captured_frames() {
    let mut app = demo_app();
    app.author(crate::RackOp::CreateRack {
        name: "Recorder".into(),
        role: RackRole::Voice,
        sound: Some(crate::workflow::SoundChoice::Template(
            cadence_core::rack::RackTemplate::Sampler,
        )),
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
    let arm = arm_input(&mut app, crate::RecordingMode::Free, 5.0).arm_spec;
    let mut snapshot = recording_snapshot();
    snapshot.input.channels = 1;
    snapshot.input.capture_clock = arm.clock(snapshot.input, snapshot.health, snapshot.sample_rate);
    app.observe_snapshot(&snapshot);
    let sample = app.frame_view(&snapshot, "ready");
    let monitor = sample
        .decks
        .iter()
        .find_map(|deck| match &deck.view {
            DeckView::Sample(deck) => deck.record_monitor.as_deref(),
            _ => None,
        })
        .expect("Sample monitor");
    assert_eq!(monitor.sample_rate, 44_100);
    assert_eq!(monitor.channels, 1);
    assert_eq!(monitor.elapsed_secs, 1.0);
    assert_eq!(monitor.dropped_frames, 7);
    assert_eq!(
        sample.chrome.recording_badge.as_deref(),
        Some("● REC · 1.0s")
    );

    app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
        .unwrap();
    let assert_devices = |app: &App, snapshot: &AudioSnapshot| {
        let devices = app.frame_view(snapshot, "ready");
        let input = devices
            .decks
            .iter()
            .find_map(|deck| match &deck.view {
                DeckView::Midi(deck) => Some(&deck.audio.input),
                _ => None,
            })
            .expect("Devices input");
        assert_eq!(input.capture_phase, CapturePhase::Recording);
        assert_eq!(input.captured_sec, 1.0);
        assert_eq!(input.dropped_frames, 7);
        assert_eq!(
            devices.chrome.recording_badge,
            sample.chrome.recording_badge
        );
    };
    assert_devices(&app, &snapshot);
    // A later device snapshot can describe a different input stream.
    snapshot.input.sample_rate = 96_000;
    app.observe_snapshot(&snapshot);
    assert_devices(&app, &snapshot);
    assert_devices(&app, &AudioSnapshot::default());
}

#[test]
fn capture_uses_the_first_producing_rate_and_lagging_frames_cannot_restart_it() {
    let mut app = demo_app();
    let request = arm_input(&mut app, crate::RecordingMode::Free, 0.0);
    let mut snapshot = recording_snapshot();
    snapshot.input.sample_rate = 96_000;
    snapshot.input.captured_frames = 0;
    snapshot.input.dropped_frames = 0;
    app.observe_snapshot(&snapshot);
    assert_eq!(app.recording().input_sample_rate(), 0);

    let mut snapshot = recording_snapshot();
    let clock = request
        .arm_spec
        .clock(snapshot.input, snapshot.health, snapshot.sample_rate)
        .unwrap();
    snapshot.input.capture_clock = Some(clock);
    app.observe_snapshot(&snapshot);
    assert_eq!(app.recording().input_sample_rate(), 44_100);
    app.hardware(crate::HardwareOp::StopAudioRecord).unwrap();
    app.observe_snapshot(&snapshot);
    assert_eq!(app.recording().phase(), CapturePhase::Finishing);
    assert_eq!(
        app.frame_view(&snapshot, "ready").chrome.recording_phase,
        CapturePhase::Finishing
    );

    app.recording_input()
        .seal(
            request,
            crate::CapturedAudio {
                frames: vec![[0.0; 2]; 44_100],
                clock,
                dropped_frames: snapshot.input.dropped_frames,
                start_step: 0,
                end_step: 0,
                interrupted: false,
            },
        )
        .unwrap();
    assert!(app.recording().needs_recovery());
    let held = app.frame_view(&snapshot, "ready");
    assert_eq!(held.chrome.recording_phase, CapturePhase::Idle);
    assert!(held.chrome.recording_badge.is_none());
}

#[test]
fn synchronized_capture_converts_both_buffers_pdc_and_signed_trim_to_input_frames() {
    use crate::RecordingMode;
    // 441 input frames and 960 output frames each span 10 ms. PDC adds 2 ms.
    let snapshot = recording_snapshot();
    for (mode, trim_ms, expected_trim, expected_tail) in [
        (RecordingMode::Quantized, 5.0, 1_191, 1_191),
        (RecordingMode::CountIn, -30.0, -353, 0),
        (RecordingMode::Free, 5.0, 0, 0),
    ] {
        let mut app = demo_app();
        let spec = arm_input(&mut app, mode, trim_ms).arm_spec;
        let clock = spec
            .clock(snapshot.input, snapshot.health, snapshot.sample_rate)
            .unwrap();
        assert_eq!(clock.sample_rate(), 44_100);
        assert_eq!(clock.trim_frames(), expected_trim);
        assert_eq!(clock.tail_frames(), expected_tail);
    }
}

#[test]
fn recording_preview_never_uses_an_output_rate_as_the_input_clock() {
    let mut app = demo_app();
    let mut snapshot = recording_snapshot();
    snapshot.input.sample_rate = 0;
    app.observe_audio_inventory(cadence_core::runtime::AudioInventory {
        active_input: Some("Test Input".into()),
        active_input_sample_rate: 44_100,
        ..Default::default()
    });
    assert_eq!(
        app.frame_view(&snapshot, "ready")
            .chrome
            .recording_badge
            .as_deref(),
        Some("● REC · 1.0s")
    );
}

#[test]
fn unified_param_resolution_agrees_across_core_out_gain_modes_and_frame_view() {
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::{
        Modulation, Node, NodeBody, OutGainMode, ParamTime, Section, SectionInstance, ValuePoint,
        ValueUnit,
    };
    use cadence_core::mixer::OutParam;
    use cadence_core::params::{ParamRef, ValueMode};

    let mut project = Project::demo();
    let r0 = project.racks[0].id;
    project.racks[0].set_out_gain(1.0).unwrap();
    project.racks[0].set_out_pan(0.0).unwrap();
    let gain_addr = ParamRef::Out {
        rack: RackRef::Rack(r0),
        param: OutParam::Gain,
    };
    let pan_addr = ParamRef::Out {
        rack: RackRef::Rack(r0),
        param: OutParam::Pan,
    };

    // Macro 0 fans out to r0 gain (0.5 at M1=0.5) and r0 pan (0.3 at M1=0.5).
    project.macros.clear();
    project.macros.push(MacroControl {
        index: 0,
        name: "Trim".into(),
        value: 0.5,
        bindings: vec![
            MacroBinding {
                target: gain_addr,
                min: 0.2,
                max: 0.8,
            },
            MacroBinding {
                target: pan_addr,
                min: 0.1,
                max: 0.5,
            },
        ],
    });

    // Direct modulation curves: 0.5 gain scale on r0 gain, 0.75 normalized on r0 pan.
    let base_id = project.max_id() + 1;
    project.nodes.push(Node::named(
        base_id,
        "GainScale",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    project.nodes.push(Node::named(
        base_id + 1,
        "PanCurve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.75,
            }],
        },
    ));
    project.modulations.push(Modulation {
        id: base_id + 2,
        name: "GainMod".into(),
        node: base_id,
        target: gain_addr,
    });
    project.modulations.push(Modulation {
        id: base_id + 3,
        name: "PanMod".into(),
        node: base_id + 1,
        target: pan_addr,
    });

    // Covering section [0..32) supplies a section trim on r0 gain (native 0.8) and r0 pan (native -0.4).
    project.sections.clear();
    project.instances.clear();
    let mut section = Section::new(base_id + 4, "Verse", 32);
    section.values.push((gain_addr, 0.8));
    section.values.push((pan_addr, -0.4));
    project.sections.push(section);
    project
        .instances
        .push(SectionInstance::new(base_id + 5, base_id + 4, 0));

    let mut app = App::new_in_memory(project, "unified-resolve.json".into()).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();

    let mixer_strip = |app: &App, step: u64| {
        let snap = AudioSnapshot {
            playing: true,
            absolute_step: step,
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "silent");
        fv.decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Mixer(m) => m.racks.into_iter().find(|r| r.rack == RackRef::Rack(r0)),
                _ => None,
            })
            .expect("r0 mixer strip")
    };

    // Inside section (step 4): FaderTrimOnly uses section trim (0.8), Effective multiplies by mod scale (0.5).
    let at_inside = ParamTime::Continuous(4.0);
    let expected_trim_inside = OutParam::Gain.normalize(0.8);
    let expected_eff_inside = OutParam::Gain.normalize(0.8 * 0.5);
    {
        let p = app.document().project();
        assert!(
            (p.resolve_dynamic_param_at(gain_addr, at_inside, &[], OutGainMode::FaderTrimOnly, 0)
                .unwrap()
                - expected_trim_inside)
                .abs()
                < 1e-6
        );
        assert!(
            (p.resolve_param_with(gain_addr, at_inside, &[], OutGainMode::FaderTrimOnly, 0)
                .unwrap()
                - expected_trim_inside)
                .abs()
                < 1e-6
        );
        assert!(
            (p.resolve_dynamic_param_at(gain_addr, at_inside, &[], OutGainMode::Effective, 0)
                .unwrap()
                - expected_eff_inside)
                .abs()
                < 1e-6
        );
        assert!(
            (p.resolve_param_with(gain_addr, at_inside, &[], OutGainMode::Effective, 0)
                .unwrap()
                - expected_eff_inside)
                .abs()
                < 1e-6
        );
        // Direct modulation (0.75) beats section (-0.4) and macro (0.3) on pan.
        assert!(
            (p.resolve_dynamic_param_at(pan_addr, at_inside, &[], OutGainMode::Effective, 0)
                .unwrap()
                - 0.75)
                .abs()
                < 1e-6
        );
    }
    let strip_inside = mixer_strip(&app, 4);
    assert!((strip_inside.automated_gain_scale.unwrap() - 0.5).abs() < 1e-6);
    assert!(
        (strip_inside.effective_gain.unwrap() - OutParam::Gain.denormalize(expected_eff_inside))
            .abs()
            < 1e-5
    );
    assert!((strip_inside.effective_pan.unwrap() - OutParam::Pan.denormalize(0.75)).abs() < 1e-5);

    // Outside section (step 40): FaderTrimOnly falls through to macro fan-out (0.5), Effective multiplies by 0.5.
    let at_outside = ParamTime::Continuous(40.0);
    let macro_trim_native = OutParam::Gain.denormalize(0.5);
    let expected_eff_outside = OutParam::Gain.normalize(macro_trim_native * 0.5);
    {
        let p = app.document().project();
        assert!(
            (p.resolve_dynamic_param_at(gain_addr, at_outside, &[], OutGainMode::FaderTrimOnly, 0)
                .unwrap()
                - 0.5)
                .abs()
                < 1e-6
        );
        assert!(
            (p.resolve_param_with(gain_addr, at_outside, &[], OutGainMode::Effective, 0)
                .unwrap()
                - expected_eff_outside)
                .abs()
                < 1e-6
        );
    }
    let strip_outside = mixer_strip(&app, 40);
    assert!(
        (strip_outside.effective_gain.unwrap() - OutParam::Gain.denormalize(expected_eff_outside))
            .abs()
            < 1e-5
    );

    // Live overrides beat modulation scale on OutGainMode::Effective and beat direct modulation on pan,
    // while FaderTrimOnly still reports the section fader trim.
    app.live(crate::LiveOp::LiveValue {
        target: gain_addr,
        value: Some(0.25),
    })
    .unwrap();
    app.live(crate::LiveOp::LiveValue {
        target: pan_addr,
        value: Some(0.2),
    })
    .unwrap();
    let live = app.playback().performance().live_values();
    let expected_eff_live = OutParam::Gain.normalize(0.8 * 0.25);
    {
        let p = app.document().project();
        assert!(
            (p.resolve_dynamic_param_at(gain_addr, at_inside, live, OutGainMode::FaderTrimOnly, 0)
                .unwrap()
                - expected_trim_inside)
                .abs()
                < 1e-6
        );
        assert!(
            (p.resolve_param_with(gain_addr, at_inside, live, OutGainMode::Effective, 0)
                .unwrap()
                - expected_eff_live)
                .abs()
                < 1e-6
        );
        assert!(
            (p.resolve_param_with(pan_addr, at_inside, live, OutGainMode::Effective, 0)
                .unwrap()
                - 0.2)
                .abs()
                < 1e-6
        );
    }
    let strip_live = mixer_strip(&app, 4);
    assert!((strip_live.automated_gain_scale.unwrap() - 0.25).abs() < 1e-6);
    assert!(
        (strip_live.effective_gain.unwrap() - OutParam::Gain.denormalize(expected_eff_live)).abs()
            < 1e-5
    );
    assert!((strip_live.effective_pan.unwrap() - OutParam::Pan.denormalize(0.2)).abs() < 1e-5);
}
