//! Integration tests for the modeless bimanual studio keymap: stationary left-hand
//! `WASD`-zone verbs, direct `1..5` deck focus, `Q`/`G`/`T`/`Z`/`V` Cursor Pies,
//! full cross-platform CUA `Cmd/Ctrl` shortcuts, `Alt` live-performance isolation,
//! key-repeat gating, and standard `↑/↓/←/→/Tab/Enter/Esc` modal sheet navigation.

use cadence_app::layout::DeckKind;
use cadence_app::view::{DeckView, OverlayView, UiModeKind};
use cadence_app::StudioCommand;
use cadence_app::{
    App, ArrangeView, DevicesTab, FileHubTab, GraphMode, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeyStep, RackTab, RadialLeader, RadialMenuState, RadialOrigin, RadialTarget,
    SongPropRow, Workspace,
};
use cadence_core::material::Project;
use cadence_core::mixer::{EffectKind, RackRef, RackRole};
use cadence_core::runtime::AudioSnapshot;

fn hermetic_app(project: Project, filename: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join(filename);
    let app = App::new_in_memory(project, save_path).unwrap();
    (dir, app)
}

fn send(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> cadence_app::Outcome {
    app.key(KeyEvent::new(code, modifiers)).unwrap()
}

fn send_repeat(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> cadence_app::Outcome {
    app.key(KeyEvent::new_with_kind(
        code,
        modifiers,
        KeyEventKind::Repeat,
    ))
    .unwrap()
}

fn snap_view(app: &App) -> cadence_app::view::FrameView {
    let snap = AudioSnapshot {
        playing: app.playback().playing(),
        absolute_step: app.playback().transport_step(),
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    app.frame_view(&snap, "Keymap Input Test · 48 kHz")
}

/// Build a hermetic demo project seeded with every entity kind needed to reach all 27 scopes.
fn full_scope_app() -> (tempfile::TempDir, App) {
    use cadence_app::workflow::SoundChoice;
    use cadence_core::material::{NodeBody, ValuePoint, ValueUnit};
    use cadence_core::params::{InstrumentParam, ParamRef, ValueMode};
    use cadence_core::rack::RackTemplate;

    let (dir, mut app) = hermetic_app(Project::demo(), "keymap_scopes.json");
    app.author(cadence_app::MaterialEdit::CreateNode {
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
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("ScopeRhy".into()),
        body: NodeBody::Rhythm {
            steps: (0..16).map(|i| i % 2 == 0).collect(),
        },
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("ScopeEuc".into()),
        body: NodeBody::Euclidean {
            pulses: 5,
            steps: 16,
            rotation: 0,
        },
    })
    .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "ScopeKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Kit)),
    })
    .unwrap();
    app.author(cadence_app::RackOp::AddEffect {
        rack: RackRef::Master,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    app.author(cadence_app::RackOp::AddEffect {
        rack: RackRef::Master,
        kind: cadence_core::mixer::EffectKindTag::Delay,
    })
    .unwrap();
    let voice_rack = app
        .document()
        .project()
        .voice_racks()
        .next()
        .expect("first demo voice rack");
    let rack_id = voice_rack.id;
    let cutoff = InstrumentParam::parse_for_rack(
        "cutoff",
        voice_rack.voice_patch().expect("voice patch"),
        true,
    )
    .expect("cutoff param on first demo voice rack");
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::from_voice(rack_id, cutoff),
        min: 0.1,
        max: 0.9,
    })
    .unwrap();
    (dir, app)
}

#[test]
fn modeless_studio_across_all_27_scopes_leaves_unbound_motion_keys_inert() {
    let (_dir, mut app) = full_scope_app();

    let derived_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| !n.body.sources().is_empty())
        .expect("derived node")
        .id;
    let notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .expect("Motif node")
        .id;
    let values_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ScopeVal"))
        .expect("ScopeVal node")
        .id;
    let rhythm_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ScopeRhy"))
        .expect("ScopeRhy node")
        .id;
    let euc_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ScopeEuc"))
        .expect("ScopeEuc node")
        .id;
    let placement_id = app
        .document()
        .project()
        .lanes
        .iter()
        .flat_map(|l| l.placements.iter())
        .next()
        .expect("placement")
        .id;
    let section_instance_id = app.document().project().instances[0].id;
    let lane_id = app.document().project().lanes[0].id;
    let voice_rack_id = app
        .document()
        .project()
        .voice_racks()
        .next()
        .expect("voice rack")
        .id;
    let kit_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "ScopeKit")
        .expect("ScopeKit")
        .id;
    let filter_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Filter(_)))
        .expect("filter")
        .id;
    let delay_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("delay")
        .id;

    let assert_modeless_scope = |app: &mut App, label: &str| {
        assert_eq!(
            app.bindings().mode_name(),
            "STUDIO",
            "{label}: workspace must remain modeless STUDIO"
        );
        assert_eq!(
            app.frame_view(&Default::default(), "").chrome.mode_kind,
            UiModeKind::Normal
        );
        assert!(
            !app.commands().hints().is_empty(),
            "{label}: STUDIO hints must be non-empty"
        );
        let rev_before = app.document().revision();
        let proj_before = app.document().project().clone();
        let cfg_before = app.config().clone();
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
                app.bindings().mode_name(),
                "STUDIO",
                "{label}: unbound motion key {code:?} must stay in STUDIO"
            );
            assert_eq!(
                app.document().revision(),
                rev_before,
                "{label}: {code:?} mutated rev"
            );
            assert_eq!(app.document().project(), &proj_before);
            assert_eq!(app.config(), &cfg_before);
        }

        // `e` opens Exact Value Entry (or properties sheet when no scalar is focused), staying modeless.
        app.press_keys(["e"]).unwrap();
        assert_ne!(
            app.bindings().mode_name(),
            "EDIT",
            "{label}: `e` must stay modeless and never report EDIT"
        );
        if app.bindings().mode_name() != "STUDIO" {
            app.press_keys(["Esc"]).unwrap();
        }
        assert_eq!(app.bindings().mode_name(), "STUDIO");
    };

    // 1-2. ArrangePlacements & ArrangeEvaluated
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Placements,
    })
    .unwrap();
    assert_modeless_scope(&mut app, "ArrangePlacements");
    app.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Overview,
    })
    .unwrap();
    assert_modeless_scope(&mut app, "ArrangeEvaluated");
    app.view(cadence_app::ViewOp::SetArrangeView {
        view: ArrangeView::Placements,
    })
    .unwrap();

    // 3-7. PatternNotes, PatternValues, PatternRhythm, PatternDerived, PatternGenerator
    for (label, node_id) in [
        ("PatternNotes", notes_id),
        ("PatternValues", values_id),
        ("PatternRhythm", rhythm_id),
        ("PatternDerived", derived_id),
        ("PatternGenerator", euc_id),
    ] {
        app.view(cadence_app::ViewOp::SelectNode { node: node_id })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        assert_modeless_scope(&mut app, label);
    }

    // 8. Mixer
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    assert_modeless_scope(&mut app, "Mixer");

    // 9. Bank (dual-live Sections + Launch + Material)
    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    assert_modeless_scope(&mut app, "Bank");

    // 11-12. GraphSignal & GraphComposition
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
        .unwrap();
    assert_modeless_scope(&mut app, "GraphSignal");
    app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
        .unwrap();
    assert_modeless_scope(&mut app, "GraphComposition");

    // 13. Take
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    assert_modeless_scope(&mut app, "Take");

    // 14. Sample
    app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
        .unwrap();
    app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
        .unwrap();
    assert_modeless_scope(&mut app, "Sample");

    // 15. Macros
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    assert_modeless_scope(&mut app, "Macros");

    // 16-17. DevicesAudio & DevicesMidi
    app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
        .unwrap();
    assert_modeless_scope(&mut app, "DevicesAudio");
    app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
        .unwrap();
    assert_modeless_scope(&mut app, "DevicesMidi");

    // 18. DetailPlacement
    app.studio(StudioCommand::OpenPlacement(placement_id))
        .unwrap();
    assert_modeless_scope(&mut app, "DetailPlacement");

    // 19. DetailSection
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection {
        instance_id: section_instance_id,
    })
    .unwrap();
    assert_modeless_scope(&mut app, "DetailSection");

    // 20. DetailLane
    app.studio(StudioCommand::InspectLane(lane_id)).unwrap();
    assert_modeless_scope(&mut app, "DetailLane");

    // 21. DetailBusRack
    app.studio(StudioCommand::OpenRack(RackRef::Master))
        .unwrap();
    assert_modeless_scope(&mut app, "DetailBusRack");

    // 22-23. DetailEffect & DetailFilterEffect
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    assert_modeless_scope(&mut app, "DetailEffect");
    app.studio(StudioCommand::OpenEffect(filter_id)).unwrap();
    assert_modeless_scope(&mut app, "DetailFilterEffect");

    // 24-26. DetailRackPanel, DetailRackPatchbay, DetailRackZones
    app.studio(StudioCommand::OpenRack(RackRef::Rack(voice_rack_id)))
        .unwrap();
    for (label, tab) in [
        ("DetailRackPanel", RackTab::Panel),
        ("DetailRackPatchbay", RackTab::Patchbay),
        ("DetailRackZones", RackTab::Zones),
    ] {
        app.studio(StudioCommand::SetRackTab(tab)).unwrap();
        assert_modeless_scope(&mut app, label);
    }

    // Output uses the global key bindings.
    if !snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)))
    {
        app.studio(StudioCommand::GoDeck(DeckKind::Output)).unwrap();
    }
    assert_modeless_scope(&mut app, "Global");
}

#[test]
fn direct_left_hand_decks_split_tab_cycle_and_cua_chords_dispatch_cleanly() {
    let (_dir, mut app) = full_scope_app();
    let ctrl = KeyModifiers::CONTROL;
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;

    // 1. Direct `1..5` left-hand deck focus (`5` always focuses Sample; `G → W` focuses Bank).
    app.press_keys(["1"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_canvas(),
        Some(Workspace::Arrange)
    );
    app.press_keys(["2"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_canvas(),
        Some(Workspace::Pattern)
    );
    app.press_keys(["3"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack)
    );
    app.press_keys(["4"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_canvas(),
        Some(Workspace::Mixer)
    );
    app.press_keys(["5"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Sample),
        "`5` must focus Sample consistently with G → 5 and tile lens switchers"
    );
    app.press_keys(["g", "w"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Bank),
        "`G → W` must focus Bank"
    );

    // `Tab` and `Shift+Tab` cycle split pane focus cleanly.
    app.press_keys(["z", "d", "1"]).unwrap(); // Arrange + Pattern split
    let focused_a = app.editor().workspace().focused_deck_kind();
    app.press_keys(["Tab"]).unwrap();
    let focused_b = app.editor().workspace().focused_deck_kind();
    assert_ne!(focused_a, focused_b);
    send(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(app.editor().workspace().focused_deck_kind(), focused_a);

    // 2. Action Palette summoners: `` ` ``, `Ctrl+K`, `Ctrl+Shift+P` (`:` stays unbound).
    for step in ["`", "Ctrl+k", "Ctrl+Shift+P"] {
        app.press_keys([step]).unwrap();
        assert_eq!(
            app.bindings().mode_name(),
            "PALETTE",
            "{step} must summon PALETTE"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
    }
    app.press_keys([":"]).unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "STUDIO",
        "`:` must stay unbound"
    );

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
            app.bindings().mode_name(),
            expected_mode,
            "Chord ({ch:?}, {mods:?}) must open {expected_mode}"
        );
        send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.bindings().mode_name(), "STUDIO");
    }

    send(&mut app, KeyCode::Char('?'), ctrl);
    assert_eq!(app.bindings().mode_name(), "HELP");
    send(&mut app, KeyCode::Char('?'), ctrl);
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 4. `Ctrl+Z`, `Ctrl+Shift+Z`, `Ctrl+Y`, and `Ctrl+R` Undo & Redo in Workspace AND SongProperties.
    let bpm_orig = app.document().project().bpm.as_f64();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 142.0 })
        .unwrap();
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), bpm_orig);
    send(&mut app, KeyCode::Char('Z'), cs);
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), bpm_orig);
    send(&mut app, KeyCode::Char('y'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), bpm_orig);
    send(&mut app, KeyCode::Char('r'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);

    app.studio(StudioCommand::SongProperties {
        row: SongPropRow::Tempo,
        edit: false,
    })
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "SONG PROPS");
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), bpm_orig);
    send(&mut app, KeyCode::Char('Z'), cs);
    assert_eq!(app.document().project().bpm.as_f64(), 142.0);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // 5. `Ctrl+X/C/V/A` CUA clipboard & selection on Pattern Notes.
    let notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: notes_id })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();
    let step0_count = |app: &App| -> usize {
        match &app.document().project().node(notes_id).unwrap().body {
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
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 6. `Ctrl+J` & `Ctrl+Shift+J` toggle Jam (including cancelling active PresetBrowser preview).
    let voice_rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(voice_rack_id)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    send(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.bindings().mode_name(), "JAM");
    send(&mut app, KeyCode::Char('j'), ctrl);
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 7. `Ctrl+Q` triggers Confirm guard when project is dirty.
    assert!(app.document().dirty());
    let quit_out = send(&mut app, KeyCode::Char('q'), ctrl);
    assert!(!quit_out.quit);
    assert_eq!(app.bindings().mode_name(), "CONFIRM");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 8. `Ctrl+U` clears text in Search; `Ctrl+=/+/-` & `Ctrl+0` zoom in STUDIO and STEP INSERT.
    app.press_keys(["/", "a", "b", "c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SEARCH");
    send(&mut app, KeyCode::Char('u'), ctrl);
    assert_eq!(app.bindings().mode_name(), "SEARCH");
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    send(&mut app, KeyCode::Char('='), ctrl);
    send(&mut app, KeyCode::Char('+'), cs);
    send(&mut app, KeyCode::Char('-'), ctrl);
    send(&mut app, KeyCode::Char('0'), ctrl);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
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
        let ring = app
            .commands()
            .menu()
            .build_radial_ring(RadialTarget::Leader(leader));
        check_ring_tree(&ring);
    }

    // 2. `G`, `T`, `Z`, `V`, and `Q` summon their unified pies, `Backspace` pops sub-rings,
    //    and `Esc` restores the pre-pie status line cleanly.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let status_before = app.status().to_string();
    app.press_keys(["g"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "GO");
    app.press_keys(["e"]).unwrap(); // `More Decks ▸`
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
    app.press_keys(["Backspace"]).unwrap();
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 1);
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(app.status(), status_before);

    // `G -> 4` jumps to Mixer; `Q` opens MixerRack Pie; `=` opens inline crown ValueInput; `0` resets unity!
    app.press_keys(["g", "4"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_canvas(),
        Some(Workspace::Mixer)
    );
    app.press_keys(["q"]).unwrap();
    assert!(matches!(
        app.editor().overlays().radial().map(|r| r.target),
        Some(RadialTarget::MixerRack { .. })
    ));
    check_ring_tree(
        app.editor()
            .overlays()
            .radial()
            .and_then(RadialMenuState::active_ring)
            .unwrap(),
    );
    app.press_keys(["=", "-", "3", "Enter"]).unwrap();
    assert!(
        app.editor().overlays().radial().is_some(),
        "committing `=` crown ValueInput returns directly to the open radial"
    );
    app.press_keys(["0", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // `T -> E` loops section, `T -> X` clears loop; `Z -> Z` maximizes & restores; `V` switches Arrange views.
    app.press_keys(["1"]).unwrap();
    app.press_keys(["t", "e"]).unwrap();
    assert!(app.playback().loop_region().is_some());
    app.press_keys(["t", "x"]).unwrap();
    assert!(app.playback().loop_region().is_none());

    app.press_keys(["z", "z"]).unwrap();
    assert!(app.layout().zoomed());
    app.press_keys(["z", "z"]).unwrap();
    assert!(!app.layout().zoomed());

    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(
        app.editor().workspace().arrange().view,
        ArrangeView::Overview
    );
    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.editor().workspace().arrange().view, ArrangeView::Roll);
    app.press_keys(["v", "w"]).unwrap();
    assert_eq!(
        app.editor().workspace().arrange().view,
        ArrangeView::Placements
    );

    // Pointer-anchored `Q` / `G` pies preserve exact cursor coordinates in `RadialHaloView`.
    app.open_menu(
        RadialTarget::Leader(RadialLeader::Go),
        RadialOrigin::Pointer { x: 412.0, y: 288.0 },
    )
    .unwrap();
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
        let rev_before = app.document().revision();
        send_repeat(&mut app, KeyCode::Char(ch), KeyModifiers::NONE);
        assert_eq!(
            app.bindings().mode_name(),
            "STUDIO",
            "Repeat on {ch:?} must not summon pie or modal"
        );
        assert_eq!(
            app.editor().workspace().focused_canvas(),
            Some(Workspace::Arrange)
        );
        assert_eq!(app.document().revision(), rev_before);
    }
    send_repeat(&mut app, KeyCode::Char('P'), cs);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    send_repeat(&mut app, KeyCode::Char('f'), ctrl);
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 2. Non-live `Alt` keys never mutate state in STUDIO, Settings, or Help.
    for enter_seq in [vec![], vec!["Ctrl+,"], vec!["?"]] {
        app.press_keys(["Esc", "Esc"]).unwrap();
        if !enter_seq.is_empty() {
            app.press_keys(enter_seq).unwrap();
        }
        let mode_before = app.bindings().mode_name();
        let rev_before = app.document().revision();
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
            assert_eq!(app.document().revision(), rev_before);
            assert_eq!(app.bindings().mode_name(), mode_before);
        }
    }
    app.press_keys(["Esc", "Esc"]).unwrap();

    // 3. Live `Alt+q`, `Alt+m`, `Alt+Shift+M`, and `Alt+Enter` work cleanly in modeless STUDIO,
    //    while `KeyEventKind::Repeat` on `Alt+m` is blocked.
    app.press_keys(["1"]).unwrap();
    let lane0 = app.document().project().lanes[0].id;
    send_repeat(&mut app, KeyCode::Char('m'), alt);
    assert!(!app.document().flags().lane_muted(lane0));

    send(&mut app, KeyCode::Char('q'), alt);
    assert_eq!(app.editor().lane_layer(), Some(lane0));
    send(&mut app, KeyCode::Char('1'), KeyModifiers::NONE);
    assert_eq!(app.editor().lane_layer(), None);

    send(&mut app, KeyCode::Char('m'), alt);
    assert!(app.document().flags().lane_muted(lane0));
    send(&mut app, KeyCode::Char('M'), alt | KeyModifiers::SHIFT);
    assert!(!app.document().flags().lane_muted(lane0));

    send(&mut app, KeyCode::Enter, alt);
    assert!(app.playback().stage().changes().is_some());
    send(&mut app, KeyCode::Enter, alt);
    assert!(app.playback().stage().changes().is_none());
    app.press_keys(["Esc"]).unwrap();

    // 4. Confirm blocks Repeat; Settings & SongProperties navigate rows with `Down`/`Up` and adjust with `Left`/`Right`.
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 136.0 })
        .unwrap();
    send(&mut app, KeyCode::Char('q'), ctrl);
    assert_eq!(app.bindings().mode_name(), "CONFIRM");
    let confirm_out = send_repeat(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
    assert!(!confirm_out.quit);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.studio(StudioCommand::OpenSettings).unwrap();
    let sc_before = app.editor().overlays().settings().cursor();
    send_repeat(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(app.editor().overlays().settings().cursor(), sc_before + 1);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    app.studio(StudioCommand::SongProperties {
        row: SongPropRow::Tempo,
        edit: false,
    })
    .unwrap();
    let bpm_before = app.document().project().bpm.as_f64();
    send(&mut app, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(app.document().project().bpm.as_f64(), bpm_before + 1.0);
    send(&mut app, KeyCode::Char('z'), ctrl);
    assert_eq!(app.document().project().bpm.as_f64(), bpm_before);
    send(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}

#[test]
fn dynamic_picker_digit_ranges_macros_slots_and_modal_sheets_work_end_to_end() {
    let (_dir, mut app) = full_scope_app();

    // 1. Dynamic Picker digit ranges (`1–3/Enter`, `1/Enter`, `1–4/Enter`, `1–9, 0/Enter`) via `C`.
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    assert_eq!(
        app.commands().hints()[0],
        ("1–3/Enter".to_string(), "choose".to_string())
    );
    app.press_keys([
        KeyStep::stroke("/"),
        KeyStep::text("Effect"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.commands().hints()[0],
        ("1/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc", "Esc"]).unwrap();

    let first_rack = app.document().project().racks[0].id;
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Rack(first_rack),
    ))
    .unwrap();
    app.press_keys(["c"]).unwrap();
    assert_eq!(
        app.commands().hints()[0],
        ("1–4/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc"]).unwrap();

    let voice_rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(voice_rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    assert_eq!(
        app.commands().hints()[0],
        ("1–9, 0/Enter".to_string(), "choose".to_string())
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Macros slot selection via `cadence_app::pointer::PerformanceOp::SelectMacro` across `0..8`.
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    for slot in 0..8u8 {
        app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: slot })
            .unwrap();
        assert_eq!(app.editor().workspace().macros().slot(), slot);
    }

    // 3. FileHub Export & Help arrow navigation (`↑/↓/←/→/Tab/?`).
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Export),
    ))
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys(["e", "+", "Down", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys(["Tab", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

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
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}
