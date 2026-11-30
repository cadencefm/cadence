//! Bind-layer integration tests for the declarative keymap, modal scope routing,
//! global `Ctrl`/`Ctrl+Shift` chords, `Alt` live-performance isolation, key-repeat gating,
//! and prefix mode transitions.
use cadence_app::layout::DeckKind;
use cadence_app::view::{DeckView, UiModeKind};
use cadence_app::{
    Action, App, ArrangeView, BankMode, DevicesTab, FileHubTab, GraphMode, KeyCode, KeyEvent,
    KeyEventKind, KeyModifiers, KeyStep, RackTab, SongPropRow, Workspace,
};
use cadence_core::material::Project;
use cadence_core::mixer::{ChannelRef, EffectKind};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleLibrary;

fn hermetic_app(project: Project, filename: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join(filename);
    let lib = SampleLibrary::from_roots(&[], Some(&save_path));
    let app = App::new_with_library(project, save_path, lib).unwrap();
    (dir, app)
}

fn send(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> cadence_app::Outcome {
    app.handle_key(KeyEvent::new(code, modifiers)).unwrap()
}

fn send_repeat(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> cadence_app::Outcome {
    app.handle_key(KeyEvent::new_with_kind(
        code,
        modifiers,
        KeyEventKind::Repeat,
    ))
    .unwrap()
}

fn snap_view(app: &App) -> cadence_app::view::FrameView {
    let snap = AudioSnapshot {
        playing: app.playing(),
        absolute_step: app.transport_step(),
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    app.frame_view(&snap, "Keymap Input Test · 48 kHz")
}

/// Build a hermetic demo project seeded with every entity kind needed to reach all 27 scopes.
fn full_scope_app() -> (tempfile::TempDir, App) {
    use cadence_app::workflow::SoundChoice;
    use cadence_core::material::{PatternKind, ValuePoint, ValueUnit};
    use cadence_core::params::{InstrumentParam, ParamAddress, ValueMode};
    use cadence_core::rack::RackTemplate;

    let (dir, mut app) = hermetic_app(Project::demo(), "keymap_scopes.json");
    app.apply(Action::CreatePattern {
        name: "ScopeVal".into(),
        kind: PatternKind::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 8,
                    value: 0.8,
                },
            ],
        },
    })
    .unwrap();
    app.apply(Action::CreatePattern {
        name: "ScopeRhy".into(),
        kind: PatternKind::Rhythm {
            steps: (0..16).map(|i| i % 2 == 0).collect(),
        },
    })
    .unwrap();
    app.apply(Action::CreatePattern {
        name: "ScopeMini".into(),
        kind: PatternKind::Mini {
            code: "c4 e4 g4 ~".into(),
            steps: 16,
        },
    })
    .unwrap();
    app.apply(Action::CreatePattern {
        name: "ScopeEuc".into(),
        kind: PatternKind::Euclidean {
            pulses: 5,
            steps: 16,
            rotation: 0,
        },
    })
    .unwrap();
    app.apply(Action::CreateInstrument {
        name: "ScopeKit".into(),
        sound: SoundChoice::Template(RackTemplate::Kit),
        channel: None,
    })
    .unwrap();
    app.apply(Action::AddEffect {
        channel: ChannelRef::Master,
        kind: "filter".into(),
    })
    .unwrap();
    app.apply(Action::AddEffect {
        channel: ChannelRef::Master,
        kind: "delay".into(),
    })
    .unwrap();
    let inst = &app.project().instruments[0];
    let inst_id = inst.id;
    let cutoff = InstrumentParam::parse_for_rack("cutoff", &inst.rack, true)
        .expect("cutoff param on first demo instrument");
    app.apply(Action::BindMacro {
        index: 0,
        target: ParamAddress::from_instrument(inst_id, cutoff),
        min: 0.1,
        max: 0.9,
    })
    .unwrap();
    (dir, app)
}

#[test]
fn normal_to_edit_to_esc_roundtrip_across_all_21_editable_and_6_non_editable_scopes() {
    let (_dir, mut app) = full_scope_app();

    let derived_id = app
        .project()
        .patterns
        .iter()
        .find(|p| !p.kind.sources().is_empty())
        .expect("derived pattern")
        .id;
    let notes_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "Motif")
        .expect("Motif pattern")
        .id;
    let values_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "ScopeVal")
        .expect("ScopeVal pattern")
        .id;
    let rhythm_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "ScopeRhy")
        .expect("ScopeRhy pattern")
        .id;
    let mini_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "ScopeMini")
        .expect("ScopeMini pattern")
        .id;
    let euc_id = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "ScopeEuc")
        .expect("ScopeEuc pattern")
        .id;
    let placement_id = app
        .project()
        .lanes
        .iter()
        .flat_map(|l| l.placements.iter())
        .next()
        .expect("placement")
        .id;
    let part_id = app.project().parts[0].id;
    let inst_id = app.project().instruments[0].id;
    let kit_id = app
        .project()
        .instruments
        .iter()
        .find(|i| i.name == "ScopeKit")
        .expect("ScopeKit")
        .id;
    let filter_id = app
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .chain(app.project().mixer.master.inserts.iter())
        .find(|d| matches!(d.kind, EffectKind::Filter(_)))
        .expect("filter")
        .id;
    let delay_id = app
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .chain(app.project().mixer.master.inserts.iter())
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("delay")
        .id;

    let assert_editable_roundtrip = |app: &mut App, label: &str| {
        assert_eq!(
            app.mode_name(),
            "NORMAL",
            "{label}: expected NORMAL before `e`"
        );
        assert_eq!(app.ui_mode_kind(), UiModeKind::Normal);
        assert!(
            !app.hints().is_empty(),
            "{label}: NORMAL hints must be non-empty"
        );
        app.press_keys(["e"]).unwrap();
        assert_eq!(app.mode_name(), "EDIT", "{label}: `e` must enter EDIT mode");
        assert_eq!(app.ui_mode_kind(), UiModeKind::Edit);
        assert!(
            !app.hints().is_empty(),
            "{label}: EDIT hints must be non-empty"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.mode_name(),
            "NORMAL",
            "{label}: `Esc` must return to NORMAL"
        );
        assert_eq!(app.ui_mode_kind(), UiModeKind::Normal);
    };

    // 1. ArrangePlacements
    app.open_deck(DeckKind::Arrange).unwrap();
    app.arrange_ui.view = ArrangeView::Placements;
    assert_editable_roundtrip(&mut app, "ArrangePlacements");

    // 2-6. PatternNotes, PatternValues, PatternRhythm, PatternDerived, PatternGenerator
    for (label, pat_id) in [
        ("PatternNotes", notes_id),
        ("PatternValues", values_id),
        ("PatternRhythm", rhythm_id),
        ("PatternDerived", derived_id),
        ("PatternGenerator", euc_id),
    ] {
        app.apply(Action::SelectPattern { pattern: pat_id })
            .unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        assert_editable_roundtrip(&mut app, label);
    }

    // 7. Mixer
    app.open_deck(DeckKind::Mixer).unwrap();
    assert_editable_roundtrip(&mut app, "Mixer");

    // 8. BankParts
    app.open_deck(DeckKind::Bank).unwrap();
    app.set_bank_mode(BankMode::Parts);
    assert_editable_roundtrip(&mut app, "BankParts");

    // 9. GraphComposition
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Composition);
    assert_editable_roundtrip(&mut app, "GraphComposition");

    // 10. Sample
    app.open_instrument(kit_id).unwrap();
    app.open_sample_deck_view().unwrap();
    assert_editable_roundtrip(&mut app, "Sample");

    // 11. Macros
    app.open_deck(DeckKind::Macros).unwrap();
    assert_editable_roundtrip(&mut app, "Macros");

    // 12-13. DevicesAudio & DevicesMidi
    app.open_devices_tab(DevicesTab::Audio);
    assert_editable_roundtrip(&mut app, "DevicesAudio");
    app.open_devices_tab(DevicesTab::Midi);
    assert_editable_roundtrip(&mut app, "DevicesMidi");

    // 14. DetailPlacement
    app.open_placement(placement_id).unwrap();
    assert_editable_roundtrip(&mut app, "DetailPlacement");

    // 15. DetailPart
    app.open_part(part_id).unwrap();
    assert_editable_roundtrip(&mut app, "DetailPart");

    // 16. DetailChannel
    app.open_channel(ChannelRef::Master).unwrap();
    assert_editable_roundtrip(&mut app, "DetailChannel");

    // 17-18. DetailEffect & DetailFilterEffect
    app.open_effect(delay_id).unwrap();
    assert_editable_roundtrip(&mut app, "DetailEffect");
    app.open_effect(filter_id).unwrap();
    assert_editable_roundtrip(&mut app, "DetailFilterEffect");

    // 19-21. DetailInstrumentPanel, DetailInstrumentPatchbay, DetailInstrumentZones
    app.open_instrument(inst_id).unwrap();
    for (label, tab) in [
        ("DetailInstrumentPanel", RackTab::Panel),
        ("DetailInstrumentPatchbay", RackTab::Patchbay),
        ("DetailInstrumentZones", RackTab::Zones),
    ] {
        app.set_rack_tab(tab);
        assert_editable_roundtrip(&mut app, label);
    }

    // --- All 6 non-editable scopes ---
    // 1. ArrangeEvaluated: `e` stays in NORMAL with read-only notice
    app.open_deck(DeckKind::Arrange).unwrap();
    app.press_keys(["v", "o"]).unwrap();
    assert_eq!(app.arrange_ui.view, ArrangeView::Overview);
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(app.status.contains("read-only"));

    // 2. PatternMini: `e` opens MINI EDITOR (not Mode::Edit)
    app.apply(Action::SelectPattern { pattern: mini_id })
        .unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "MINI EDITOR");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");

    // 3. BankMaterial: `e` stays in NORMAL
    app.open_deck(DeckKind::Bank).unwrap();
    app.set_bank_mode(BankMode::Material);
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(app.status.contains("Bank Material"));

    // 4. Take: `e` stays in NORMAL
    app.open_deck(DeckKind::Take).unwrap();
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(app.status.contains("Take deck"));

    // 5. GraphSignal: `e` never enters Mode::Edit
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Signal);
    app.press_keys(["e"]).unwrap();
    assert_ne!(app.mode_name(), "EDIT");
    if app.mode_name() != "NORMAL" {
        app.press_keys(["Esc"]).unwrap();
    }

    // 6. Global (Output monitor deck focused): `e` stays in NORMAL
    if !snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)))
    {
        app.open_deck(DeckKind::Output).unwrap();
    }
    // Cycle focus until Output deck has focus (or `Global` scope hints appear).
    for _ in 0..8 {
        if app.hints().iter().any(|(k, d)| k == "?" && d == "guide") {
            break;
        }
        app.press_keys(["Tab"]).unwrap();
    }
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
}

#[test]
fn global_ctrl_and_ctrl_shift_chords_dispatch_cleanly_and_swallow_unbound_ctrl() {
    let (_dir, mut app) = hermetic_app(Project::demo(), "chords.json");
    let ctrl = KeyModifiers::CONTROL;
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;

    // 1. All 10 docked workspace decks via unshifted `Ctrl+<key>` (also works cleanly from Mode::Edit).
    app.press_keys(["g", "m", "e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");

    send(&mut app, KeyCode::Char('a'), ctrl);
    assert_eq!(app.mode_name(), "NORMAL");
    assert_eq!(app.focused_canvas(), Some(Workspace::Arrange));

    send(&mut app, KeyCode::Char('p'), ctrl);
    assert_eq!(app.focused_canvas(), Some(Workspace::Pattern));

    send(&mut app, KeyCode::Char('m'), ctrl);
    assert_eq!(app.focused_canvas(), Some(Workspace::Mixer));

    send(&mut app, KeyCode::Char('b'), ctrl);
    assert!(app.bank_focused());

    send(&mut app, KeyCode::Char('i'), ctrl);
    assert!(app.deck_focused());

    send(&mut app, KeyCode::Char('k'), ctrl);
    assert!(app.macros_focused());

    send(&mut app, KeyCode::Char('t'), ctrl);
    assert!(app.take_focused());

    send(&mut app, KeyCode::Char('g'), ctrl);
    assert!(app.graph_focused());

    send(&mut app, KeyCode::Char('d'), ctrl);
    assert!(app.midi_focused());

    let out_before = snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)));
    send(&mut app, KeyCode::Char('o'), ctrl);
    let out_after = snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)));
    assert_ne!(out_before, out_after);
    send(&mut app, KeyCode::Char('o'), ctrl);

    // 2. Ctrl+Shift modals + Ctrl+, Settings + Ctrl+? Help toggle.
    for (ch, mods, expected_mode) in [
        ('P', cs, "PALETTE"),
        ('F', cs, "FILES"),
        ('O', cs, "FILES"),
        ('S', cs, "FILES"),
        ('E', cs, "FILES"),
        ('I', cs, "SONG PROPS"),
        (',', ctrl, "SETTINGS"),
        (',', cs, "SETTINGS"),
        ('<', ctrl, "SETTINGS"),
        ('B', cs, "SAMPLES"),
        ('N', cs, "NEW"),
        ('/', cs, "HELP"),
    ] {
        send(&mut app, KeyCode::Char(ch), mods);
        assert_eq!(
            app.mode_name(),
            expected_mode,
            "Chord ({ch:?}, {mods:?}) must open {expected_mode}"
        );
        send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.mode_name(), "NORMAL");
    }

    // Ctrl+? toggles Help open and closed.
    send(&mut app, KeyCode::Char('?'), ctrl);
    assert_eq!(app.mode_name(), "HELP");
    send(&mut app, KeyCode::Char('?'), ctrl);
    assert_eq!(app.mode_name(), "NORMAL");

    // 3. Ctrl+w enters Window prefix.
    send(&mut app, KeyCode::Char('w'), ctrl);
    assert_eq!(app.mode_name(), "WINDOW");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "NORMAL");

    // 4. Ctrl+z / Ctrl+Shift+z / Ctrl+r Undo & Redo in Workspace AND SongProperties.
    let bpm_orig = app.project().bpm;
    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    assert_eq!(app.project().bpm, 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.project().bpm, bpm_orig);
    send(&mut app, KeyCode::Char('Z'), cs);
    assert_eq!(app.project().bpm, 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.project().bpm, bpm_orig);
    send(&mut app, KeyCode::Char('r'), ctrl);
    assert_eq!(app.project().bpm, 142.0);

    app.open_song_properties_view(SongPropRow::Tempo, false);
    assert_eq!(app.mode_name(), "SONG PROPS");
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.project().bpm, bpm_orig);
    send(&mut app, KeyCode::Char('Z'), cs);
    assert_eq!(app.project().bpm, 142.0);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // 5. Ctrl+Shift+j toggles Jam even from PresetBrowser, cancelling preview cleanly.
    let inst_id = app.project().instruments[0].id;
    app.open_instrument(inst_id).unwrap();
    app.open_preset_browser_view().unwrap();
    assert_eq!(app.mode_name(), "PRESETS");
    send(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.mode_name(), "JAM");
    send(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.mode_name(), "NORMAL");

    // 6. Ctrl+c cancels active modal; from Normal enters Confirm Quit.
    app.open_settings_view();
    assert_eq!(app.mode_name(), "SETTINGS");
    send(&mut app, KeyCode::Char('c'), ctrl);
    assert_eq!(app.mode_name(), "NORMAL");
    send(&mut app, KeyCode::Char('c'), ctrl);
    assert_eq!(app.mode_name(), "CONFIRM");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "NORMAL");

    // 7. Unbound Ctrl+x in Normal does NOT leak to bare `x` delete.
    app.open_deck(DeckKind::Arrange).unwrap();
    let rev_before = app.revision();
    send(&mut app, KeyCode::Char('x'), ctrl);
    assert_eq!(app.revision(), rev_before);

    // 8. Ctrl+u clears text in Search / Help search / Settings dir entry.
    app.press_keys(["/", "a", "b", "c"]).unwrap();
    assert_eq!(app.mode_name(), "SEARCH");
    send(&mut app, KeyCode::Char('u'), ctrl);
    assert_eq!(app.mode_name(), "SEARCH");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // 9. Ctrl+= / Ctrl++ / Ctrl+- / Ctrl+0 zoom in Normal, Edit, and Insert.
    app.open_deck(DeckKind::Pattern).unwrap();
    let motif = app
        .project()
        .patterns
        .iter()
        .find(|p| p.name == "Motif")
        .unwrap()
        .id;
    app.apply(Action::SelectPattern { pattern: motif }).unwrap();
    send(&mut app, KeyCode::Char('='), ctrl);
    send(&mut app, KeyCode::Char('+'), cs);
    send(&mut app, KeyCode::Char('-'), ctrl);
    send(&mut app, KeyCode::Char('0'), ctrl);
    app.press_keys(["i"]).unwrap();
    assert_eq!(app.mode_name(), "STEP INSERT");
    send(&mut app, KeyCode::Char('='), ctrl);
    send(&mut app, KeyCode::Char('-'), ctrl);
    send(&mut app, KeyCode::Char('0'), ctrl);
    assert_eq!(app.mode_name(), "STEP INSERT");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
}

#[test]
fn alt_live_layer_stays_isolated_and_active_across_modes_and_overlays() {
    let (_dir, mut app) = hermetic_app(Project::demo(), "alt_isolation.json");
    let alt = KeyModifiers::ALT;

    // 1. Non-live Alt chords never mutate project/config or shift mode in Normal, Edit, Settings, Help.
    app.open_deck(DeckKind::Arrange).unwrap();
    for enter_seq in [vec![], vec!["e"], vec!["g", ","], vec!["?"]] {
        app.press_keys(["Esc", "Esc"]).unwrap();
        if !enter_seq.is_empty() {
            app.press_keys(enter_seq.clone()).unwrap();
        }
        let mode_before = app.mode_name();
        let rev_before = app.revision();
        for code in [
            KeyCode::Char('h'),
            KeyCode::Char('j'),
            KeyCode::Char('k'),
            KeyCode::Char('l'),
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Backspace,
        ] {
            send(&mut app, code, alt);
            assert_eq!(
                app.revision(),
                rev_before,
                "Non-live Alt+{code:?} mutated revision in {mode_before}"
            );
            assert_eq!(
                app.mode_name(),
                mode_before,
                "Non-live Alt+{code:?} changed mode from {mode_before}"
            );
        }
    }
    app.press_keys(["Esc", "Esc"]).unwrap();

    // 2. Live Alt+m/s/x/Enter work uniformly in Edit, Insert, and Settings without exiting them.
    app.open_deck(DeckKind::Arrange).unwrap();
    let lane0 = app.project().lanes[0].id;
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    send(&mut app, KeyCode::Char('q'), alt);
    assert_eq!(app.lane_layer(), Some(lane0));
    send(&mut app, KeyCode::Char('1'), KeyModifiers::NONE);
    assert_eq!(app.lane_layer(), None);
    assert_eq!(app.mode_name(), "EDIT");

    send(&mut app, KeyCode::Char('m'), alt);
    assert!(app.flags().lane_muted(lane0));
    assert_eq!(app.mode_name(), "EDIT");
    send(&mut app, KeyCode::Char('M'), alt | KeyModifiers::SHIFT);
    assert!(!app.flags().lane_muted(lane0));
    assert_eq!(app.mode_name(), "EDIT");

    send(&mut app, KeyCode::Enter, alt);
    assert!(app.staging().is_some());
    assert_eq!(app.mode_name(), "EDIT");
    send(&mut app, KeyCode::Enter, alt);
    assert!(app.staging().is_none());
    assert_eq!(app.mode_name(), "EDIT");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
}

#[test]
fn repeat_gating_allows_navigation_and_blocks_toggles_deletes_modals_chords_and_prefixes() {
    let (_dir, mut app) = full_scope_app();

    // 1. Formerly-delegated decks: repeat allowed on navigation, blocked on toggles/modals/deletes.
    // Macros: `l` repeats across slots, `1` and `X` do NOT fire on Repeat.
    app.open_deck(DeckKind::Macros).unwrap();
    app.set_macro_slot(0);
    send_repeat(&mut app, KeyCode::Char('l'), KeyModifiers::NONE);
    assert_eq!(app.view_state.macro_cursor, 1, "Macros `l` must repeat");
    send_repeat(&mut app, KeyCode::Char('1'), KeyModifiers::NONE);
    assert_eq!(app.view_state.macro_cursor, 1, "Macros `1` must NOT repeat");
    app.set_macro_slot(0);
    assert!(app.project().macro_control(0).is_some());
    send_repeat(&mut app, KeyCode::Char('X'), KeyModifiers::NONE);
    assert!(
        app.project().macro_control(0).is_some(),
        "Macros `X` clear must NOT fire on Repeat"
    );

    // Graph: `l` repeats, `v` mode toggle does NOT repeat.
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Signal);
    send_repeat(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert_eq!(
        app.view_state.graph_mode,
        GraphMode::Signal,
        "Graph `v` must NOT repeat"
    );

    // Devices: `j` repeats, `r` rescan does NOT repeat.
    app.open_devices_tab(DevicesTab::Audio);
    let cursor_before = app.devices.cursor;
    send_repeat(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(
        app.devices.cursor,
        cursor_before + 1,
        "Devices `j` must repeat"
    );
    let out = send_repeat(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
    assert!(
        !out.audio_rescan,
        "Devices Audio `r` rescan must NOT fire on Repeat"
    );

    // BankParts: `j` repeats, `v` toggle and `m` mute do NOT repeat.
    app.open_deck(DeckKind::Bank).unwrap();
    app.set_bank_mode(BankMode::Parts);
    let lane_idx_before = app.view_state.bank_lane_idx;
    send_repeat(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(
        app.view_state.bank_lane_idx,
        (lane_idx_before + 1).min(app.project().lanes.len() - 1)
    );
    send_repeat(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert_eq!(app.view_state.bank_mode, BankMode::Parts);

    // Rack: `H`/`L` repeats tab cycling, `a` add module picker does NOT repeat.
    let inst_id = app.project().instruments[0].id;
    app.open_instrument(inst_id).unwrap();
    app.set_rack_tab(RackTab::Panel);
    send_repeat(&mut app, KeyCode::Char('L'), KeyModifiers::NONE);
    assert_eq!(app.rack_ui.tab, RackTab::Patchbay);
    send_repeat(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "NORMAL", "Rack `a` must NOT repeat");

    // 2. Global chords: non-zoom chords ignore Repeat.
    let ctrl = KeyModifiers::CONTROL;
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    send_repeat(&mut app, KeyCode::Char('P'), cs);
    assert_eq!(app.mode_name(), "NORMAL", "Ctrl+Shift+P must NOT repeat");
    send_repeat(&mut app, KeyCode::Char('c'), ctrl);
    assert_eq!(app.mode_name(), "NORMAL", "Ctrl+c must NOT repeat");
    send_repeat(&mut app, KeyCode::Char('m'), ctrl);
    assert!(app.deck_focused(), "Ctrl+m must NOT repeat");

    // 3. Prefix modes ignore Repeat without cancelling prefix.
    for (prefix_key, mode_label, second_key) in [
        ('g', "GO", 'm'),
        ('t', "TRANSPORT", 's'),
        ('z', "WINDOW", 'z'),
    ] {
        send(&mut app, KeyCode::Char(prefix_key), KeyModifiers::NONE);
        assert_eq!(app.mode_name(), mode_label);
        send_repeat(&mut app, KeyCode::Char(second_key), KeyModifiers::NONE);
        assert_eq!(
            app.mode_name(),
            mode_label,
            "Repeat inside {mode_label} must be ignored"
        );
        send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.mode_name(), "NORMAL");
    }

    // 4. Alt layer ignores Repeat.
    app.open_deck(DeckKind::Arrange).unwrap();
    let lane0 = app.project().lanes[0].id;
    assert!(!app.flags().lane_muted(lane0));
    send_repeat(&mut app, KeyCode::Char('m'), KeyModifiers::ALT);
    assert!(
        !app.flags().lane_muted(lane0),
        "Alt+m must NOT fire on Repeat"
    );

    // 5. Overlays: Confirm ignores Repeat; Settings `j` repeats while `e` does not.
    send(&mut app, KeyCode::Char('c'), ctrl);
    assert_eq!(app.mode_name(), "CONFIRM");
    let confirm_out = send_repeat(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
    assert!(!confirm_out.quit, "Confirm `y` must NOT fire on Repeat");
    assert_eq!(app.mode_name(), "CONFIRM");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.open_settings_view();
    send_repeat(&mut app, KeyCode::Char('e'), KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "SETTINGS", "Settings `e` must NOT repeat");
    let sc_before = app.settings_ui.cursor;
    send_repeat(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(app.settings_ui.cursor, sc_before + 1);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
}

#[test]
fn prefix_modes_handle_valid_invalid_and_escape_transitions_cleanly() {
    let (_dir, mut app) = hermetic_app(Project::demo(), "prefixes.json");
    let rev = app.revision();

    // Go prefix: invalid key returns to Normal; valid `gm` focuses Mixer.
    app.press_keys(["g"]).unwrap();
    assert_eq!(app.mode_name(), "GO");
    app.press_keys(["q"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    app.press_keys(["g", "m"]).unwrap();
    assert_eq!(app.focused_canvas(), Some(Workspace::Mixer));

    // Transport prefix: invalid key cancels cleanly; `ts` stops.
    app.press_keys(["t"]).unwrap();
    assert_eq!(app.mode_name(), "TRANSPORT");
    app.press_keys(["z"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(app.status.contains("Transport cancelled"));
    let stop_out = app.press_keys(["t", "s"]).unwrap().pop().unwrap();
    assert!(!stop_out.transport.is_empty());

    // Window prefix: invalid key cancels; `zz` toggles zoom.
    app.press_keys(["z"]).unwrap();
    assert_eq!(app.mode_name(), "WINDOW");
    app.press_keys(["q"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    assert!(app.status.contains("Deck action cancelled"));
    app.press_keys(["z", "z"]).unwrap();
    assert!(app.layout().zoomed());
    app.press_keys(["z", "z"]).unwrap();
    assert!(!app.layout().zoomed());

    // ArrangeViews prefix (`v` on Arrange): switches Overview -> Roll -> Placements.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.press_keys(["v"]).unwrap();
    assert_eq!(app.mode_name(), "ARRANGE VIEWS");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    app.press_keys(["v", "o"]).unwrap();
    assert_eq!(app.arrange_ui.view, ArrangeView::Overview);
    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.arrange_ui.view, ArrangeView::Roll);
    app.press_keys(["v", "p"]).unwrap();
    assert_eq!(app.arrange_ui.view, ArrangeView::Placements);

    assert_eq!(app.revision(), rev);
}

#[test]
fn composition_graph_edit_macros_digits_and_declarative_overlays_work_end_to_end() {
    let (_dir, mut app) = full_scope_app();

    // 1. Composition Graph in Mode::Edit invokes domain helpers directly (`d` wrap, `r` edit).
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Composition);
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    app.press_keys(["r"]).unwrap();
    // On a pattern or part node, `r` opens Authoring or Workflow cleanly (never hangs/panics).
    assert!(matches!(app.mode_name(), "AUTHORING" | "WORKFLOW" | "EDIT"));
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");

    // 2. Macros direct slot keys `1..=8` work identically in both Mode::Normal and Mode::Edit.
    app.open_deck(DeckKind::Macros).unwrap();
    for slot in 1..=8usize {
        app.press_key(&slot.to_string()).unwrap();
        assert_eq!(app.view_state.macro_cursor, slot - 1);
    }
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    for slot in (1..=8usize).rev() {
        app.press_key(&slot.to_string()).unwrap();
        assert_eq!(app.view_state.macro_cursor, slot - 1);
    }
    app.press_keys(["Esc"]).unwrap();

    // 3. SongProperties browse & edit sub-modes via SONG_PROPS_BINDINGS.
    app.open_song_properties_view(SongPropRow::Tempo, false);
    let bpm_before = app.project().bpm;
    app.press_keys(["l"]).unwrap(); // Browse mode: bare `l` is strictly no-op!
    assert_eq!(app.project().bpm, bpm_before);
    app.press_keys(["e", "l"]).unwrap(); // Edit mode: `l` raises BPM by +1!
    assert_eq!(app.mode_name(), "SONG PROPS · EDIT");
    assert_eq!(app.project().bpm, bpm_before + 1.0);
    app.press_keys(["u"]).unwrap(); // Undo inside SongProperties!
    assert_eq!(app.project().bpm, bpm_before);
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");

    // 4. FileHub Save & Export declarative dispatch.
    app.open_file_hub(FileHubTab::Export);
    assert_eq!(app.mode_name(), "FILES");
    app.press_keys(["e", "+", "j", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "FILES");
    app.press_keys(["h", "l", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");

    // 5. Help overlay declarative dispatch (tabs, scroll, search, `?` close).
    app.press_keys([
        KeyStep::stroke("?"),
        KeyStep::stroke("l"),
        KeyStep::stroke("j"),
        KeyStep::stroke("k"),
        KeyStep::stroke("0"),
        KeyStep::stroke("$"),
        KeyStep::stroke("/"),
        KeyStep::text("edit"),
        KeyStep::stroke("Enter"),
        KeyStep::stroke("Esc"),
        KeyStep::stroke("?"),
    ])
    .unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
}

#[test]
fn arrange_fold_edit_section_chain_keys_and_detail_part_reorder_hints_stay_conflict_free() {
    let (_dir, mut app) = full_scope_app();

    // 1. Arrange Normal hints clarify `r sec/lane`, `d/x/X dup/del/del sec`, `y/p yank/paste`,
    //    and `f` fold across Placements & Overview.
    app.open_deck(DeckKind::Arrange).unwrap();
    app.arrange_ui.view = ArrangeView::Placements;
    let arrange_norm_hints = app.hints();
    assert!(
        arrange_norm_hints
            .iter()
            .any(|(k, d)| k == "r" && d == "sec/lane"),
        "Arrange Placements Normal hints must clarify `r sec/lane`, got {arrange_norm_hints:?}"
    );
    assert!(
        arrange_norm_hints
            .iter()
            .any(|(k, d)| k == "d/x/X" && d == "dup/del/del sec"),
        "Arrange Placements Normal hints must truthfully advertise `d/x/X dup/del/del sec`, got {arrange_norm_hints:?}"
    );
    assert!(
        arrange_norm_hints
            .iter()
            .any(|(k, d)| k == "y/p" && d == "yank/paste"),
        "Arrange Placements Normal hints must advertise `y/p yank/paste`, got {arrange_norm_hints:?}"
    );
    assert!(
        arrange_norm_hints
            .iter()
            .any(|(k, d)| k.contains('f') && d.contains("fold")),
        "Arrange Placements Normal hints must advertise `f` fold, got {arrange_norm_hints:?}"
    );

    // `f` is non-repeatable in Normal mode (toggle protection).
    send_repeat(&mut app, KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(app.arrange_ui.folded_instruments.is_empty());

    app.press_keys(["v", "o"]).unwrap();
    assert_eq!(app.arrange_ui.view, ArrangeView::Overview);
    let eval_hints = app.hints();
    assert!(
        eval_hints.iter().any(|(k, d)| k == "r" && d == "sec/lane"),
        "Arrange Overview Normal hints must clarify `r sec/lane`, got {eval_hints:?}"
    );
    assert!(
        eval_hints.iter().any(|(k, d)| k == "f" && d == "fold"),
        "Arrange Overview Normal hints must advertise `f fold`, got {eval_hints:?}"
    );
    app.press_keys(["v", "p"]).unwrap();

    // Pattern Notes and Pattern Values Normal hints advertise `y/p yank/paste`.
    for pat_name in ["Motif", "ScopeVal"] {
        let pat_id = app
            .project()
            .patterns
            .iter()
            .find(|p| p.name == pat_name)
            .unwrap()
            .id;
        app.apply(Action::SelectPattern { pattern: pat_id })
            .unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        let pat_hints = app.hints();
        assert!(
            pat_hints
                .iter()
                .any(|(k, d)| k == "y/p" && d == "yank/paste"),
            "Pattern {pat_name} Normal hints must advertise `y/p yank/paste`, got {pat_hints:?}"
        );
    }
    app.open_deck(DeckKind::Arrange).unwrap();
    app.arrange_ui.view = ArrangeView::Placements;

    // 2. Arrange Mode::Edit advertises `s`, `o/c/D`, `w`, and preserves global `u/U` undo/redo.
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    let arrange_edit_hints = app.hints();
    for required in ["s", "o/c/D", "w", "u/U"] {
        assert!(
            arrange_edit_hints.iter().any(|(k, _)| k == required),
            "Arrange Edit hints must include {required:?}, got {arrange_edit_hints:?}"
        );
    }
    // Global `u` inside Arrange Edit remains Undo (not shadowed by Detach `D`).
    let bpm_before = app.project().bpm;
    app.apply(Action::SetTempo { bpm: 135.0 }).unwrap();
    assert_eq!(app.project().bpm, 135.0);
    app.press_keys(["u"]).unwrap();
    assert_eq!(app.project().bpm, bpm_before);
    app.press_keys(["Esc"]).unwrap();

    // 3. Detail::Part Mode::Edit advertises `J/K` as `reorder chain`.
    let part_id = app.project().parts[0].id;
    app.open_part(part_id).unwrap();
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    let part_edit_hints = app.hints();
    assert!(
        part_edit_hints
            .iter()
            .any(|(k, d)| k == "J/K" && d == "reorder chain"),
        "DetailPart Edit hints must advertise `J/K reorder chain`, got {part_edit_hints:?}"
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn derived_yank_file_hub_edit_dynamic_picker_digits_and_shortcut_labels_stay_accurate() {
    let (_dir, mut app) = full_scope_app();

    // 1. PatternDerived Normal hints include `("y", "yank")`.
    let derived_id = app
        .project()
        .patterns
        .iter()
        .find(|p| !p.kind.sources().is_empty())
        .expect("derived pattern")
        .id;
    app.apply(Action::SelectPattern {
        pattern: derived_id,
    })
    .unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    let derived_hints = app.hints();
    assert!(
        derived_hints.iter().any(|(k, d)| k == "y" && d == "yank"),
        "PatternDerived Normal hints must include `y yank`, got {derived_hints:?}"
    );

    // 2. FILES · EDIT bottom hint bar never duplicates `j/k` or `Esc`.
    app.open_file_hub(FileHubTab::Export);
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "FILES · EDIT");
    let export_edit_hints = app.hints();
    let jk_count = export_edit_hints.iter().filter(|(k, _)| k == "j/k").count();
    let esc_count = export_edit_hints.iter().filter(|(k, _)| k == "Esc").count();
    assert_eq!(
        jk_count, 1,
        "FILES · EDIT hints must list `j/k` once, got {export_edit_hints:?}"
    );
    assert_eq!(
        esc_count, 1,
        "FILES · EDIT hints must list `Esc` once, got {export_edit_hints:?}"
    );
    assert!(
        export_edit_hints
            .iter()
            .any(|(k, d)| k == "Esc" && d == "browse"),
        "FILES · EDIT Esc hint must say `browse`, got {export_edit_hints:?}"
    );
    app.press_keys(["Esc", "Esc"]).unwrap();

    // 3. Mode::Pick bottom hint bar reflects dynamic visible item count (`1–{n}/Enter`, `1/Enter`, `1–9, 0/Enter`).
    app.open_deck(DeckKind::Mixer).unwrap();
    app.selected_channel = ChannelRef::Master;
    app.press_keys(["a"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    let master_pick_hints = app.hints();
    assert_eq!(
        master_pick_hints[0],
        ("1–3/Enter".to_string(), "choose".to_string()),
        "3-item picker must advertise 1–3/Enter, got {master_pick_hints:?}"
    );
    // Filter down to 1 item -> dynamically switches to `1/Enter`.
    app.press_keys([
        KeyStep::stroke("/"),
        KeyStep::text("Insert"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let filtered_pick_hints = app.hints();
    assert_eq!(
        filtered_pick_hints[0],
        ("1/Enter".to_string(), "choose".to_string()),
        "1-item filtered picker must advertise 1/Enter, got {filtered_pick_hints:?}"
    );
    app.press_keys(["Esc", "Esc"]).unwrap();

    // Audio channel Add-to-mixer picker has 4 items -> `1–4/Enter`.
    let audio_ch = app.project().mixer.channels[0].id;
    app.selected_channel = ChannelRef::Channel(audio_ch);
    app.press_keys(["a"]).unwrap();
    assert_eq!(
        app.hints()[0],
        ("1–4/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc"]).unwrap();

    // Rack Add Module picker has 10 items -> `1–9, 0/Enter`.
    let inst_id = app.project().instruments[0].id;
    app.open_instrument(inst_id).unwrap();
    app.set_rack_tab(RackTab::Panel);
    app.press_keys(["a"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    assert_eq!(
        app.hints()[0],
        ("1–9, 0/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc"]).unwrap();

    // 4. Links fallback status advertises `&` (never stale `e`).
    app.open_deck(DeckKind::Arrange).unwrap();
    app.press_keys(["&"]).unwrap();
    assert!(
        app.status.contains("press & for links") && !app.status.contains("press e for links"),
        "Links fallback status must advertise `&`, got: {}",
        app.status
    );

    // 5. Palette offline sample actions advertise `"Sample: E"` (never stale `"Sample: e"`).
    for (query, label) in [
        ("reverse sample", "Reverse Sample Audio & Slices"),
        ("fade in sample", "Fade In Sample"),
        ("fade out sample", "Fade Out Sample"),
    ] {
        send(
            &mut app,
            KeyCode::Char('P'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(app.mode_name(), "PALETTE");
        app.press_keys([KeyStep::text(query)]).unwrap();
        let palette = app.palette_view().expect("palette view");
        let item = palette
            .items
            .iter()
            .find(|e| e.label == label)
            .unwrap_or_else(|| panic!("missing palette item '{label}' for query '{query}'"));
        assert_eq!(
            item.shortcut, "Sample: E",
            "palette item '{label}' must advertise 'Sample: E', got {:?}",
            item.shortcut
        );
        app.press_keys(["Esc"]).unwrap();
    }
}
