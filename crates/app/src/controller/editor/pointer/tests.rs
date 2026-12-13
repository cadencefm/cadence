use super::*;
use cadence_core::material::{NodeBody, Project, ValuePoint, ValueUnit};
use cadence_core::music::{DEFAULT_GATE, DEFAULT_VELOCITY};
use cadence_core::rack::{InPort, ModuleKindTag, RackPatch, RackTemplate, SampleLoopMode};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleSlice;

fn demo_app() -> App {
    App::new_in_memory(Project::demo(), PathBuf::from("pointer_test.json")).unwrap()
}

#[test]
fn output_is_a_focusable_tile_and_stale_title_hits_cannot_zoom_a_sibling() {
    let mut app = demo_app();
    let before = app.layout().focus();
    let revision = app.revision();
    app.apply(Action::SetMonitor { visible: true }).unwrap();
    let output = app.layout().find_kind(DeckKind::Output).unwrap();
    assert_eq!(app.layout().focus(), before);
    app.apply(StudioCommand::GoDeck(DeckKind::Output)).unwrap();
    assert_eq!(app.layout().find_kind(DeckKind::Output), Some(output));
    assert_eq!(app.layout().focus(), before);
    assert!(app.layout().is_pinned(output));

    app.apply_pointer_op(WorkspaceOp::ToggleTileZoom(output))
        .unwrap();
    assert_eq!(app.layout().focus(), output);
    assert!(app.layout().zoomed());
    assert!(
        !app.frame_view(&AudioSnapshot::default(), "")
            .chrome
            .show_compact_meter
    );
    app.apply_pointer_op(WorkspaceOp::ToggleTileZoom(output))
        .unwrap();
    assert!(!app.layout().zoomed());
    app.press_keys(["Tab"]).unwrap();
    assert_eq!(app.layout().focus(), before);
    app.press_keys(["Shift+Tab"]).unwrap();
    assert_eq!(app.layout().focus(), output);
    app.press_keys(["z", "z"]).unwrap();
    assert!(app.layout().zoomed());
    app.press_keys(["z", "z"]).unwrap();
    assert!(!app.layout().zoomed());

    app.apply_pointer_op(WorkspaceOp::CloseTile(output))
        .unwrap();
    let survivor = app.layout().focus();
    app.apply_pointer_op(WorkspaceOp::ToggleTileZoom(output))
        .unwrap();
    assert_eq!(app.layout().focus(), survivor);
    assert!(!app.layout().zoomed());
    assert!(!app.monitor_visible());
    assert_eq!(app.revision(), revision);
}

#[test]
fn horizontal_and_vertical_zoom_bounds_frame_view_projection_and_reset() {
    let mut app = demo_app();
    let zoom_horizontal = |app: &mut App, kind, factor| {
        app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
            target: ViewportTarget::active(kind),
            factor,
            anchor: None,
        })
        .unwrap();
    };
    let zoom_vertical = |app: &mut App, kind, factor| {
        app.apply_pointer_op(ViewportOp::ZoomDeckVertical {
            target: ViewportTarget::active(kind),
            factor,
        })
        .unwrap();
    };

    // Arrange H & V zoom
    zoom_horizontal(&mut app, DeckKind::Arrange, 2.0);
    assert!(app.lenses().score_state().zoom > 1.5);
    zoom_vertical(&mut app, DeckKind::Arrange, 10.0);
    assert!((app.lenses().score_state().v_zoom - crate::state::ARRANGE_V_ZOOM_MAX).abs() < 1e-6);
    zoom_vertical(&mut app, DeckKind::Arrange, 0.01);
    assert!((app.lenses().score_state().v_zoom - crate::state::ARRANGE_V_ZOOM_MIN).abs() < 1e-6);

    // Pattern H & V zoom (select a >=16-step node so horizontal zoom range is >1x)
    let long_node = app
        .project()
        .nodes
        .iter()
        .find(|n| app.node_period(n.id) >= 16)
        .expect("demo node with >= 16 steps")
        .id;
    app.apply(Action::SelectNode { node: long_node }).unwrap();
    zoom_horizontal(&mut app, DeckKind::Pattern, 2.0);
    assert!((app.lenses().pattern_state().pattern_zoom() - 2.0).abs() < 1e-4);
    zoom_vertical(&mut app, DeckKind::Pattern, 10.0);
    assert!(
        (app.lenses().pattern_state().pattern_v_zoom() - crate::state::PATTERN_V_ZOOM_MAX).abs()
            < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Pattern, 0.01);
    assert!(
        (app.lenses().pattern_state().pattern_v_zoom() - crate::state::PATTERN_V_ZOOM_MIN).abs()
            < 1e-6
    );

    // Sample H & V zoom
    zoom_horizontal(&mut app, DeckKind::Sample, 500.0);
    assert!((app.sample_ui().zoom() - crate::SampleDeckUiState::MAX_ZOOM).abs() < 1e-6);
    zoom_vertical(&mut app, DeckKind::Sample, 20.0);
    assert!((app.sample_ui().v_zoom() - crate::state::SAMPLE_V_ZOOM_MAX).abs() < 1e-6);
    zoom_vertical(&mut app, DeckKind::Sample, 0.01);
    assert!((app.sample_ui().v_zoom() - crate::state::SAMPLE_V_ZOOM_MIN).abs() < 1e-6);

    app.split_tile(
        app.layout().focus(),
        SplitAxis::Horizontal,
        Some(DeckKind::Graph),
    )
    .unwrap();
    let graph_view = |frame: &crate::view::FrameView| {
        frame
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                crate::view::DeckView::Graph(view) => Some(view.viewport),
                _ => None,
            })
            .unwrap()
    };
    zoom_horizontal(&mut app, DeckKind::Graph, 10.0);
    assert!(
        (app.lenses().graph().current().viewport().horizontal - crate::state::GRAPH_ZOOM_MAX).abs()
            < 1e-6
    );
    zoom_horizontal(&mut app, DeckKind::Graph, 0.01);
    assert!(
        (app.lenses().graph().current().viewport().horizontal - crate::state::GRAPH_ZOOM_MIN).abs()
            < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Graph, 10.0);
    assert!(
        (app.lenses().graph().current().viewport().vertical - crate::state::GRAPH_V_ZOOM_MAX).abs()
            < 1e-6
    );

    // FrameView exposes DeckZoomView cleanly
    let fv = app.frame_view(&AudioSnapshot::default(), "ready");
    assert!((score_view(&fv).vertical_zoom - crate::state::ARRANGE_V_ZOOM_MIN).abs() < 1e-6);
    assert!((fv.deck_zoom.pattern_v - crate::state::PATTERN_V_ZOOM_MIN).abs() < 1e-6);
    assert!((fv.deck_zoom.sample_v - crate::state::SAMPLE_V_ZOOM_MIN).abs() < 1e-6);
    assert!((graph_view(&fv).horizontal - crate::state::GRAPH_ZOOM_MIN).abs() < 1e-6);
    assert!((graph_view(&fv).vertical - crate::state::GRAPH_V_ZOOM_MAX).abs() < 1e-6);

    // Reset restores both H and V to 1.0 on every scalable deck
    for deck in [
        DeckKind::Arrange,
        DeckKind::Pattern,
        DeckKind::Sample,
        DeckKind::Graph,
    ] {
        app.apply_pointer_op(ViewportOp::ResetDeckZoom {
            target: ViewportTarget::active(deck),
        })
        .unwrap();
    }
    let fv_reset = app.frame_view(&AudioSnapshot::default(), "ready");
    assert!((app.lenses().score_state().zoom - 1.0).abs() < 1e-6);
    assert!((app.lenses().pattern_state().pattern_zoom() - 1.0).abs() < 1e-6);
    assert!((app.sample_ui().zoom() - 1.0).abs() < 1e-6);
    assert!((score_view(&fv_reset).vertical_zoom - 1.0).abs() < 1e-6);
    assert!((fv_reset.deck_zoom.pattern_v - 1.0).abs() < 1e-6);
    assert!((fv_reset.deck_zoom.sample_v - 1.0).abs() < 1e-6);
    assert!((graph_view(&fv_reset).horizontal - 1.0).abs() < 1e-6);
    assert!((graph_view(&fv_reset).vertical - 1.0).abs() < 1e-6);
}

#[test]
fn coalesced_fader_and_param_pair_drags_collapse_into_single_undo_steps() {
    let mut app = demo_app();
    let r = RackRef::Rack(app.project().racks[0].id);
    let initial_gain = app.out_strip(r).unwrap().gain;

    // 1. Explicit drag session: 10 fader moves -> 1 Undo
    app.begin_pointer_drag();
    for i in 1..=10 {
        let norm = (i as f32) * 0.08;
        app.apply_pointer_op(DragOp::SetRackFader { rack: r, norm })
            .unwrap();
    }
    assert_eq!(app.pointer_drag_session().edits_committed(), 10);
    app.end_pointer_drag();
    assert!(!app.pointer_drag_session().is_active());
    let after_drag1 = app.out_strip(r).unwrap().gain;
    assert!((after_drag1 - initial_gain).abs() > 1e-3);

    // 2. Second independent drag session on same fader -> separate Undo step
    app.begin_pointer_drag();
    for i in 1..=5 {
        let norm = 0.2 + (i as f32) * 0.05;
        app.apply_pointer_op(DragOp::SetRackFader { rack: r, norm })
            .unwrap();
    }
    app.end_pointer_drag();

    // First Undo restores end of drag #1; second Undo restores original gain.
    app.apply(Action::Undo).unwrap();
    assert!((app.out_strip(r).unwrap().gain - after_drag1).abs() < 1e-5);
    app.apply(Action::Undo).unwrap();
    assert!((app.out_strip(r).unwrap().gain - initial_gain).abs() < 1e-5);

    // 3. 10 sequential SetParamPairNormalized ops (2D Bode/EQ handle drag) -> 1 Undo
    app.apply(Action::AddEffect {
        rack: r,
        kind: cadence_core::mixer::EffectKindTag::Eq,
    })
    .unwrap();
    let eq_id = app.rack_chain(r).last().unwrap().id;
    let addr_freq = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::MidFreq,
    };
    let addr_gain = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::Mid,
    };
    let freq_before = app.read_param_native(addr_freq).unwrap();
    let gain_before = app.read_param_native(addr_gain).unwrap();

    for i in 1..=10 {
        let t = i as f32 / 10.0;
        app.apply_pointer_op(DragOp::SetParamPairNormalized {
            a: (addr_freq, 0.2 + t * 0.6),
            b: (addr_gain, 0.2 + t * 0.6),
        })
        .unwrap();
    }
    assert!((app.read_param_native(addr_freq).unwrap() - freq_before).abs() > 1.0);
    assert!((app.read_param_native(addr_gain).unwrap() - gain_before).abs() > 0.5);

    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_native(addr_freq).unwrap() - freq_before).abs() < 1e-4);
    assert!((app.read_param_native(addr_gain).unwrap() - gain_before).abs() < 1e-4);
}

#[test]
fn chrome_focus_trail_and_arrange_pointer_ops() {
    let mut app = demo_app();

    // Play toggle, follow cycle, clear clips
    let out_play = app.apply_pointer_op(WorkspaceOp::TogglePlay).unwrap();
    assert!(app.playing());
    assert!(out_play
        .transport
        .contains(&TransportIntent::Play { playing: true }));
    app.apply_pointer_op(WorkspaceOp::TogglePlay).unwrap();
    assert!(!app.playing());

    let out_clear = app.apply_pointer_op(WorkspaceOp::ClearClips).unwrap();
    assert_eq!(out_clear.clear_mixer_meters, Some(None));

    let follow_before = app.follow_mode();
    app.apply_pointer_op(WorkspaceOp::CycleFollow).unwrap();
    assert_ne!(app.follow_mode(), follow_before);

    // OpenDeck & trail breadcrumb navigation (Arrange -> Pattern -> Mixer -> Macros)
    let first_node = app.project().nodes[0].id;
    app.apply(Action::SelectNode { node: first_node }).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    app.apply_pointer_op(WorkspaceOp::OpenDeck(DeckKind::Mixer))
        .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
    app.apply_pointer_op(WorkspaceOp::OpenDeck(DeckKind::Macros))
        .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Macros));
    let trail = app.trail();
    assert_eq!(trail.len(), 4);
    assert_eq!(trail[0], "SCORE");
    app.apply_pointer_op(WorkspaceOp::ActivateTrailCrumb(2))
        .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
    app.apply_pointer_op(WorkspaceOp::ActivateTrailCrumb(0))
        .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    // FocusTile switches between visible BSP tiles cleanly
    let arrange_tile = app.layout().find_kind(DeckKind::Arrange).unwrap();
    let other_tile = app
        .layout()
        .visible()
        .into_iter()
        .find(|&id| id != arrange_tile)
        .unwrap();
    let other_kind = app.layout().deck(other_tile).unwrap().kind;
    app.apply_pointer_op(WorkspaceOp::FocusTile(other_tile))
        .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(other_kind));
    app.apply_pointer_op(WorkspaceOp::FocusTile(arrange_tile))
        .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    // Arrange seek, section select, lane select, mute/solo
    let seek_out = app
        .apply_pointer_op(ScoreOp::SeekArrangeStep { step: 32 })
        .unwrap();
    assert_eq!(app.arrange_ui().step, 32);
    assert!(seek_out
        .transport
        .iter()
        .any(|t| matches!(t, TransportIntent::Seek { .. })));

    if let Some((inst_id, inst_start)) = app
        .project()
        .instances
        .first()
        .map(|inst| (inst.id, inst.start_step))
    {
        app.apply_pointer_op(ScoreOp::SelectArrangeSection {
            instance_id: inst_id,
        })
        .unwrap();
        assert_eq!(app.arrange_ui().step, inst_start);
    }

    let lane_id = app.project().lanes[0].id;
    app.apply_pointer_op(ScoreOp::SelectArrangeLane { lane_id })
        .unwrap();
    assert_eq!(app.selected_lane(), Some(lane_id));
    app.apply_pointer_op(ScoreOp::ToggleLaneMute { lane_id })
        .unwrap();
    assert!(app.flags().lane_muted(lane_id));
    app.apply_pointer_op(ScoreOp::ToggleLaneSolo { lane_id })
        .unwrap();
    assert!(app.flags().lane_solo(lane_id));

    // Placement select, move (coalesced), resize (coalesced), and double-click open
    let (pl_lane, pl_id, pl_start, pl_len) = app
        .project()
        .lanes
        .iter()
        .find_map(|l| {
            l.placements
                .iter()
                .max_by_key(|p| p.start_step + p.length_steps as i32)
                .map(|p| (l.id, p.id, p.start_step as u32, p.length_steps))
        })
        .expect("demo song placement");
    app.apply_pointer_op(ScoreOp::SelectArrangePlacement {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
    })
    .unwrap();
    assert_eq!(app.selected_placement(), Some(pl_id));

    app.begin_pointer_drag();
    for delta in [4u32, 8, 12, 16] {
        app.apply_pointer_op(DragOp::MoveArrangePlacement {
            lane_id: pl_lane,
            placement_id: pl_id,
            new_start_step: pl_start + delta,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    assert_eq!(
        app.block(pl_id).unwrap().start_step(),
        (pl_start + 16) as i32
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.block(pl_id).unwrap().start_step(), pl_start as i32);

    app.begin_pointer_drag();
    for extra in [4u32, 8, 12] {
        app.apply_pointer_op(DragOp::ResizeArrangePlacement {
            lane_id: pl_lane,
            placement_id: pl_id,
            new_length_steps: pl_len + extra,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    assert_eq!(app.block(pl_id).unwrap().length_steps(), pl_len + 12);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.block(pl_id).unwrap().length_steps(), pl_len);

    app.apply_pointer_op(ScoreOp::OpenArrangePlacement {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
    })
    .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
}

#[test]
fn pattern_notes_rhythm_values_and_source_pointer_ops() {
    let mut app = demo_app();

    // Create a literal Notes node and open it
    app.apply(Action::CreateNode {
        name: Some("PointerNotes".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: Vec::new(),
        },
    })
    .unwrap();
    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerNotes"))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: notes_id }).unwrap();

    // Select step, add two chord voices, focus existing voice without removing it
    app.apply_pointer_op(MaterialOp::SelectPatternStep { step: 2 })
        .unwrap();
    assert_eq!(app.cursor(), 2);
    app.apply_pointer_op(MaterialOp::TogglePatternNote { step: 2, midi: 60 })
        .unwrap();
    app.apply_pointer_op(MaterialOp::TogglePatternNote { step: 2, midi: 67 })
        .unwrap();
    assert_eq!(app.material_context().voices_at(app.cursor()).len(), 2);
    app.apply_pointer_op(MaterialOp::TogglePatternNote { step: 2, midi: 60 })
        .unwrap();
    assert_eq!(app.note_voice(), 0);
    assert_eq!(app.material_context().voices_at(app.cursor()).len(), 2);

    // Coalesced gate & velocity drags
    app.begin_pointer_drag();
    for g in [1.0f32, 1.5, 2.0, 2.5] {
        app.apply_pointer_op(DragOp::SetPatternNoteGate {
            step: 2,
            voice: 0,
            gate: g,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    assert!(
        (app.material_context().voices_at(app.cursor())[0]
            .properties
            .gate
            .as_f32()
            - 2.5)
            .abs()
            < 1e-4
    );
    app.apply(Action::Undo).unwrap();
    assert!(
        (app.material_context().voices_at(app.cursor())[0]
            .properties
            .gate
            .as_f32()
            - DEFAULT_GATE)
            .abs()
            < 1e-4
    );

    app.begin_pointer_drag();
    for v in [0.4f32, 0.6, 0.95] {
        app.apply_pointer_op(DragOp::SetPatternNoteVelocity {
            step: 2,
            voice: 1,
            velocity: v,
        })
        .unwrap();
    }
    app.end_pointer_drag();
    assert!(
        (app.material_context().voices_at(app.cursor())[1]
            .properties
            .velocity
            .as_f32()
            - 0.95)
            .abs()
            < 1e-4
    );
    app.apply(Action::Undo).unwrap();
    assert!(
        (app.material_context().voices_at(app.cursor())[1]
            .properties
            .velocity
            .as_f32()
            - DEFAULT_VELOCITY)
            .abs()
            < 1e-4
    );

    // Rhythm toggle
    app.apply(Action::CreateNode {
        name: Some("PointerRhythm".into()),
        body: NodeBody::Rhythm {
            steps: vec![false; 8],
        },
    })
    .unwrap();
    let rhythm_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerRhythm"))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: rhythm_id }).unwrap();
    app.apply_pointer_op(MaterialOp::ToggleRhythmStep { step: 3 })
        .unwrap();
    let NodeBody::Rhythm { steps } = &app.node(rhythm_id).unwrap().body else {
        panic!("expected rhythm");
    };
    assert!(steps[3]);

    // Values point drag (coalesced) + Degrees rounding validation
    app.apply(Action::CreateNode {
        name: Some("PointerCurve".into()),
        body: NodeBody::Values {
            period: 16,
            unit: ValueUnit::Normalized,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.25,
            }],
        },
    })
    .unwrap();
    let curve_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerCurve"))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: curve_id }).unwrap();
    app.begin_pointer_drag();
    for v in [0.4f32, 0.6, 0.85] {
        app.apply_pointer_op(DragOp::SetValuePoint { index: 4, value: v })
            .unwrap();
    }
    app.end_pointer_drag();
    assert!((app.project().value_at(curve_id, 4.0).unwrap() - 0.85).abs() < 1e-4);
    app.apply(Action::Undo).unwrap();
    assert!((app.project().value_at(curve_id, 4.0).unwrap() - 0.25).abs() < 1e-4);

    // Degrees value curve rounds fractional pointer coordinates to valid integral degrees
    app.apply(Action::CreateNode {
        name: Some("PointerDegrees".into()),
        body: NodeBody::Values {
            period: 8,
            unit: ValueUnit::Degrees,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        },
    })
    .unwrap();
    let deg_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerDegrees"))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: deg_id }).unwrap();
    app.apply_pointer_op(DragOp::SetValuePoint {
        index: 2,
        value: 3.7,
    })
    .unwrap();
    assert!((app.project().value_at(deg_id, 2.0).unwrap() - 4.0).abs() < 1e-4);

    // OpenSourceNode switches Pattern target cleanly
    app.apply_pointer_op(MaterialOp::OpenSourceNode { node_id: notes_id })
        .unwrap();
    assert_eq!(app.selected_node(), Some(notes_id));
}

#[test]
fn rack_patchbay_cable_connect_disconnect_mixer_and_effect_ops() {
    let mut app = demo_app();
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.apply(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();

    // Tabs, modules, zones, control rows
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackTab(RackTab::Patchbay)),
    )
    .unwrap();
    assert_eq!(app.rack_ui().tab, RackTab::Patchbay);
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sound(
        SoundOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: false,
        },
    ))
    .unwrap();
    assert_eq!(
        app.rack_ui()
            .patchbay_position(&crate::rack::patchbay_columns(
                app.active_rack_zone(rack_id).unwrap()
            ))
            .0,
        0
    );
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sound(
        SoundOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: true,
        },
    ))
    .unwrap();
    assert_eq!(app.rack_ui().tab, RackTab::Panel);
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackTab(RackTab::Patchbay)),
    )
    .unwrap();

    // Ensure an LFO and Filter exist in active zone to test intelligent InPort selection
    let zone_id = app.active_rack_zone(rack_id).unwrap().id;
    app.apply(Action::RackAddModule {
        rack: rack_id,
        zone: zone_id,
        kind: ModuleKindTag::Lfo,
        name: Some("TestLfo".into()),
    })
    .unwrap();
    let lfo_id = app
        .active_rack_zone(rack_id)
        .unwrap()
        .modules
        .iter()
        .find(|m| m.name == "TestLfo")
        .unwrap()
        .id;
    let filter_id = app
        .active_rack_zone(rack_id)
        .unwrap()
        .modules
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Filter)
        .unwrap()
        .id;

    let cables_before = app.active_rack_zone(rack_id).unwrap().cables.len();
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sound(
        SoundOp::ConnectRackCable {
            from_module: lfo_id,
            to_module: filter_id,
            to_port_index: None,
        },
    ))
    .unwrap();
    let new_cable = app
        .active_rack_zone(rack_id)
        .unwrap()
        .cables
        .last()
        .copied()
        .unwrap();
    assert_eq!(new_cable.from_module, lfo_id);
    assert_eq!(new_cable.to_module, filter_id);
    assert_eq!(
        new_cable.to_port,
        InPort::Cv,
        "LFO -> Filter must choose CV port automatically"
    );

    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackCable(new_cable.id)),
    )
    .unwrap();
    assert_eq!(app.rack_ui().patchbay_cable_id, Some(new_cable.id));
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sound(
        SoundOp::DisconnectRackCable {
            cable_id: new_cable.id,
        },
    ))
    .unwrap();
    assert_eq!(
        app.active_rack_zone(rack_id).unwrap().cables.len(),
        cables_before
    );

    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackTab(RackTab::Panel)),
    )
    .unwrap();
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackModule(1)),
    )
    .unwrap();
    assert_eq!(app.rack_ui().panel_slot, 1);
    app.apply_pointer_op(ControlOp::SelectControlRow(2))
        .unwrap();
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackZone(0)),
    )
    .unwrap();

    // Mixer rack select, pan, mute, solo, effect open, and effect bypass
    let r = RackRef::Rack(app.project().racks[0].id);
    app.apply_pointer_op(MixerOp::SelectMixerRack(r)).unwrap();
    assert_eq!(app.selected_rack(), r);
    app.apply_pointer_op(MixerOp::SelectMixerSlot(MixerSlot::Pan))
        .unwrap();
    assert_eq!(app.mixer_ui().slot(), MixerSlot::Pan);
    app.apply_pointer_op(DragOp::SetRackPan {
        rack: r,
        norm: 0.75,
    })
    .unwrap();
    assert!((app.out_strip(r).unwrap().pan - 0.5).abs() < 1e-4);

    app.apply_pointer_op(MixerOp::ToggleRackMute(r)).unwrap();
    assert!(app.flags().rack_muted(r));
    app.apply_pointer_op(MixerOp::ToggleRackSolo(r)).unwrap();
    assert!(app.flags().rack_solo(r));

    app.apply(Action::AddEffect {
        rack: r,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let slot_idx = app.rack_chain(r).len() - 1;
    let dev_id = app.rack_chain(r)[slot_idx].id;
    app.apply_pointer_op(MixerOp::OpenRackEffect {
        rack: r,
        slot: slot_idx,
    })
    .unwrap();
    assert_eq!(app.detail(), Detail::Effect(dev_id));
    app.apply_pointer_op(ChainOp::ToggleFocusedEffectBypass)
        .unwrap();
    assert!(app.effect(dev_id).unwrap().1.bypassed);
}

#[test]
fn sample_deck_pointer_ops_and_coalesced_region_slice_drags() {
    let mut app = demo_app();
    // Put a sampler template onto the first Voice Rack and bind synthetic slices/crop
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.apply(Action::SetRackPatch {
        rack: rack_id,
        patch: RackPatch::from_template(RackTemplate::Sampler),
    })
    .unwrap();
    app.set_selected_rack(RackRef::Rack(rack_id));
    app.apply(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
    let (rack, zone, module) = app.focused_sample_target().expect("sample target");

    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SetSampleCursor { frame: 512 }),
    )
    .unwrap();
    assert_eq!(app.sample_ui().cursor_frame(), 512);

    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SelectSampleToolbar(2)),
    )
    .unwrap();
    assert_eq!(app.sample_ui().toolbar_field(), SampleToolbarField::MinGap);

    // Coalesced crop & loop drags collapse cleanly
    app.begin_pointer_drag();
    for start in [100usize, 200, 300] {
        app.apply_pointer_op(crate::pointer::focused_test_source(&app).sample(
            SampleOp::SetSampleCrop {
                start: Some(start),
                end: Some(2000),
            },
        ))
        .unwrap();
    }
    app.end_pointer_drag();
    let smp = app.sampler_module_at(rack, zone, module).unwrap();
    assert_eq!(smp.sample_start, 300);
    assert_eq!(smp.sample_end, 2000);
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.sampler_module_at(rack, zone, module)
            .unwrap()
            .sample_start,
        0
    );

    app.begin_pointer_drag();
    for ls in [120usize, 240, 360] {
        app.apply_pointer_op(crate::pointer::focused_test_source(&app).sample(
            SampleOp::SetSampleLoop {
                start: Some(ls),
                end: Some(1500),
            },
        ))
        .unwrap();
    }
    app.end_pointer_drag();
    let smp_loop = app.sampler_module_at(rack, zone, module).unwrap();
    assert_eq!(smp_loop.loop_mode, SampleLoopMode::Forward);
    assert_eq!(smp_loop.loop_start, 360);
    assert_eq!(smp_loop.loop_end, 1500);
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.sampler_module_at(rack, zone, module).unwrap().loop_mode,
        SampleLoopMode::Off
    );

    // Slice select & coalesced move
    app.apply(Action::SetSamplerSlices {
        rack,
        zone,
        module,
        slices: vec![SampleSlice::new(0, None), SampleSlice::new(400, None)],
    })
    .unwrap();
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SelectSampleSlice { index: 1 }),
    )
    .unwrap();
    assert_eq!(app.sample_ui().cursor_frame(), 400);

    app.begin_pointer_drag();
    for f in [450usize, 520, 600] {
        app.apply_pointer_op(
            crate::pointer::focused_test_source(&app)
                .sample(SampleOp::MoveSampleSlice { index: 1, frame: f }),
        )
        .unwrap();
    }
    app.end_pointer_drag();
    assert_eq!(
        app.sampler_module_at(rack, zone, module).unwrap().slices[1].frame,
        600
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.sampler_module_at(rack, zone, module).unwrap().slices[1].frame,
        400
    );
}

#[test]
fn bank_macros_graphs_devices_overlays_and_scroll_deck() {
    let mut app = demo_app();

    // Bank section launch, slot launch, material select & open
    app.apply_pointer_op(PerformanceOp::LaunchBankSection { index: 0 })
        .unwrap();
    app.apply_pointer_op(PerformanceOp::LaunchBankSlot {
        lane_idx: 0,
        slot_idx: 0,
    })
    .unwrap();
    assert_eq!(app.bank_ui().lane_index(), 0);
    app.apply_pointer_op(PerformanceOp::SelectBankMaterial {
        index: 0,
        open: true,
    })
    .unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));

    // Macros select, coalesced dial drag, binding select
    let out_gain = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Gain,
    };
    app.apply(Action::BindMacro {
        index: 1,
        target: out_gain,
        min: 0.2,
        max: 0.8,
    })
    .unwrap();
    app.apply_pointer_op(PerformanceOp::SelectMacro { index: 1 })
        .unwrap();
    assert_eq!(app.macro_ui().slot(), 1);
    app.begin_pointer_drag();
    for v in [0.2f32, 0.5, 0.9] {
        app.apply_pointer_op(DragOp::SetMacroValue { index: 1, value: v })
            .unwrap();
    }
    app.end_pointer_drag();
    assert!((app.project().macro_control(1).unwrap().value - 0.9).abs() < 1e-4);
    app.apply(Action::Undo).unwrap();
    assert!(app.project().macro_control(1).unwrap().value < 0.01);
    app.apply_pointer_op(PerformanceOp::SelectMacroBinding {
        index: 1,
        binding: 0,
    })
    .unwrap();
    assert_eq!(app.macro_ui().binding(), Some(0));

    app.apply(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let map = app.layout().focus();
    if !app.layout().is_pinned(map) {
        app.toggle_tile_pin(map).unwrap();
    }
    app.apply(StudioCommand::SetGraphMode(GraphMode::Signal))
        .unwrap();
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).graph(GraphOp::SelectNode {
            col: 2,
            row: 0,
            open: false,
        }),
    )
    .unwrap();
    assert_eq!(app.lenses().graph().mode(), GraphMode::Signal);
    assert_eq!(app.lenses().graph().signal().position().0, 2);
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).graph(GraphOp::SelectSignalCable { index: 0 }),
    )
    .unwrap();
    assert!(app.status().contains("cable"));
    app.apply(StudioCommand::SetGraphMode(GraphMode::Composition))
        .unwrap();
    app.apply_pointer_op(
        crate::pointer::focused_test_source(&app).graph(GraphOp::SelectNode {
            col: 0,
            row: 0,
            open: true,
        }),
    )
    .unwrap();
    assert_eq!(app.lenses().graph().mode(), GraphMode::Composition);

    // Devices tabs & rows
    app.apply(StudioCommand::GoDeck(DeckKind::Midi)).unwrap();
    app.apply_pointer_op(PerformanceOp::SelectDevicesTab(DevicesTab::Audio))
        .unwrap();
    assert_eq!(app.devices().tab, DevicesTab::Audio);
    app.apply_pointer_op(PerformanceOp::SelectDevicesRow {
        row: 3,
        activate: false,
    })
    .unwrap();
    assert_eq!(app.devices().cursor, 3);
    app.apply_pointer_op(PerformanceOp::SelectDevicesTab(DevicesTab::Midi))
        .unwrap();
    app.apply_pointer_op(PerformanceOp::SelectDevicesRow {
        row: 4,
        activate: true,
    })
    .unwrap();
    assert_eq!(app.midi().cursor(), 4);

    // Overlays: Help tabs + scroll + dismiss, Settings row select + dismiss
    app.apply(crate::StudioCommand::HELP).unwrap();
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectTab(2)))
        .unwrap();
    assert_eq!(app.build_help_view().active_tab, 2);
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(3)))
        .unwrap();
    assert!(app.overlays().card_scroll().unwrap() > 0);
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(!app.show_help());

    app.apply(crate::StudioCommand::OpenSettings).unwrap();
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(4)))
        .unwrap();
    assert_eq!(app.overlays().settings().cursor(), 4);
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(!app.show_settings());

    // FileHub tabs, Native Finder ActionButton(0), & dismiss
    app.apply(crate::FileHubTarget::Tab(FileHubTab::Quick))
        .unwrap();
    let dlg_out = app
        .apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(0)),
        )
        .unwrap();
    let request = dlg_out.file_dialog.unwrap();
    assert_eq!(request.description(), &FileDialogKind::OpenProject);
    assert!(app.is_file_dialog_current(&request));
    app.finish_file_dialog(&request, None).unwrap();
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectTab(2)))
        .unwrap();
    assert_eq!(
        app.overlays().file_hub().map(|h| h.tab),
        Some(FileHubTab::Save)
    );
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(1)))
        .unwrap();
    assert_eq!(app.overlays().file_hub().map(|h| h.cursor), Some(1));
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(app.overlays().file_hub().is_none());

    // PresetBrowser category tabs & dismiss
    let rack0 = app.project().voice_racks().next().unwrap().id;
    app.apply(StudioCommand::OpenRack(RackRef::Rack(rack0)))
        .unwrap();
    app.apply(crate::StudioCommand::browse_presets(&app))
        .unwrap();
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectTab(1)))
        .unwrap();
    assert_eq!(
        app.preset_browser_view().map(|v| v.active_category),
        Some("Synth")
    );
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(app.preset_browser_view().is_none());

    // Confirm dialog ActionButton(1) cancels and ActionButton(0) confirms
    app.editor.overlays.open_confirm(ConfirmAction::Quit);
    let cancel_out = app
        .apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(1)),
        )
        .unwrap();
    assert!(!cancel_out.quit);
    assert!(!app.in_confirm_mode());
    app.editor.overlays.open_confirm(ConfirmAction::Quit);
    let confirm_out = app
        .apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(0)),
        )
        .unwrap();
    assert!(confirm_out.quit);
    assert!(!app.in_confirm_mode());

    // Palette row selection + dismiss
    app.apply(crate::StudioCommand::OpenPalette).unwrap();
    app.type_text("mix").unwrap();
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(0)))
        .unwrap();
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(app.command_line().is_none());

    // ScrollDeck on Arrange, Mixer, Graph pans viewports strictly without mutating selection!
    app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Arrange),
        factor: 2.0,
        anchor: None,
    })
    .unwrap();
    let step_before = app.arrange_ui().step;
    let lane_before = app.selected_lane();
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 2.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(app.arrange_ui().step, step_before);
    assert_eq!(app.selected_lane(), lane_before);
    assert!(app.lenses().score_state().viewport_start_step > 0);
    let rack_before = app.selected_rack();
    let slot_before = app.mixer_ui().slot();
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Mixer),
        delta_x: 1.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(app.selected_rack(), rack_before);
    assert_eq!(app.mixer_ui().slot(), slot_before);
    let graph_col_before = app.lenses().graph().signal().position().0;
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Graph),
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(app.lenses().graph().signal().position().0, graph_col_before);
    assert_eq!(app.lenses().graph().current().viewport().column, Some(1));
}

#[test]
fn sample_end_clamping_bank_two_lanes_modal_barriers_coalescing_and_zoom_reset() {
    let mut app = demo_app();

    // 1. Sample CropEnd / LoopEnd `end: Some(0)` clamps to `start + min_span` instead of teleporting to end.
    let rack_id = app.project().voice_racks().next().unwrap().id;
    let zone_id = app.voice_patch(rack_id).unwrap().zones[0].id;
    app.apply(Action::RackAddModule {
        rack: rack_id,
        zone: zone_id,
        kind: cadence_core::rack::ModuleKindTag::Sampler,
        name: Some("TestSmp".into()),
    })
    .unwrap();
    let mod_id = app
        .voice_patch(rack_id)
        .unwrap()
        .zone(zone_id)
        .unwrap()
        .modules
        .iter()
        .find(|m| matches!(m.kind, cadence_core::rack::ModuleKind::Sampler(_)))
        .unwrap()
        .id;
    app.install_decoded(
        cadence_core::rack::module_sample_key(rack_id, zone_id, mod_id),
        std::sync::Arc::new(cadence_core::sampler::SampleData {
            name: "test.wav".into(),
            path_label: "test.wav".into(),
            resolved_path: std::path::PathBuf::from("/virtual/test.wav"),
            sample_rate: 48_000,
            channels: 1,
            frames: 1_000,
            left: vec![0.1_f32; 1_000].into_boxed_slice(),
            right: None,
            peaks: vec![(0.1_f32, -0.1_f32); 16].into_boxed_slice(),
            meta: cadence_core::sampler::SampleMetadata::default(),
        }),
    );
    app.open_sample_deck_for(rack_id, zone_id, mod_id).unwrap();
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sample(
        SampleOp::SetSampleCrop {
            start: Some(100),
            end: Some(800),
        },
    ))
    .unwrap();
    app.begin_pointer_drag();
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sample(
        SampleOp::SetSampleCrop {
            start: None,
            end: Some(0),
        },
    ))
    .unwrap();
    app.end_pointer_drag();
    let smp = app.sampler_module_at(rack_id, zone_id, mod_id).unwrap();
    assert_eq!(smp.sample_end, 116);
    app.begin_pointer_drag();
    app.apply_pointer_op(crate::pointer::focused_test_source(&app).sample(
        SampleOp::SetSampleLoop {
            start: Some(100),
            end: Some(0),
        },
    ))
    .unwrap();
    app.end_pointer_drag();
    let smp = app.sampler_module_at(rack_id, zone_id, mod_id).unwrap();
    assert_eq!(smp.loop_end, 116);

    // 2. Bank 2 (lane index >= 10) menu & actions target project.lanes[lane_idx] directly.
    while app.project().lanes.len() < 12 {
        let idx = app.project().lanes.len() + 1;
        app.apply(Action::CreateLane {
            name: format!("ExtraLane{idx}"),
            rack: rack_id,
        })
        .unwrap();
    }
    let lane_10_id = app.project().lanes[10].id;
    let lane_10_name = app.project().lanes[10].name.clone();
    app.apply_pointer_op(OverlayOp::OpenRadial {
        target: RadialTarget::Bank {
            lane_idx: 10,
            slot_idx: None,
        },
        anchor_x: 100.0,
        anchor_y: 100.0,
    })
    .unwrap();
    let ring_title = app
        .radial()
        .and_then(|r| r.active_ring())
        .unwrap()
        .title
        .clone();
    assert!(
        ring_title.contains(&lane_10_name),
        "Bank radial for lane_idx=10 must show {lane_10_name}, got {ring_title}"
    );
    app.press_keys(["w"]).unwrap();
    assert!(app.effective_lane_muted(lane_10_id));

    // 3. Per-`(gesture_id, ParamRef)` coalescing & ValueInput return_mode preservation.
    let rack_ref = app.selected_rack();
    app.apply_pointer_op(OverlayOp::OpenRadial {
        target: RadialTarget::MixerRack { rack: rack_ref },
        anchor_x: 120.0,
        anchor_y: 120.0,
    })
    .unwrap();
    let rev_before = app.revision();
    app.apply_pointer_op(DragOp::ScrubRadialPetal {
        stamp: app.overlay_stamp().unwrap(),
        index: 0,
        norm: 0.40,
    })
    .unwrap();
    app.apply_pointer_op(DragOp::ScrubRadialPetal {
        stamp: app.overlay_stamp().unwrap(),
        index: 1,
        norm: 0.75,
    })
    .unwrap();
    assert!(app.revision() >= rev_before + 2);
    // Undo once must revert ONLY Pan (index 1), preserving Fader (index 0).
    app.press_keys(["Esc", "u"]).unwrap();
    let fader_norm = app
        .read_param_normalized(ParamRef::Out {
            rack: rack_ref,
            param: OutParam::Gain,
        })
        .unwrap();
    assert!((fader_norm - 0.40).abs() < 0.02);

    let score = ViewportTarget::active(DeckKind::Arrange);
    app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
        target: score,
        factor: 2.0,
        anchor: None,
    })
    .unwrap();
    let zoom_before = app.lenses().score_state().zoom;
    assert!(zoom_before > 1.0);

    // `=` on Sculpt petal opens ValueInput stacked over Radial and returns to Radial on backdrop dismiss.
    app.apply_pointer_op(OverlayOp::OpenRadial {
        target: RadialTarget::MixerRack { rack: rack_ref },
        anchor_x: 120.0,
        anchor_y: 120.0,
    })
    .unwrap();
    app.press_keys(["="]).unwrap();
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    app.apply_pointer_op(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert_eq!(app.mode_name(), "RADIAL");

    // 4. Hard modal barrier blocks background ZoomDeck* & ScrollDeck while an overlay is open.
    app.apply_pointer_op(ViewportOp::ResetDeckZoom { target: score })
        .unwrap();
    assert_eq!(app.lenses().score_state().zoom, zoom_before);
    let step_before = app.arrange_ui().step;
    app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
        anchor: None,
        target: score,
        factor: 1.5,
    })
    .unwrap();
    app.apply_pointer_op(ViewportOp::ScrollDeck {
        target: score,
        delta_x: 3.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(app.lenses().score_state().zoom, zoom_before);
    assert_eq!(app.arrange_ui().step, step_before);
    app.close_radial();

    // 5. Non-finite zoom sanitation & full zoom reset across New document boundary.
    for (kind, factor) in [
        (DeckKind::Arrange, f32::NAN),
        (DeckKind::Pattern, f32::INFINITY),
    ] {
        app.apply_pointer_op(ViewportOp::ZoomDeckVertical {
            target: ViewportTarget::active(kind),
            factor,
        })
        .unwrap();
    }
    app.editor.workspace.pan_material(None, 0, 16, 0, 0, 5);
    app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Rack),
        factor: 1.6,
        anchor: None,
    })
    .unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "ok");
    assert!(score_view(&fv).vertical_zoom.is_finite());
    assert!(fv.deck_zoom.pattern_v.is_finite());
    app.apply(Action::New { title: None }).unwrap();
    assert!((app.lenses().score_state().zoom - 1.0).abs() < 1e-6);
    assert!((app.lenses().score_state().v_zoom - 1.0).abs() < 1e-6);
    assert!((app.lenses().pattern_state().pattern_zoom() - 1.0).abs() < 1e-6);
    assert!((app.lenses().pattern_state().pattern_v_zoom() - 1.0).abs() < 1e-6);
    assert_eq!(app.lenses().pattern_state().pattern_pitch_scroll, 0);
    assert!((app.rack_ui().patchbay_viewport().horizontal - 1.0).abs() < 1e-6);
}

#[test]
fn empty_sound_design_lane_lifecycle_syncs_rack_rename_and_clip_playhead() {
    let mut app = App::new_in_memory(Project::empty(), "scratch.json".into()).unwrap();
    app.apply_workspace_preset(WorkspacePreset::SoundDesign);
    assert!(
        app.layout().find_kind(DeckKind::Bank).is_some()
            && app.layout().find_kind(DeckKind::Rack).is_none(),
        "empty Sound Design starts with Bank placeholder until first Voice Rack exists"
    );

    // 1. Adding the first Lane promotes the unpinned Bank placeholder to Rack in-place.
    app.apply_pointer_op(ScoreOp::QuickAddLane).unwrap();
    assert_eq!(
        app.layout().active_preset(),
        Some(WorkspacePreset::SoundDesign)
    );
    assert!(
        app.layout().find_kind(DeckKind::Rack).is_some(),
        "first lane must promote empty Bank placeholder to Rack"
    );
    let lane_id = app.project().lanes[0].id;
    let rack_id = app.project().lanes[0].rack;
    assert_eq!(app.project().lanes[0].name, "Track 1");
    assert_eq!(app.project().rack(rack_id).unwrap().name, "Track 1 Synth");

    // 2. Renaming the freshly created lane atomically syncs its default Synth Rack.
    app.apply(Action::RenameLane {
        lane: lane_id,
        name: "Lead".into(),
    })
    .unwrap();
    assert_eq!(app.project().lane(lane_id).unwrap().name, "Lead");
    assert_eq!(app.project().rack(rack_id).unwrap().name, "Lead Synth");

    // Single Undo reverts lane and Synth Rack together.
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().lane(lane_id).unwrap().name, "Track 1");
    assert_eq!(app.project().rack(rack_id).unwrap().name, "Track 1 Synth");

    app.apply_workspace_preset(WorkspacePreset::Compose);
    // 3. Double-clicking an empty lane snaps clip start AND cues playhead to bar start (step 16).
    let out = app
        .apply_pointer_op(ScoreOp::CreateAndPlacePatternAt { lane_id, step: 23 })
        .unwrap();
    assert_eq!(app.arrange_ui().step, 16);
    assert_eq!(
        app.song_step_heard(),
        16,
        "creating clip via double-click must cue playhead to snapped clip start 16"
    );
    assert!(
        out.transport
            .iter()
            .any(|t| matches!(t, crate::TransportIntent::Seek { .. })),
        "creating clip via double-click must emit a transport Seek, got {:?}",
        out.transport
    );
}

#[test]
fn pattern_flat_key_readouts_and_pitch_viewport_lock_stay_consistent() {
    let mut project = Project::empty();
    project.root_midi = 62; // D4 Minor (prefers flats: Bb, Eb, Db, Gb)
    project.scale = vec![0, 2, 3, 5, 7, 8, 10];
    let mut app = App::new_in_memory(project, "flat.json".into()).unwrap();
    app.apply_pointer_op(ScoreOp::QuickAddLane).unwrap();
    let lane_id = app.project().lanes[0].id;
    app.apply_pointer_op(ScoreOp::CreateAndPlacePatternAt { lane_id, step: 0 })
        .unwrap();

    // Capture natural pitch range before painting on an empty D4 Minor pattern.
    let before = app.frame_view(&AudioSnapshot::default(), "");
    let pat_before = before
        .decks
        .iter()
        .find_map(|d| match &d.view {
            crate::view::DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("Pattern deck view");
    let initial_range = match pat_before.content {
        crate::view::PatternContentView::Notes { pitch_range, .. } => pitch_range,
        _ => panic!("expected Notes content"),
    };
    assert!(!pat_before.pitch_viewport_locked);

    // Painting a high flat note (Db5 = 73) freezes the vertical pitch range instead of recentering,
    // and spells voice readout in flats (`Db5`, never `C#5`).
    app.apply_pointer_op(MaterialOp::TogglePatternNote { step: 0, midi: 73 })
        .unwrap();
    let after = app.frame_view(&AudioSnapshot::default(), "");
    let pat_after = after
        .decks
        .iter()
        .find_map(|d| match &d.view {
            crate::view::DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("Pattern deck view");
    let locked_range = match pat_after.content {
        crate::view::PatternContentView::Notes { pitch_range, .. } => pitch_range,
        _ => panic!("expected Notes content"),
    };
    assert_eq!(
        locked_range, initial_range,
        "painting a note inside the visible frame must not shift pitch rows under pointer"
    );
    assert!(pat_after.pitch_viewport_locked);
    let readout = pat_after.voice_readout.as_deref().unwrap_or("");
    assert!(
        readout.contains("D♭5") && !readout.contains("C#5") && !readout.contains("C♯5"),
        "D4 Minor toolbar readout must spell D♭5, got: {readout}"
    );
}

#[test]
fn arrange_playhead_clock_ignores_paged_bar_window_and_lens_pickers_stay_unified() {
    let mut app = demo_app();
    // Scroll Arrange viewport forward to bar 17 while playhead stays at bar 1 (step 0).
    app.apply(crate::Cursor::Score(None, 16 * 16));
    app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Arrange),
        factor: 2.0,
        anchor: None,
    })
    .unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "");
    let arr = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            crate::view::DeckView::Arrange(a) => Some(a),
            _ => None,
        })
        .expect("Arrange view");
    assert_eq!(arr.playhead_clock, Some((1, 1, 1)));

    // Verify SWITCH TILE LENS and ADD TILE both map `5` -> Sample, `w` -> Bank, `e` -> Graph,
    // and expose Macros, Take, Devices, Effect, Output inside `r` -> More Lenses.
    let tile = app.layout().focus();
    for ring in [
        app.build_radial_ring(crate::RadialTarget::TileLens { tile }),
        app.build_radial_ring(crate::RadialTarget::AddTile),
    ] {
        assert_eq!(ring.petals.len(), 8);
        assert_eq!(ring.petals[2].label, "Rack");
        assert_eq!(ring.petals[4].tag, Some('5'));
        assert_eq!(ring.petals[4].label, "Sample");
        assert_eq!(ring.petals[5].label, "Bank");
        assert_eq!(ring.petals[6].label, "Graph");
        let sub = match &ring.petals[7].kind {
            crate::radial::RadialPetalKind::SubRing { petals, .. } => petals,
            _ => panic!("expected More Lenses sub-ring on petal 7"),
        };
        let names: Vec<&str> = sub.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(names, vec!["Macros", "Take", "Devices", "Effect", "Output"]);
    }

    // ToggleTakeArmed PointerOp arms & disarms Take cleanly.
    assert!(!app.takes().armed);
    app.apply_pointer_op(PerformanceOp::ToggleTakeArmed)
        .unwrap();
    assert!(app.takes().armed);
    app.apply_pointer_op(PerformanceOp::ToggleTakeArmed)
        .unwrap();
    assert!(!app.takes().armed);
}

#[test]
fn group_note_handles_preserve_chord_intervals_at_limits_and_ignore_unselected_voices() {
    use cadence_core::domain::{NoteGate, Velocity};
    use cadence_core::music::{ChordTone, NoteEvent, Pitch};
    let mut app = demo_app();
    let mut chord = NoteEvent::midi(0, 55).with_gate(NoteGate::new(2.0).unwrap());
    chord.chord.push(ChordTone {
        pitch: Pitch::Midi(60),
        gate: NoteGate::new(0.5).unwrap(),
        velocity: Velocity::new(0.3).unwrap(),
    });
    let other = NoteEvent::midi(5, 62)
        .with_gate(NoteGate::new(1.5).unwrap())
        .with_velocity(Velocity::new(0.7).unwrap());
    app.apply(Action::CreateNode {
        name: Some("Spread".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![chord, other],
        },
    })
    .unwrap();
    let id = app.selected_node().unwrap();
    let original = app.project().clone();
    app.apply_pointer_op(MaterialOp::MarqueeSelectPatternNotes {
        start_step: 0,
        end_step: 5,
        min_midi: 60,
        max_midi: 62,
    })
    .unwrap();
    let values = |app: &App| {
        let NodeBody::Notes { events, .. } = &app.node(id).unwrap().body else {
            panic!("expected notes")
        };
        let root = &events[0];
        let tone = &root.chord[0];
        [
            root.gate.as_f32(),
            tone.gate.as_f32(),
            events[1].gate.as_f32(),
            tone.velocity.as_f32(),
            events[1].velocity.as_f32(),
        ]
    };
    let check = |app: &App, expected: [f32; 5]| {
        let actual = values(app);
        for (a, b) in actual.iter().zip(expected) {
            assert!((*a - b).abs() < 1e-5, "{actual:?} != {expected:?}");
        }
    };
    app.begin_pointer_drag();
    for gate in [1.0, 0.5, 0.25] {
        app.apply_pointer_op(DragOp::SetPatternNoteGate {
            step: 5,
            voice: 0,
            gate,
        })
        .unwrap();
    }
    check(&app, [2.0, 0.05, 1.05, 0.3, 0.7]);
    app.apply_pointer_op(DragOp::SetPatternNoteGate {
        step: 5,
        voice: 0,
        gate: 2.0,
    })
    .unwrap();
    check(&app, [2.0, 1.0, 2.0, 0.3, 0.7]);
    app.end_pointer_drag();
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);

    app.apply_pointer_op(DragOp::SetPatternNoteGate {
        step: 0,
        voice: 1,
        gate: 64.0,
    })
    .unwrap();
    check(&app, [2.0, 63.0, 64.0, 0.3, 0.7]);
    app.apply(Action::Undo).unwrap();
    app.apply_pointer_op(DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 1,
        velocity: 0.5,
    })
    .unwrap();
    check(&app, [2.0, 0.5, 1.5, 0.5, 0.9]);
    app.apply(Action::Undo).unwrap();
    app.apply_pointer_op(DragOp::SetPatternNoteGate {
        step: 0,
        voice: 0,
        gate: 3.0,
    })
    .unwrap();
    check(&app, [3.0, 0.5, 1.5, 0.3, 0.7]);
}

fn score_view(frame: &crate::view::FrameView) -> &crate::view::ArrangeDeckView {
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            crate::view::DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("visible score")
}

#[test]
fn graph_hover_and_open_require_the_original_page() {
    let mut app = demo_app();
    app.apply(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    app.apply(StudioCommand::SetGraphMode(GraphMode::Signal))
        .unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "test");
    let source = frame.focused_lens_source().unwrap();
    for item in [
        HoverItem::GraphNode { col: 0, row: 0 },
        HoverItem::SignalCable(0),
    ] {
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [10.0, 30.0],
            tile: Some(frame.focused),
            deck: Some(DeckKind::Graph),
            entity: Some(frame.lens_hover(frame.focused, item).unwrap()),
            param: None,
            radial_target: None,
        }));
        app.apply(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        let before = app.graph_position();
        app.open_radial_from_focus().unwrap();
        assert!(app.radial().is_none());
        app.apply_pointer_op(source.clone().graph(GraphOp::SelectNode {
            col: 0,
            row: 0,
            open: true,
        }))
        .unwrap();
        assert_eq!(app.graph_mode(), GraphMode::Composition);
        assert_eq!(app.graph_position(), before);
        app.apply(StudioCommand::SetGraphMode(GraphMode::Signal))
            .unwrap();
    }
    let mut changed = app.project().clone();
    changed.racks.reverse();
    app.restore_recovered_snapshot(changed, LiveFlags::default())
        .unwrap();
    app.set_hovered_context(Some(HoveredContext {
        cursor_pos: [10.0, 30.0],
        tile: Some(frame.focused),
        deck: Some(DeckKind::Graph),
        entity: frame.lens_hover(frame.focused, HoverItem::GraphNode { col: 0, row: 0 }),
        param: None,
        radial_target: None,
    }));
    app.open_radial_from_focus().unwrap();
    assert!(app.radial().is_none());
    let before = app.revision();
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.revision(), before);
    assert!(app.flags().muted_racks.is_empty());
}
