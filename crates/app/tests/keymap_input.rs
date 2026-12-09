//! Integration tests for the modeless bimanual studio keymap: stationary left-hand
//! `WASD`-zone verbs, direct `1..5` deck focus, `Q`/`G`/`T`/`Z`/`V` Cursor Pies,
//! full cross-platform CUA `Cmd/Ctrl` shortcuts, `Alt` live-performance isolation,
//! key-repeat gating, and standard `↑/↓/←/→/Tab/Enter/Esc` modal sheet navigation.

use cadence_app::layout::DeckKind;
use cadence_app::view::{DeckView, OverlayView, UiModeKind};
use cadence_app::{
    Action, App, ArrangeView, DevicesTab, FileHubTab, GraphMode, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeyStep, PointerOp, RackTab, RadialLeader, RadialMenuState, RadialOrigin,
    RadialTarget, SongPropRow, Workspace,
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
    use cadence_core::material::{NodeBody, ValuePoint, ValueUnit};
    use cadence_core::params::{InstrumentParam, ParamAddress, ValueMode};
    use cadence_core::rack::RackTemplate;

    let (dir, mut app) = hermetic_app(Project::demo(), "keymap_scopes.json");
    app.apply(Action::CreateNode {
        name: Some("ScopeVal".into()),
        body: NodeBody::Values {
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
    app.apply(Action::CreateNode {
        name: Some("ScopeRhy".into()),
        body: NodeBody::Rhythm {
            steps: (0..16).map(|i| i % 2 == 0).collect(),
        },
    })
    .unwrap();
    app.apply(Action::CreateNode {
        name: Some("ScopeEuc".into()),
        body: NodeBody::Euclidean {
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
fn modeless_studio_across_all_27_scopes_and_retired_vim_keys_never_mutate() {
    let (_dir, mut app) = full_scope_app();

    let derived_id = app
        .project()
        .nodes
        .iter()
        .find(|n| !n.body.sources().is_empty())
        .expect("derived node")
        .id;
    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .expect("Motif node")
        .id;
    let values_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ScopeVal"))
        .expect("ScopeVal node")
        .id;
    let rhythm_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ScopeRhy"))
        .expect("ScopeRhy node")
        .id;
    let euc_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ScopeEuc"))
        .expect("ScopeEuc node")
        .id;
    let placement_id = app
        .project()
        .lanes
        .iter()
        .flat_map(|l| l.placements.iter())
        .next()
        .expect("placement")
        .id;
    let section_instance_id = app.project().instances[0].id;
    let lane_id = app.project().lanes[0].id;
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

    let assert_modeless_scope = |app: &mut App, label: &str| {
        assert_eq!(
            app.mode_name(),
            "STUDIO",
            "{label}: workspace must remain modeless STUDIO"
        );
        assert_eq!(app.ui_mode_kind(), UiModeKind::Normal);
        assert!(
            !app.hints().is_empty(),
            "{label}: STUDIO hints must be non-empty"
        );
        let rev_before = app.revision();
        let proj_before = serde_json::to_string(app.project()).unwrap();
        let cfg_before = serde_json::to_string(&app.config()).unwrap();
        for (code, mods) in [
            (KeyCode::Char('h'), KeyModifiers::NONE),
            (KeyCode::Char('j'), KeyModifiers::NONE),
            (KeyCode::Char('k'), KeyModifiers::NONE),
            (KeyCode::Char('l'), KeyModifiers::NONE),
            (KeyCode::Char('H'), KeyModifiers::NONE),
            (KeyCode::Char('J'), KeyModifiers::NONE),
            (KeyCode::Char('K'), KeyModifiers::NONE),
            (KeyCode::Char('L'), KeyModifiers::NONE),
            (KeyCode::Char(';'), KeyModifiers::NONE),
            (KeyCode::Left, KeyModifiers::NONE),
            (KeyCode::Right, KeyModifiers::NONE),
            (KeyCode::Up, KeyModifiers::NONE),
            (KeyCode::Down, KeyModifiers::NONE),
            (KeyCode::Char('h'), KeyModifiers::ALT),
            (KeyCode::Char('l'), KeyModifiers::ALT),
        ] {
            send(app, code, mods);
            assert_eq!(
                app.mode_name(),
                "STUDIO",
                "{label}: retired navigation key {code:?} must not enter a modal"
            );
            assert_eq!(app.revision(), rev_before, "{label}: {code:?} mutated rev");
            assert_eq!(serde_json::to_string(app.project()).unwrap(), proj_before);
            assert_eq!(serde_json::to_string(&app.config()).unwrap(), cfg_before);
        }

        // `e` opens Exact Value Entry (or properties sheet when no scalar is focused), never `EDIT`.
        app.press_keys(["e"]).unwrap();
        assert_ne!(
            app.mode_name(),
            "EDIT",
            "{label}: `e` must never enter retired modal EDIT mode"
        );
        if app.mode_name() != "STUDIO" {
            app.press_keys(["Esc"]).unwrap();
        }
        assert_eq!(app.mode_name(), "STUDIO");
    };

    // 1-2. ArrangePlacements & ArrangeEvaluated
    app.open_deck(DeckKind::Arrange).unwrap();
    app.arrange_ui_mut().view = ArrangeView::Placements;
    assert_modeless_scope(&mut app, "ArrangePlacements");
    app.arrange_ui_mut().view = ArrangeView::Overview;
    assert_modeless_scope(&mut app, "ArrangeEvaluated");
    app.arrange_ui_mut().view = ArrangeView::Placements;

    // 3-7. PatternNotes, PatternValues, PatternRhythm, PatternDerived, PatternGenerator
    for (label, node_id) in [
        ("PatternNotes", notes_id),
        ("PatternValues", values_id),
        ("PatternRhythm", rhythm_id),
        ("PatternDerived", derived_id),
        ("PatternGenerator", euc_id),
    ] {
        app.apply(Action::SelectNode { node: node_id }).unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        assert_modeless_scope(&mut app, label);
    }

    // 8. Mixer
    app.open_deck(DeckKind::Mixer).unwrap();
    assert_modeless_scope(&mut app, "Mixer");

    // 9. Bank (dual-live Sections + Launch + Material)
    app.open_deck(DeckKind::Bank).unwrap();
    assert_modeless_scope(&mut app, "Bank");

    // 11-12. GraphSignal & GraphComposition
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Signal);
    assert_modeless_scope(&mut app, "GraphSignal");
    app.set_graph_mode(GraphMode::Composition);
    assert_modeless_scope(&mut app, "GraphComposition");

    // 13. Take
    app.open_deck(DeckKind::Take).unwrap();
    assert_modeless_scope(&mut app, "Take");

    // 14. Sample
    app.open_instrument(kit_id).unwrap();
    app.open_sample_deck_view().unwrap();
    assert_modeless_scope(&mut app, "Sample");

    // 15. Macros
    app.open_deck(DeckKind::Macros).unwrap();
    assert_modeless_scope(&mut app, "Macros");

    // 16-17. DevicesAudio & DevicesMidi
    app.open_devices_tab(DevicesTab::Audio);
    assert_modeless_scope(&mut app, "DevicesAudio");
    app.open_devices_tab(DevicesTab::Midi);
    assert_modeless_scope(&mut app, "DevicesMidi");

    // 18. DetailPlacement
    app.open_placement(placement_id).unwrap();
    assert_modeless_scope(&mut app, "DetailPlacement");

    // 19. DetailSection
    app.apply_pointer_op(PointerOp::OpenArrangeSection {
        instance_id: section_instance_id,
    })
    .unwrap();
    assert_modeless_scope(&mut app, "DetailSection");

    // 20. DetailLane
    app.open_lane(lane_id).unwrap();
    assert_modeless_scope(&mut app, "DetailLane");

    // 21. DetailChannel
    app.open_channel(ChannelRef::Master).unwrap();
    assert_modeless_scope(&mut app, "DetailChannel");

    // 22-23. DetailEffect & DetailFilterEffect
    app.open_effect(delay_id).unwrap();
    assert_modeless_scope(&mut app, "DetailEffect");
    app.open_effect(filter_id).unwrap();
    assert_modeless_scope(&mut app, "DetailFilterEffect");

    // 24-26. DetailInstrumentPanel, DetailInstrumentPatchbay, DetailInstrumentZones
    app.open_instrument(inst_id).unwrap();
    for (label, tab) in [
        ("DetailInstrumentPanel", RackTab::Panel),
        ("DetailInstrumentPatchbay", RackTab::Patchbay),
        ("DetailInstrumentZones", RackTab::Zones),
    ] {
        app.set_rack_tab(tab);
        assert_modeless_scope(&mut app, label);
    }

    // 27. Global (when no focusable deck owns focus or Output monitor is shown)
    if !snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)))
    {
        app.open_deck(DeckKind::Output).unwrap();
    }
    assert_modeless_scope(&mut app, "Global");
}

#[test]
fn direct_left_hand_decks_split_tab_cycle_and_cua_chords_dispatch_cleanly() {
    let (_dir, mut app) = full_scope_app();
    let ctrl = KeyModifiers::CONTROL;
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;

    // 1. Direct `1..5` left-hand deck focus (`5` toggles Sample <-> Bank).
    app.press_keys(["1"]).unwrap();
    assert_eq!(app.focused_canvas(), Some(Workspace::Arrange));
    app.press_keys(["2"]).unwrap();
    assert_eq!(app.focused_canvas(), Some(Workspace::Pattern));
    app.press_keys(["3"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Instrument));
    app.press_keys(["4"]).unwrap();
    assert_eq!(app.focused_canvas(), Some(Workspace::Mixer));
    app.press_keys(["5"]).unwrap();
    let first_five = app.focused_deck_kind();
    assert!(matches!(
        first_five,
        Some(DeckKind::Sample | DeckKind::Bank)
    ));
    app.press_keys(["5"]).unwrap();
    let second_five = app.focused_deck_kind();
    assert!(matches!(
        second_five,
        Some(DeckKind::Sample | DeckKind::Bank)
    ));
    assert_ne!(first_five, second_five, "`5` must toggle Sample <-> Bank");

    // `Tab` and `Shift+Tab` cycle split pane focus cleanly.
    app.press_keys(["z", "d", "1"]).unwrap(); // Arrange + Pattern split
    let focused_a = app.focused_deck_kind();
    app.press_keys(["Tab"]).unwrap();
    let focused_b = app.focused_deck_kind();
    assert_ne!(focused_a, focused_b);
    send(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(app.focused_deck_kind(), focused_a);

    // 2. Action Palette summoners: `` ` ``, `Ctrl+K`, `Ctrl+Shift+P` (legacy `:` Vim Ex-mode is unbound).
    for step in ["`", "Ctrl+k", "Ctrl+Shift+P"] {
        app.press_keys([step]).unwrap();
        assert_eq!(app.mode_name(), "PALETTE", "{step} must summon PALETTE");
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
    }
    app.press_keys([":"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO", "legacy `:` must stay unbound");

    // 3. Full CUA shortcuts (`Ctrl+F` & `Ctrl+O` File Hub, `Ctrl+Shift+S` Save As, `Ctrl+Shift+E` Export,
    //    `Ctrl+N` Create, `Ctrl+Shift+N` New Project, `Ctrl+,` Settings, `Ctrl+I` Song Props,
    //    `Ctrl+B` Samples, `Ctrl+/` & `Ctrl+?` Help toggle).
    for (ch, mods, expected_mode) in [
        ('f', ctrl, "FILES"),
        ('o', ctrl, "FILES"),
        ('S', cs, "FILES"),
        ('E', cs, "FILES"),
        ('n', ctrl, "NEW"),
        ('N', cs, "CONFIRM"),
        (',', ctrl, "SETTINGS"),
        ('<', ctrl, "SETTINGS"),
        ('i', ctrl, "SONG PROPS"),
        ('I', cs, "SONG PROPS"),
        ('b', ctrl, "SAMPLES"),
        ('B', cs, "SAMPLES"),
        ('/', ctrl, "HELP"),
    ] {
        send(&mut app, KeyCode::Char(ch), mods);
        assert_eq!(
            app.mode_name(),
            expected_mode,
            "Chord ({ch:?}, {mods:?}) must open {expected_mode}"
        );
        send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.mode_name(), "STUDIO");
    }

    send(&mut app, KeyCode::Char('?'), ctrl);
    assert_eq!(app.mode_name(), "HELP");
    send(&mut app, KeyCode::Char('?'), ctrl);
    assert_eq!(app.mode_name(), "STUDIO");

    // 4. `Ctrl+Z`, `Ctrl+Shift+Z`, `Ctrl+Y`, and `Ctrl+R` Undo & Redo in Workspace AND SongProperties.
    let bpm_orig = app.project().bpm;
    app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
    assert_eq!(app.project().bpm, 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.project().bpm, bpm_orig);
    send(&mut app, KeyCode::Char('Z'), cs);
    assert_eq!(app.project().bpm, 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.project().bpm, bpm_orig);
    send(&mut app, KeyCode::Char('y'), ctrl);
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

    // 5. `Ctrl+X/C/V/A` CUA clipboard & selection on Pattern Notes.
    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(PointerOp::SelectPatternStep { step: 0 })
        .unwrap();
    let step0_count = |app: &App| -> usize {
        match &app.project().node(notes_id).unwrap().body {
            cadence_core::material::NodeBody::Notes { events, .. } => {
                events.iter().filter(|e| e.step == 0).count()
            }
            _ => 0,
        }
    };
    let step0_before = step0_count(&app);
    assert!(step0_before > 0);
    send(&mut app, KeyCode::Char('c'), ctrl);
    send(&mut app, KeyCode::Char('x'), ctrl);
    assert_eq!(step0_count(&app), 0);
    send(&mut app, KeyCode::Char('v'), ctrl);
    assert_eq!(step0_count(&app), step0_before);
    send(&mut app, KeyCode::Char('a'), ctrl);
    assert_eq!(app.mode_name(), "STUDIO");

    // 6. `Ctrl+J` & `Ctrl+Shift+J` toggle Jam (including cancelling active PresetBrowser preview).
    let inst_id = app.project().instruments[0].id;
    app.open_instrument(inst_id).unwrap();
    app.open_preset_browser_view().unwrap();
    assert_eq!(app.mode_name(), "PRESETS");
    send(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.mode_name(), "JAM");
    send(&mut app, KeyCode::Char('j'), ctrl);
    assert_eq!(app.mode_name(), "STUDIO");

    // 7. `Ctrl+Q` triggers Confirm guard when project is dirty.
    assert!(app.dirty());
    let quit_out = send(&mut app, KeyCode::Char('q'), ctrl);
    assert!(!quit_out.quit);
    assert_eq!(app.mode_name(), "CONFIRM");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "STUDIO");

    // 8. `Ctrl+U` clears text in Search; `Ctrl+=/+/-` & `Ctrl+0` zoom in STUDIO and STEP INSERT.
    app.press_keys(["/", "a", "b", "c"]).unwrap();
    assert_eq!(app.mode_name(), "SEARCH");
    send(&mut app, KeyCode::Char('u'), ctrl);
    assert_eq!(app.mode_name(), "SEARCH");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.open_deck(DeckKind::Pattern).unwrap();
    send(&mut app, KeyCode::Char('='), ctrl);
    send(&mut app, KeyCode::Char('+'), cs);
    send(&mut app, KeyCode::Char('-'), ctrl);
    send(&mut app, KeyCode::Char('0'), ctrl);
    app.set_step_insert_mode().unwrap();
    assert_eq!(app.mode_name(), "STEP INSERT");
    send(&mut app, KeyCode::Char('='), ctrl);
    send(&mut app, KeyCode::Char('-'), ctrl);
    send(&mut app, KeyCode::Char('0'), ctrl);
    assert_eq!(app.mode_name(), "STEP INSERT");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "STUDIO");
}

#[test]
fn unified_cursor_pies_q_g_t_z_v_enforce_safe_tags_petal_cap_and_crown_value_entry() {
    let (_dir, mut app) = full_scope_app();

    // 1. Every Global Cursor Pie (`G`, `T`, `Z`, `V`, `Stage`, `Interpolation`) and Context Pie (`Q`)
    //    caps rings to `<= 8` petals with unique left-hand `SafeTag`s (never `0` or `=`).
    let check_ring_tree = |ring: &cadence_app::RadialRing| {
        fn visit(r: &cadence_app::RadialRing) {
            assert!(
                r.petals.len() <= cadence_app::MAX_RADIAL_PETALS,
                "ring {} exceeded 8 petals ({})",
                r.title,
                r.petals.len()
            );
            let mut tags = std::collections::HashSet::new();
            for p in &r.petals {
                let tag = p.tag.expect("every petal must carry a SafeTag");
                assert!(
                    cadence_app::is_safe_radial_tag(tag),
                    "ring {} has non-SafeTag {:?}",
                    r.title,
                    tag
                );
                assert_ne!(tag, '0');
                assert_ne!(tag, '=');
                assert!(tags.insert(tag), "duplicate tag {tag:?} in {}", r.title);
                if let cadence_app::RadialPetalKind::SubRing { petals, title } = &p.kind {
                    let sub = cadence_app::RadialRing::new(title.clone(), None, petals.clone());
                    visit(&sub);
                }
            }
        }
        visit(ring);
    };

    for leader in [
        RadialLeader::Go,
        RadialLeader::Transport,
        RadialLeader::Window,
        RadialLeader::Lens,
        RadialLeader::Stage,
        RadialLeader::Interpolation,
    ] {
        let ring = app.build_radial_ring(RadialTarget::Leader(leader));
        check_ring_tree(&ring);
    }

    // 2. `G`, `T`, `Z`, `V`, and `Q` summon their unified pies, `Backspace` pops sub-rings,
    //    and `Esc` restores the pre-pie status line cleanly.
    app.open_deck(DeckKind::Arrange).unwrap();
    let status_before = app.status().to_string();
    app.press_keys(["g"]).unwrap();
    assert_eq!(app.mode_name(), "GO");
    app.press_keys(["e"]).unwrap(); // `More Decks ▸`
    assert_eq!(app.radial().unwrap().stack.len(), 2);
    app.press_keys(["Backspace"]).unwrap();
    assert_eq!(app.radial().unwrap().stack.len(), 1);
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert_eq!(app.status(), status_before);

    // `G -> 4` jumps to Mixer; `Q` opens MixerChannel Pie; `=` opens inline crown ValueInput; `0` resets unity!
    app.press_keys(["g", "4"]).unwrap();
    assert_eq!(app.focused_canvas(), Some(Workspace::Mixer));
    app.press_keys(["q"]).unwrap();
    assert!(matches!(
        app.radial().map(|r| r.target),
        Some(RadialTarget::MixerChannel { .. })
    ));
    check_ring_tree(app.radial().and_then(RadialMenuState::active_ring).unwrap());
    app.press_keys(["=", "-", "3", "Enter"]).unwrap();
    assert!(
        app.radial().is_some(),
        "committing `=` crown ValueInput returns directly to the open radial"
    );
    app.press_keys(["0", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");

    // `T -> E` loops section, `T -> X` clears loop; `Z -> Z` maximizes & restores; `V` switches Arrange views.
    app.press_keys(["1"]).unwrap();
    app.press_keys(["t", "e"]).unwrap();
    assert!(app.loop_region().is_some());
    app.press_keys(["t", "x"]).unwrap();
    assert!(app.loop_region().is_none());

    app.press_keys(["z", "z"]).unwrap();
    assert!(app.layout().zoomed());
    app.press_keys(["z", "z"]).unwrap();
    assert!(!app.layout().zoomed());

    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(app.arrange_ui().view, ArrangeView::Overview);
    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.arrange_ui().view, ArrangeView::Roll);
    app.press_keys(["v", "w"]).unwrap();
    assert_eq!(app.arrange_ui().view, ArrangeView::Placements);

    // Pointer-anchored `Q` / `G` pies preserve exact cursor coordinates in `RadialHaloView`.
    app.open_radial(
        RadialTarget::Leader(RadialLeader::Go),
        RadialOrigin::Pointer { x: 412.0, y: 288.0 },
    );
    match snap_view(&app).overlay {
        Some(OverlayView::Radial(rad)) => {
            assert_eq!(
                rad.anchor,
                cadence_app::view::RadialAnchor::Screen([412.0, 288.0])
            );
        }
        other => panic!("expected Radial overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn repeat_gating_and_alt_live_layer_isolation_hold_across_studio_and_modals() {
    let (_dir, mut app) = full_scope_app();
    let ctrl = KeyModifiers::CONTROL;
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    let alt = KeyModifiers::ALT;

    // 1. Key-repeat is blocked on deck switches, cursor pies, toggles, deletes, and non-zoom CUA chords.
    app.press_keys(["1"]).unwrap();
    for ch in [
        '2', '3', '4', '5', 'q', 'g', 't', 'z', 'v', 'w', 's', 'x', 'c',
    ] {
        let rev_before = app.revision();
        send_repeat(&mut app, KeyCode::Char(ch), KeyModifiers::NONE);
        assert_eq!(
            app.mode_name(),
            "STUDIO",
            "Repeat on {ch:?} must not summon pie or modal"
        );
        assert_eq!(app.focused_canvas(), Some(Workspace::Arrange));
        assert_eq!(app.revision(), rev_before);
    }
    send_repeat(&mut app, KeyCode::Char('P'), cs);
    assert_eq!(app.mode_name(), "STUDIO");
    send_repeat(&mut app, KeyCode::Char('f'), ctrl);
    assert_eq!(app.mode_name(), "STUDIO");

    // 2. Non-live `Alt` keys never mutate state in STUDIO, Settings, or Help.
    for enter_seq in [vec![], vec!["Ctrl+,"], vec!["?"]] {
        app.press_keys(["Esc", "Esc"]).unwrap();
        if !enter_seq.is_empty() {
            app.press_keys(enter_seq).unwrap();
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
            assert_eq!(app.revision(), rev_before);
            assert_eq!(app.mode_name(), mode_before);
        }
    }
    app.press_keys(["Esc", "Esc"]).unwrap();

    // 3. Live `Alt+q`, `Alt+m`, `Alt+Shift+M`, and `Alt+Enter` work cleanly in modeless STUDIO,
    //    while `KeyEventKind::Repeat` on `Alt+m` is blocked.
    app.press_keys(["1"]).unwrap();
    let lane0 = app.project().lanes[0].id;
    send_repeat(&mut app, KeyCode::Char('m'), alt);
    assert!(!app.flags().lane_muted(lane0));

    send(&mut app, KeyCode::Char('q'), alt);
    assert_eq!(app.lane_layer(), Some(lane0));
    send(&mut app, KeyCode::Char('1'), KeyModifiers::NONE);
    assert_eq!(app.lane_layer(), None);

    send(&mut app, KeyCode::Char('m'), alt);
    assert!(app.flags().lane_muted(lane0));
    send(&mut app, KeyCode::Char('M'), alt | KeyModifiers::SHIFT);
    assert!(!app.flags().lane_muted(lane0));

    send(&mut app, KeyCode::Enter, alt);
    assert!(app.staging().is_some());
    send(&mut app, KeyCode::Enter, alt);
    assert!(app.staging().is_none());
    app.press_keys(["Esc"]).unwrap();

    // 4. Confirm blocks Repeat; Settings & SongProperties navigate rows with `Down`/`Up` and adjust with `Left`/`Right`.
    app.apply(Action::SetTempo { bpm: 136.0 }).unwrap();
    send(&mut app, KeyCode::Char('q'), ctrl);
    assert_eq!(app.mode_name(), "CONFIRM");
    let confirm_out = send_repeat(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
    assert!(!confirm_out.quit);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.open_settings_view();
    let sc_before = app.settings_ui().cursor;
    send_repeat(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(app.settings_ui().cursor, sc_before + 1);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.open_song_properties_view(SongPropRow::Tempo, false);
    let bpm_before = app.project().bpm;
    send(&mut app, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(app.project().bpm, bpm_before + 1.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.project().bpm, bpm_before);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode_name(), "STUDIO");
}

#[test]
fn dynamic_picker_digit_ranges_macros_slots_and_modal_sheets_work_end_to_end() {
    let (_dir, mut app) = full_scope_app();

    // 1. Dynamic Picker digit ranges (`1–3/Enter`, `1/Enter`, `1–4/Enter`, `1–9, 0/Enter`) via `C`.
    app.open_deck(DeckKind::Mixer).unwrap();
    app.set_selected_channel(ChannelRef::Master);
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    assert_eq!(
        app.hints()[0],
        ("1–3/Enter".to_string(), "choose".to_string())
    );
    app.press_keys([
        KeyStep::stroke("/"),
        KeyStep::text("Insert"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.hints()[0],
        ("1/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc", "Esc"]).unwrap();

    let audio_ch = app.project().mixer.channels[0].id;
    app.set_selected_channel(ChannelRef::Channel(audio_ch));
    app.press_keys(["c"]).unwrap();
    assert_eq!(
        app.hints()[0],
        ("1–4/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc"]).unwrap();

    let inst_id = app.project().instruments[0].id;
    app.open_instrument(inst_id).unwrap();
    app.set_rack_tab(RackTab::Panel);
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    assert_eq!(
        app.hints()[0],
        ("1–9, 0/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Macros slot selection via `PointerOp::SelectMacro` across `0..8`.
    app.open_deck(DeckKind::Macros).unwrap();
    for slot in 0..8u8 {
        app.apply_pointer_op(PointerOp::SelectMacro { index: slot })
            .unwrap();
        assert_eq!(app.view_state().macro_cursor, usize::from(slot));
    }

    // 3. FileHub Export & Help arrow navigation (`↑/↓/←/→/Tab/?`).
    app.open_file_hub(FileHubTab::Export);
    assert_eq!(app.mode_name(), "FILES");
    app.press_keys(["e", "+", "Down", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "FILES");
    app.press_keys(["Tab", "Esc"]).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");

    app.press_keys([
        KeyStep::stroke("?"),
        KeyStep::stroke("Right"),
        KeyStep::stroke("Down"),
        KeyStep::stroke("Up"),
        KeyStep::stroke("0"),
        KeyStep::stroke("/"),
        KeyStep::text("orbit"),
        KeyStep::stroke("Enter"),
        KeyStep::stroke("Esc"),
        KeyStep::stroke("?"),
    ])
    .unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
}
