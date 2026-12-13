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
    let revision = app.document().revision();
    app.view(crate::ViewOp::set_monitor(true)).unwrap();
    let output = app.layout().find_kind(DeckKind::Output).unwrap();
    assert_eq!(app.layout().focus(), before);
    app.studio(StudioCommand::GoDeck(DeckKind::Output)).unwrap();
    assert_eq!(app.layout().find_kind(DeckKind::Output), Some(output));
    assert_eq!(app.layout().focus(), before);
    assert!(app.layout().is_pinned(output));

    app.view(WorkspaceOp::ToggleTileZoom(output)).unwrap();
    assert_eq!(app.layout().focus(), output);
    assert!(app.layout().zoomed());
    assert!(
        !app.frame_view(&AudioSnapshot::default(), "")
            .chrome
            .show_compact_meter
    );
    app.view(WorkspaceOp::ToggleTileZoom(output)).unwrap();
    assert!(!app.layout().zoomed());
    app.press_keys(["Tab"]).unwrap();
    assert_eq!(app.layout().focus(), before);
    app.press_keys(["Shift+Tab"]).unwrap();
    assert_eq!(app.layout().focus(), output);
    app.press_keys(["z", "z"]).unwrap();
    assert!(app.layout().zoomed());
    app.press_keys(["z", "z"]).unwrap();
    assert!(!app.layout().zoomed());

    app.view(WorkspaceOp::CloseTile(output)).unwrap();
    let survivor = app.layout().focus();
    app.view(WorkspaceOp::ToggleTileZoom(output)).unwrap();
    assert_eq!(app.layout().focus(), survivor);
    assert!(!app.layout().zoomed());
    assert!(!app.editor().workspace().monitor_visible());
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn horizontal_and_vertical_zoom_bounds_frame_view_projection_and_reset() {
    let mut app = demo_app();
    let zoom_horizontal = |app: &mut App, kind, factor| {
        app.view(ViewportOp::ZoomDeckHorizontal {
            target: ViewportTarget::active(kind),
            factor,
            anchor: None,
        })
        .unwrap();
    };
    let zoom_vertical = |app: &mut App, kind, factor| {
        app.view(ViewportOp::ZoomDeckVertical {
            target: ViewportTarget::active(kind),
            factor,
        })
        .unwrap();
    };

    // Arrange H & V zoom
    zoom_horizontal(&mut app, DeckKind::Arrange, 2.0);
    assert!(app.editor().workspace().score_state().zoom > 1.5);
    zoom_vertical(&mut app, DeckKind::Arrange, 10.0);
    assert!(
        (app.editor().workspace().score_state().v_zoom - crate::state::ARRANGE_V_ZOOM_MAX).abs()
            < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Arrange, 0.01);
    assert!(
        (app.editor().workspace().score_state().v_zoom - crate::state::ARRANGE_V_ZOOM_MIN).abs()
            < 1e-6
    );

    // Pattern H & V zoom (select a >=16-step node so horizontal zoom range is >1x)
    let long_node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| app.document().project().node_period(n.id).unwrap() >= 16)
        .expect("demo node with >= 16 steps")
        .id;
    app.view(crate::ViewOp::SelectNode { node: long_node })
        .unwrap();
    zoom_horizontal(&mut app, DeckKind::Pattern, 2.0);
    assert!((app.editor().workspace().pattern_state().pattern_zoom() - 2.0).abs() < 1e-4);
    zoom_vertical(&mut app, DeckKind::Pattern, 10.0);
    assert!(
        (app.editor().workspace().pattern_state().pattern_v_zoom()
            - crate::state::PATTERN_V_ZOOM_MAX)
            .abs()
            < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Pattern, 0.01);
    assert!(
        (app.editor().workspace().pattern_state().pattern_v_zoom()
            - crate::state::PATTERN_V_ZOOM_MIN)
            .abs()
            < 1e-6
    );

    // Sample H & V zoom
    zoom_horizontal(&mut app, DeckKind::Sample, 500.0);
    assert!(
        (app.editor().workspace().sample().zoom() - crate::SampleDeckUiState::MAX_ZOOM).abs()
            < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Sample, 20.0);
    assert!(
        (app.editor().workspace().sample().v_zoom() - crate::state::SAMPLE_V_ZOOM_MAX).abs() < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Sample, 0.01);
    assert!(
        (app.editor().workspace().sample().v_zoom() - crate::state::SAMPLE_V_ZOOM_MIN).abs() < 1e-6
    );

    app.view(crate::WorkspaceOp::SplitTile {
        tile: app.layout().focus(),
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Graph),
    })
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
        (app.editor()
            .workspace()
            .graph()
            .current()
            .viewport()
            .horizontal
            - crate::state::GRAPH_ZOOM_MAX)
            .abs()
            < 1e-6
    );
    zoom_horizontal(&mut app, DeckKind::Graph, 0.01);
    assert!(
        (app.editor()
            .workspace()
            .graph()
            .current()
            .viewport()
            .horizontal
            - crate::state::GRAPH_ZOOM_MIN)
            .abs()
            < 1e-6
    );
    zoom_vertical(&mut app, DeckKind::Graph, 10.0);
    assert!(
        (app.editor()
            .workspace()
            .graph()
            .current()
            .viewport()
            .vertical
            - crate::state::GRAPH_V_ZOOM_MAX)
            .abs()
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
        app.view(ViewportOp::ResetDeckZoom {
            target: ViewportTarget::active(deck),
        })
        .unwrap();
    }
    let fv_reset = app.frame_view(&AudioSnapshot::default(), "ready");
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);
    assert!((app.editor().workspace().pattern_state().pattern_zoom() - 1.0).abs() < 1e-6);
    assert!((app.editor().workspace().sample().zoom() - 1.0).abs() < 1e-6);
    assert!((score_view(&fv_reset).vertical_zoom - 1.0).abs() < 1e-6);
    assert!((fv_reset.deck_zoom.pattern_v - 1.0).abs() < 1e-6);
    assert!((fv_reset.deck_zoom.sample_v - 1.0).abs() < 1e-6);
    assert!((graph_view(&fv_reset).horizontal - 1.0).abs() < 1e-6);
    assert!((graph_view(&fv_reset).vertical - 1.0).abs() < 1e-6);
}

#[test]
fn coalesced_fader_and_param_pair_drags_collapse_into_single_undo_steps() {
    let mut app = demo_app();
    let r = RackRef::Rack(app.document().project().racks[0].id);
    let initial_gain = app
        .document()
        .project()
        .rack_ref(r)
        .map(|r| &r.out)
        .unwrap()
        .gain;

    // 1. Explicit drag session: 10 fader moves -> 1 Undo
    app.begin_drag();
    for i in 1..=10 {
        let norm = (i as f32) * 0.08;
        app.pointer_drag(DragOp::SetRackFader { rack: r, norm })
            .unwrap();
    }
    assert_eq!(app.editor().input().drag().edits_committed(), 10);
    app.end_drag();
    assert!(!app.editor().input().drag().is_active());
    let after_drag1 = app
        .document()
        .project()
        .rack_ref(r)
        .map(|r| &r.out)
        .unwrap()
        .gain;
    assert!((after_drag1 - initial_gain).abs() > 1e-3);

    // 2. Second independent drag session on same fader -> separate Undo step
    app.begin_drag();
    for i in 1..=5 {
        let norm = 0.2 + (i as f32) * 0.05;
        app.pointer_drag(DragOp::SetRackFader { rack: r, norm })
            .unwrap();
    }
    app.end_drag();

    // First Undo restores end of drag #1; second Undo restores original gain.
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!(
        (app.document()
            .project()
            .rack_ref(r)
            .map(|r| &r.out)
            .unwrap()
            .gain
            - after_drag1)
            .abs()
            < 1e-5
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!(
        (app.document()
            .project()
            .rack_ref(r)
            .map(|r| &r.out)
            .unwrap()
            .gain
            - initial_gain)
            .abs()
            < 1e-5
    );

    // 3. 10 sequential SetParamPairNormalized ops (2D Bode/EQ handle drag) -> 1 Undo
    app.author(crate::RackOp::AddEffect {
        rack: r,
        kind: cadence_core::mixer::EffectKindTag::Eq,
    })
    .unwrap();
    let eq_id = app
        .document()
        .project()
        .rack_chain(r)
        .unwrap()
        .last()
        .unwrap()
        .id;
    let addr_freq = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::MidFreq,
    };
    let addr_gain = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::Mid,
    };
    let freq_before = app.parameters().read_param_native(addr_freq).unwrap();
    let gain_before = app.parameters().read_param_native(addr_gain).unwrap();
    app.begin_drag();

    for i in 1..=10 {
        let t = i as f32 / 10.0;
        app.pointer_drag(DragOp::SetParamPairNormalized {
            a: (addr_freq, 0.2 + t * 0.6),
            b: (addr_gain, 0.2 + t * 0.6),
        })
        .unwrap();
    }
    app.end_drag();
    assert!((app.parameters().read_param_native(addr_freq).unwrap() - freq_before).abs() > 1.0);
    assert!((app.parameters().read_param_native(addr_gain).unwrap() - gain_before).abs() > 0.5);

    app.author(crate::HistoryStep::Undo).unwrap();
    assert!((app.parameters().read_param_native(addr_freq).unwrap() - freq_before).abs() < 1e-4);
    assert!((app.parameters().read_param_native(addr_gain).unwrap() - gain_before).abs() < 1e-4);
}

#[test]
fn chrome_focus_trail_and_arrange_pointer_ops() {
    let mut app = demo_app();

    // Play toggle, follow cycle, clear clips
    let out_play = app.studio(crate::StudioCommand::PlayOrStopPreview).unwrap();
    assert!(app.playback().playing());
    assert!(out_play
        .transport
        .contains(&TransportIntent::Play { playing: true }));
    app.studio(crate::StudioCommand::PlayOrStopPreview).unwrap();
    assert!(!app.playback().playing());

    let out_clear = app.live(crate::LiveOp::ClearMeters { rack: None }).unwrap();
    assert_eq!(out_clear.clear_mixer_meters, Some(None));

    let follow_before = app.playback().follow_mode();
    app.live(crate::LiveOp::toggle_follow()).unwrap();
    assert_ne!(app.playback().follow_mode(), follow_before);

    // OpenDeck & trail breadcrumb navigation (Arrange -> Pattern -> Mixer -> Macros)
    let first_node = app.document().project().nodes[0].id;
    app.view(crate::ViewOp::SelectNode { node: first_node })
        .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );
    app.view(WorkspaceOp::OpenDeck(DeckKind::Mixer)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Mixer)
    );
    app.view(WorkspaceOp::OpenDeck(DeckKind::Macros)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Macros)
    );
    let trail = app.frame_view(&Default::default(), "").chrome.trail;
    assert_eq!(trail.len(), 4);
    assert_eq!(trail[0], "SCORE");
    app.view(WorkspaceOp::ActivateTrailCrumb(2)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Mixer)
    );
    app.view(WorkspaceOp::ActivateTrailCrumb(0)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );

    // FocusTile switches between visible BSP tiles cleanly
    let arrange_tile = app.layout().find_kind(DeckKind::Arrange).unwrap();
    let other_tile = app
        .layout()
        .visible()
        .into_iter()
        .find(|&id| id != arrange_tile)
        .unwrap();
    let other_kind = app.layout().deck(other_tile).unwrap().kind;
    app.view(WorkspaceOp::FocusTile(other_tile)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(other_kind)
    );
    app.view(WorkspaceOp::FocusTile(arrange_tile)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );

    // Arrange seek, section select, lane select, mute/solo
    let seek_out = app
        .pointer_score(ScoreOp::SeekArrangeStep { step: 32 })
        .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 32);
    assert!(seek_out
        .transport
        .iter()
        .any(|t| matches!(t, TransportIntent::Seek { .. })));

    if let Some((inst_id, inst_start)) = app
        .document()
        .project()
        .instances
        .first()
        .map(|inst| (inst.id, inst.start_step))
    {
        app.pointer_score(ScoreOp::SelectArrangeSection {
            instance_id: inst_id,
        })
        .unwrap();
        assert_eq!(app.editor().workspace().arrange().step, inst_start);
    }

    let lane_id = app.document().project().lanes[0].id;
    app.pointer_score(ScoreOp::SelectArrangeLane { lane_id })
        .unwrap();
    assert_eq!(app.editor().workspace().selection().lane(), Some(lane_id));
    app.pointer_score(ScoreOp::ToggleLaneMute { lane_id })
        .unwrap();
    assert!(app.document().flags().lane_muted(lane_id));
    app.pointer_score(ScoreOp::ToggleLaneSolo { lane_id })
        .unwrap();
    assert!(app.document().flags().lane_solo(lane_id));

    // Placement select, move (coalesced), resize (coalesced), and double-click open
    let (pl_lane, pl_id, pl_start, pl_len) = app
        .document()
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
    app.pointer_score(ScoreOp::SelectArrangePlacement {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(pl_id)
    );

    app.begin_drag();
    for delta in [4u32, 8, 12, 16] {
        app.pointer_drag(DragOp::MoveArrangePlacement {
            lane_id: pl_lane,
            placement_id: pl_id,
            new_start_step: pl_start + delta,
        })
        .unwrap();
    }
    app.end_drag();
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .start_step(),
        (pl_start + 16) as i32
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .start_step(),
        pl_start as i32
    );

    app.begin_drag();
    for extra in [4u32, 8, 12] {
        app.pointer_drag(DragOp::ResizeArrangePlacement {
            lane_id: pl_lane,
            placement_id: pl_id,
            new_length_steps: pl_len + extra,
        })
        .unwrap();
    }
    app.end_drag();
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .length_steps(),
        pl_len + 12
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pl_id)
            .unwrap()
            .length_steps(),
        pl_len
    );

    app.pointer_score(ScoreOp::OpenArrangePlacement {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );
}

#[test]
fn pattern_notes_rhythm_values_and_source_pointer_ops() {
    let mut app = demo_app();

    // Create a literal Notes node and open it
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("PointerNotes".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: Vec::new(),
        },
    })
    .unwrap();
    let notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerNotes"))
        .unwrap()
        .id;
    app.view(crate::ViewOp::SelectNode { node: notes_id })
        .unwrap();

    // Select step, add two chord voices, focus existing voice without removing it
    app.pointer_material(MaterialOp::SelectPatternStep { step: 2 })
        .unwrap();
    assert_eq!(app.editor().workspace().material_position().step(), 2);
    app.pointer_material(MaterialOp::TogglePatternNote { step: 2, midi: 60 })
        .unwrap();
    app.pointer_material(MaterialOp::TogglePatternNote { step: 2, midi: 67 })
        .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .voices_at(app.editor().workspace().material_position().step())
            .len(),
        2
    );
    app.pointer_material(MaterialOp::TogglePatternNote { step: 2, midi: 60 })
        .unwrap();
    assert_eq!(app.editor().workspace().material_position().voice(), 0);
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .voices_at(app.editor().workspace().material_position().step())
            .len(),
        2
    );

    // Coalesced gate & velocity drags
    app.begin_drag();
    for g in [1.0f32, 1.5, 2.0, 2.5] {
        app.pointer_drag(DragOp::SetPatternNoteGate {
            step: 2,
            voice: 0,
            gate: g,
        })
        .unwrap();
    }
    app.end_drag();
    assert!(
        (app.editor()
            .workspace()
            .material_context(app.document().project())
            .voices_at(app.editor().workspace().material_position().step())[0]
            .properties
            .gate
            .as_f32()
            - 2.5)
            .abs()
            < 1e-4
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!(
        (app.editor()
            .workspace()
            .material_context(app.document().project())
            .voices_at(app.editor().workspace().material_position().step())[0]
            .properties
            .gate
            .as_f32()
            - DEFAULT_GATE)
            .abs()
            < 1e-4
    );

    app.begin_drag();
    for v in [0.4f32, 0.6, 0.95] {
        app.pointer_drag(DragOp::SetPatternNoteVelocity {
            step: 2,
            voice: 1,
            velocity: v,
        })
        .unwrap();
    }
    app.end_drag();
    assert!(
        (app.editor()
            .workspace()
            .material_context(app.document().project())
            .voices_at(app.editor().workspace().material_position().step())[1]
            .properties
            .velocity
            .as_f32()
            - 0.95)
            .abs()
            < 1e-4
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!(
        (app.editor()
            .workspace()
            .material_context(app.document().project())
            .voices_at(app.editor().workspace().material_position().step())[1]
            .properties
            .velocity
            .as_f32()
            - DEFAULT_VELOCITY)
            .abs()
            < 1e-4
    );

    // Rhythm toggle
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("PointerRhythm".into()),
        body: NodeBody::Rhythm {
            steps: vec![false; 8],
        },
    })
    .unwrap();
    let rhythm_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerRhythm"))
        .unwrap()
        .id;
    app.view(crate::ViewOp::SelectNode { node: rhythm_id })
        .unwrap();
    app.pointer_material(MaterialOp::ToggleRhythmStep { step: 3 })
        .unwrap();
    let NodeBody::Rhythm { steps } = &app.document().project().node(rhythm_id).unwrap().body else {
        panic!("expected rhythm");
    };
    assert!(steps[3]);

    // Values point drag (coalesced) + Degrees rounding validation
    app.author(crate::MaterialEdit::CreateNode {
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
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerCurve"))
        .unwrap()
        .id;
    app.view(crate::ViewOp::SelectNode { node: curve_id })
        .unwrap();
    app.begin_drag();
    for v in [0.4f32, 0.6, 0.85] {
        app.pointer_drag(DragOp::SetValuePoint { index: 4, value: v })
            .unwrap();
    }
    app.end_drag();
    assert!((app.document().project().value_at(curve_id, 4.0).unwrap() - 0.85).abs() < 1e-4);
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!((app.document().project().value_at(curve_id, 4.0).unwrap() - 0.25).abs() < 1e-4);

    // Degrees value curve rounds fractional pointer coordinates to valid integral degrees
    app.author(crate::MaterialEdit::CreateNode {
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
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("PointerDegrees"))
        .unwrap()
        .id;
    app.view(crate::ViewOp::SelectNode { node: deg_id })
        .unwrap();
    app.pointer_drag(DragOp::SetValuePoint {
        index: 2,
        value: 3.7,
    })
    .unwrap();
    assert!((app.document().project().value_at(deg_id, 2.0).unwrap() - 4.0).abs() < 1e-4);

    // OpenSourceNode switches Pattern target cleanly
    app.pointer_material(MaterialOp::OpenSourceNode { node_id: notes_id })
        .unwrap();
    assert_eq!(app.editor().workspace().selection().node(), Some(notes_id));
}

#[test]
fn rack_patchbay_cable_connect_disconnect_mixer_and_effect_ops() {
    let mut app = demo_app();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();

    // Tabs, modules, zones, control rows
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackTab(RackTab::Patchbay)),
    )
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    app.pointer_lens(crate::pointer::focused_test_source(&app).sound(
        SoundOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: false,
        },
    ))
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .rack_ui()
            .patchbay_position(&crate::rack::patchbay_columns(
                app.editor()
                    .workspace()
                    .active_rack_zone(app.document().project(), rack_id)
                    .unwrap()
            ))
            .0,
        0
    );
    app.pointer_lens(crate::pointer::focused_test_source(&app).sound(
        SoundOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: true,
        },
    ))
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackTab(RackTab::Patchbay)),
    )
    .unwrap();

    // Ensure an LFO and Filter exist in active zone to test intelligent InPort selection
    let zone_id = app
        .editor()
        .workspace()
        .active_rack_zone(app.document().project(), rack_id)
        .unwrap()
        .id();
    app.author(crate::RackOp::AddModule {
        rack: rack_id,
        zone: zone_id,
        kind: ModuleKindTag::Lfo,
        name: Some("TestLfo".into()),
    })
    .unwrap();
    let lfo_id = app
        .editor()
        .workspace()
        .active_rack_zone(app.document().project(), rack_id)
        .unwrap()
        .modules()
        .iter()
        .find(|m| m.name == "TestLfo")
        .unwrap()
        .id;
    let filter_id = app
        .editor()
        .workspace()
        .active_rack_zone(app.document().project(), rack_id)
        .unwrap()
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Filter)
        .unwrap()
        .id;

    let cables_before = app
        .editor()
        .workspace()
        .active_rack_zone(app.document().project(), rack_id)
        .unwrap()
        .cables()
        .len();
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sound(SoundOp::ConnectRackCable {
            from_module: lfo_id,
            to_module: filter_id,
            to_port_index: None,
        }),
    )
    .unwrap();
    let new_cable = app
        .editor()
        .workspace()
        .active_rack_zone(app.document().project(), rack_id)
        .unwrap()
        .cables()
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

    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackCable(new_cable.id)),
    )
    .unwrap();
    assert_eq!(
        app.editor().workspace().rack_ui().patchbay_cable_id,
        Some(new_cable.id)
    );
    app.pointer_lens(crate::pointer::focused_test_source(&app).sound(
        SoundOp::DisconnectRackCable {
            cable_id: new_cable.id,
        },
    ))
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .active_rack_zone(app.document().project(), rack_id)
            .unwrap()
            .cables()
            .len(),
        cables_before
    );

    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackTab(RackTab::Panel)),
    )
    .unwrap();
    app.pointer_lens(crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackModule(1)))
        .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().panel_slot, 1);
    app.pointer_control(ControlOp::SelectControlRow(2)).unwrap();
    app.pointer_lens(crate::pointer::focused_test_source(&app).sound(SoundOp::SelectRackZone(0)))
        .unwrap();

    // Mixer rack select, pan, mute, solo, effect open, and effect bypass
    let r = RackRef::Rack(app.document().project().racks[0].id);
    app.pointer_mixer(MixerOp::SelectMixerRack(r)).unwrap();
    assert_eq!(app.editor().workspace().selection().rack(), r);
    app.pointer_mixer(MixerOp::SelectMixerSlot(MixerSlot::Pan))
        .unwrap();
    assert_eq!(app.editor().workspace().mixer().slot(), MixerSlot::Pan);
    app.pointer_drag(DragOp::SetRackPan {
        rack: r,
        norm: 0.75,
    })
    .unwrap();
    assert!(
        (app.document()
            .project()
            .rack_ref(r)
            .map(|r| &r.out)
            .unwrap()
            .pan
            - 0.5)
            .abs()
            < 1e-4
    );

    app.pointer_mixer(MixerOp::ToggleRackMute(r)).unwrap();
    assert!(app.document().flags().rack_muted(r));
    app.pointer_mixer(MixerOp::ToggleRackSolo(r)).unwrap();
    assert!(app.document().flags().rack_solo(r));

    app.author(crate::RackOp::AddEffect {
        rack: r,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let slot_idx = app.document().project().rack_chain(r).unwrap().len() - 1;
    let dev_id = app.document().project().rack_chain(r).unwrap()[slot_idx].id;
    app.pointer_mixer(MixerOp::OpenRackEffect {
        rack: r,
        slot: slot_idx,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Effect(dev_id));
    app.pointer_chain(ChainOp::ToggleFocusedEffectBypass)
        .unwrap();
    assert!(app.document().project().device(dev_id).unwrap().1.bypassed);
}

fn insert_wave(io: &crate::MemoryHostIo, frames: usize) {
    io.insert_sample(
        "/virtual/test.wav",
        std::sync::Arc::new(cadence_core::sampler::SampleData {
            name: "test.wav".into(),
            path_label: "test.wav".into(),
            resolved_path: std::path::PathBuf::from("/virtual/test.wav"),
            sample_rate: 48_000,
            channels: 1,
            frames,
            left: vec![0.1_f32; frames].into_boxed_slice(),
            right: None,
            peaks: vec![(0.1_f32, -0.1_f32); 16].into_boxed_slice(),
            meta: cadence_core::sampler::SampleMetadata::default(),
        }),
    );
}

#[test]
fn sample_deck_pointer_ops_and_coalesced_region_slice_drags() {
    let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
    insert_wave(&io, 4096);
    let mut app = App::new_with_host_io(Project::demo(), "/virtual/notes.json".into(), io).unwrap();
    // Put a sampler template onto the first Voice Rack and bind synthetic slices/crop
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.author(crate::RackOp::SetRackPatch {
        rack: rack_id,
        patch: RackPatch::from_template(RackTemplate::Sampler),
    })
    .unwrap();
    app.author(crate::RackOp::ZoneSetSample {
        rack: Some(rack_id),
        path: "test.wav".into(),
    })
    .unwrap();
    app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
    let (rack, zone, module) = app
        .editor()
        .workspace()
        .resolve_sample_deck_target(app.document().project())
        .expect("sample target");

    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SetSampleCursor { frame: 512 }),
    )
    .unwrap();
    assert_eq!(app.editor().workspace().sample().cursor_frame(), 512);

    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SelectSampleToolbar(2)),
    )
    .unwrap();
    assert_eq!(
        app.editor().workspace().sample().toolbar_field(),
        SampleToolbarField::MinGap
    );

    // Coalesced crop & loop drags collapse cleanly
    app.begin_drag();
    for start in [100usize, 200, 300] {
        app.pointer_lens(crate::pointer::focused_test_source(&app).sample(
            SampleOp::SetSampleCrop {
                start: Some(start),
                end: Some(2000),
            },
        ))
        .unwrap();
    }
    app.end_drag();
    let smp = crate::param_ops::sampler_module(
        app.document().project(),
        crate::module_sample_key(rack, zone, module),
    )
    .unwrap();
    assert_eq!(smp.sample_start, 300);
    assert_eq!(smp.sample_end, 2000);
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        crate::param_ops::sampler_module(
            app.document().project(),
            crate::module_sample_key(rack, zone, module)
        )
        .unwrap()
        .sample_start,
        0
    );

    app.begin_drag();
    for ls in [120usize, 240, 360] {
        app.pointer_lens(crate::pointer::focused_test_source(&app).sample(
            SampleOp::SetSampleLoop {
                start: Some(ls),
                end: Some(1500),
            },
        ))
        .unwrap();
    }
    app.end_drag();
    let smp_loop = crate::param_ops::sampler_module(
        app.document().project(),
        crate::module_sample_key(rack, zone, module),
    )
    .unwrap();
    assert_eq!(smp_loop.loop_mode, SampleLoopMode::Forward);
    assert_eq!(smp_loop.loop_start, 360);
    assert_eq!(smp_loop.loop_end, 1500);
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        crate::param_ops::sampler_module(
            app.document().project(),
            crate::module_sample_key(rack, zone, module)
        )
        .unwrap()
        .loop_mode,
        SampleLoopMode::Off
    );

    // Slice select & coalesced move
    app.author(crate::SampleSongOp::SetSamplerSlices {
        rack,
        zone,
        module,
        slices: vec![SampleSlice::new(0, None), SampleSlice::new(400, None)],
    })
    .unwrap();
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SelectSampleSlice { index: 1 }),
    )
    .unwrap();
    assert_eq!(app.editor().workspace().sample().cursor_frame(), 400);

    app.begin_drag();
    for f in [450usize, 520, 600] {
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sample(SampleOp::MoveSampleSlice { index: 1, frame: f }),
        )
        .unwrap();
    }
    app.end_drag();
    assert_eq!(
        crate::param_ops::sampler_module(
            app.document().project(),
            crate::module_sample_key(rack, zone, module)
        )
        .unwrap()
        .slices[1]
            .frame,
        600
    );
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        crate::param_ops::sampler_module(
            app.document().project(),
            crate::module_sample_key(rack, zone, module)
        )
        .unwrap()
        .slices[1]
            .frame,
        400
    );
}

#[test]
fn bank_macros_graphs_devices_overlays_and_scroll_deck() {
    let mut app = demo_app();

    // Bank section launch, slot launch, material select & open
    app.pointer_performance(PerformanceOp::LaunchBankSection { index: 0 })
        .unwrap();
    app.pointer_performance(PerformanceOp::LaunchBankSlot {
        lane_idx: 0,
        slot_idx: 0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().bank().lane_index(), 0);
    app.pointer_performance(PerformanceOp::SelectBankMaterial {
        index: 0,
        open: true,
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );

    // Macros select, coalesced dial drag, binding select
    let out_gain = ParamRef::Out {
        rack: RackRef::Master,
        param: OutParam::Gain,
    };
    app.author(crate::ParamOp::BindMacro {
        index: 1,
        target: out_gain,
        min: 0.2,
        max: 0.8,
    })
    .unwrap();
    app.pointer_performance(PerformanceOp::SelectMacro { index: 1 })
        .unwrap();
    assert_eq!(app.editor().workspace().macros().slot(), 1);
    app.begin_drag();
    for v in [0.2f32, 0.5, 0.9] {
        app.pointer_drag(DragOp::SetMacroValue { index: 1, value: v })
            .unwrap();
    }
    app.end_drag();
    assert!((app.document().project().macro_control(1).unwrap().value - 0.9).abs() < 1e-4);
    app.author(crate::HistoryStep::Undo).unwrap();
    assert!(app.document().project().macro_control(1).unwrap().value < 0.01);
    app.pointer_performance(PerformanceOp::SelectMacroBinding {
        index: 1,
        binding: 0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().macros().binding(), Some(0));

    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let map = app.layout().focus();
    if !app.layout().is_pinned(map) {
        app.view(crate::WorkspaceOp::ToggleTilePin(map)).unwrap();
    }
    app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
        .unwrap();
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).graph(GraphOp::SelectNode {
            col: 2,
            row: 0,
            open: false,
        }),
    )
    .unwrap();
    assert_eq!(app.editor().workspace().graph().mode(), GraphMode::Signal);
    assert_eq!(app.editor().workspace().graph().signal().position().0, 2);
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).graph(GraphOp::SelectSignalCable { index: 0 }),
    )
    .unwrap();
    assert!(app.status().contains("cable"));
    app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
        .unwrap();
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).graph(GraphOp::SelectNode {
            col: 0,
            row: 0,
            open: true,
        }),
    )
    .unwrap();
    assert_eq!(
        app.editor().workspace().graph().mode(),
        GraphMode::Composition
    );

    // Devices tabs & rows
    app.studio(StudioCommand::GoDeck(DeckKind::Midi)).unwrap();
    app.pointer_performance(PerformanceOp::SelectDevicesTab(DevicesTab::Audio))
        .unwrap();
    assert_eq!(app.devices().tab, DevicesTab::Audio);
    app.pointer_performance(PerformanceOp::SelectDevicesRow {
        row: 3,
        activate: false,
    })
    .unwrap();
    assert_eq!(app.devices().cursor, 3);
    app.pointer_performance(PerformanceOp::SelectDevicesTab(DevicesTab::Midi))
        .unwrap();
    app.pointer_performance(PerformanceOp::SelectDevicesRow {
        row: 4,
        activate: true,
    })
    .unwrap();
    assert_eq!(app.midi().cursor(), 4);

    // Overlays: Help tabs + scroll + dismiss, Settings row select + dismiss
    app.studio(crate::StudioCommand::HELP).unwrap();
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectTab(2)))
        .unwrap();
    assert_eq!(
        app.projection(&Default::default())
            .build_help_view()
            .active_tab,
        2
    );
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(3)))
        .unwrap();
    assert!(app.editor().overlays().card_scroll().unwrap() > 0);
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(!app.editor().show_help());

    app.studio(crate::StudioCommand::OpenSettings).unwrap();
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(4)))
        .unwrap();
    assert_eq!(app.editor().overlays().settings().cursor(), 4);
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(!app.editor().show_settings());

    // FileHub tabs, Native Finder ActionButton(0), & dismiss
    app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
        FileHubTab::Quick,
    )))
    .unwrap();
    let dlg_out = app
        .pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(0)),
        )
        .unwrap();
    let request = dlg_out.file_dialog.unwrap();
    assert_eq!(request.description(), &FileDialogKind::OpenProject);
    assert!(app.is_file_dialog_current(&request));
    app.session(request.complete(None)).unwrap();
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectTab(2)))
        .unwrap();
    assert_eq!(
        app.editor().overlays().file_hub().map(|h| h.tab),
        Some(FileHubTab::Save)
    );
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(1)))
        .unwrap();
    assert_eq!(
        app.editor().overlays().file_hub().map(|h| h.cursor),
        Some(1)
    );
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(app.editor().overlays().file_hub().is_none());

    // PresetBrowser category tabs & dismiss
    let rack0 = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack0)))
        .unwrap();
    app.studio(crate::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectTab(1)))
        .unwrap();
    assert_eq!(
        app.projection(&Default::default())
            .preset_browser()
            .map(|v| v.active_category),
        Some("Synth")
    );
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(app
        .projection(&Default::default())
        .preset_browser()
        .is_none());

    // Dirty Quit confirm dialog projects [0: Save & Quit, 1: Discard & Quit, 2: Cancel]
    app.author(crate::ScoreEdit::SetTempo { bpm: 161.0 })
        .unwrap();
    app.studio(crate::StudioCommand::Quit).unwrap();
    let cancel_out = app
        .pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(2)),
        )
        .unwrap();
    assert!(!cancel_out.quit);
    assert!(!app.bindings().confirming());
    app.author(crate::ScoreEdit::SetTempo { bpm: 161.0 })
        .unwrap();
    app.studio(crate::StudioCommand::Quit).unwrap();
    let confirm_out = app
        .pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(SheetOp::ActivateButton(1)),
        )
        .unwrap();
    assert!(confirm_out.quit);
    assert!(!app.bindings().confirming());

    // Palette row selection + dismiss
    app.studio(crate::StudioCommand::OpenPalette).unwrap();
    app.press_keys([crate::KeyStep::text("mix")]).unwrap();
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::SelectRow(0)))
        .unwrap();
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert!(app
        .projection(&Default::default())
        .palette()
        .map(|p| p.query)
        .as_deref()
        .is_none());

    // ScrollDeck on Arrange, Mixer, Graph pans viewports strictly without mutating selection!
    app.view(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Arrange),
        factor: 2.0,
        anchor: None,
    })
    .unwrap();
    let step_before = app.editor().workspace().arrange().step;
    let lane_before = app.editor().workspace().selection().lane();
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 2.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, step_before);
    assert_eq!(app.editor().workspace().selection().lane(), lane_before);
    assert!(app.editor().workspace().score_state().viewport_start_step > 0);
    let rack_before = app.editor().workspace().selection().rack();
    let slot_before = app.editor().workspace().mixer().slot();
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Mixer),
        delta_x: 1.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().selection().rack(), rack_before);
    assert_eq!(app.editor().workspace().mixer().slot(), slot_before);
    let graph_col_before = app.editor().workspace().graph().signal().position().0;
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Graph),
        delta_x: 1.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().graph().signal().position().0,
        graph_col_before
    );
    assert_eq!(
        app.editor().workspace().graph().current().viewport().column,
        Some(1)
    );
}

#[test]
fn sample_end_clamping_bank_two_lanes_modal_barriers_coalescing_and_zoom_reset() {
    let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
    let mut app =
        App::new_with_host_io(Project::demo(), "/virtual/notes.json".into(), io.clone()).unwrap();

    // 1. Sample CropEnd / LoopEnd `end: Some(0)` clamps to `start + min_span` instead of teleporting to end.
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    let zone_id = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .id();
    app.author(crate::RackOp::AddModule {
        rack: rack_id,
        zone: zone_id,
        kind: cadence_core::rack::ModuleKindTag::Sampler,
        name: Some("TestSmp".into()),
    })
    .unwrap();
    let mod_id = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .zone(zone_id)
        .unwrap()
        .modules()
        .iter()
        .find(|m| matches!(m.kind, cadence_core::rack::ModuleKind::Sampler(_)))
        .unwrap()
        .id;
    insert_wave(&io, 1_000);
    app.author(crate::RackOp::ZoneSetSample {
        rack: Some(rack_id),
        path: "test.wav".into(),
    })
    .unwrap();
    crate::pointer::open_waveform(&mut app, crate::module_sample_key(rack_id, zone_id, mod_id));
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SetSampleCrop {
            start: Some(100),
            end: Some(800),
        }),
    )
    .unwrap();
    app.begin_drag();
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SetSampleCrop {
            start: None,
            end: Some(0),
        }),
    )
    .unwrap();
    app.end_drag();
    let smp = crate::param_ops::sampler_module(
        app.document().project(),
        crate::module_sample_key(rack_id, zone_id, mod_id),
    )
    .unwrap();
    assert_eq!(smp.sample_end, 116);
    app.begin_drag();
    app.pointer_lens(
        crate::pointer::focused_test_source(&app).sample(SampleOp::SetSampleLoop {
            start: Some(100),
            end: Some(0),
        }),
    )
    .unwrap();
    app.end_drag();
    let smp = crate::param_ops::sampler_module(
        app.document().project(),
        crate::module_sample_key(rack_id, zone_id, mod_id),
    )
    .unwrap();
    assert_eq!(smp.loop_end, 116);

    // 2. Bank 2 (lane index >= 10) menu & actions target project.lanes[lane_idx] directly.
    while app.document().project().lanes.len() < 12 {
        let idx = app.document().project().lanes.len() + 1;
        app.author(crate::ScoreEdit::CreateLane {
            name: format!("ExtraLane{idx}"),
            rack: rack_id,
        })
        .unwrap();
    }
    let lane_10_id = app.document().project().lanes[10].id;
    let lane_10_name = app.document().project().lanes[10].name.clone();
    app.pointer_overlay(OverlayOp::OpenRadial {
        target: RadialTarget::Bank {
            lane_idx: 10,
            slot_idx: None,
        },
        anchor_x: 100.0,
        anchor_y: 100.0,
    })
    .unwrap();
    let ring_title = app
        .editor()
        .overlays()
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
    assert!(app.playback().stage().effective_lane_flag(
        app.document(),
        lane_10_id,
        crate::live_session::MixFlag::Mute
    ));

    // 3. Per-`(gesture_id, ParamRef)` coalescing & ValueInput return_mode preservation.
    let rack_ref = app.editor().workspace().selection().rack();
    app.pointer_overlay(OverlayOp::OpenRadial {
        target: RadialTarget::MixerRack { rack: rack_ref },
        anchor_x: 120.0,
        anchor_y: 120.0,
    })
    .unwrap();
    let rev_before = app.document().revision();
    app.pointer_drag(DragOp::ScrubRadialPetal {
        stamp: app.overlay_stamp().unwrap(),
        index: 0,
        norm: 0.40,
    })
    .unwrap();
    app.pointer_drag(DragOp::ScrubRadialPetal {
        stamp: app.overlay_stamp().unwrap(),
        index: 1,
        norm: 0.75,
    })
    .unwrap();
    assert!(app.document().revision() >= rev_before + 2);
    // Undo once must revert ONLY Pan (index 1), preserving Fader (index 0).
    app.press_keys(["Esc", "u"]).unwrap();
    let fader_norm = app
        .parameters()
        .read_param_normalized(ParamRef::Out {
            rack: rack_ref,
            param: OutParam::Gain,
        })
        .unwrap();
    assert!((fader_norm - 0.40).abs() < 0.02);

    let score = ViewportTarget::active(DeckKind::Arrange);
    app.view(ViewportOp::ZoomDeckHorizontal {
        target: score,
        factor: 2.0,
        anchor: None,
    })
    .unwrap();
    let zoom_before = app.editor().workspace().score_state().zoom;
    assert!(zoom_before > 1.0);

    // `=` on Sculpt petal opens ValueInput stacked over Radial and returns to Radial on backdrop dismiss.
    app.pointer_overlay(OverlayOp::OpenRadial {
        target: RadialTarget::MixerRack { rack: rack_ref },
        anchor_x: 120.0,
        anchor_y: 120.0,
    })
    .unwrap();
    app.press_keys(["="]).unwrap();
    assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Dismiss))
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "RADIAL");

    // 4. Hard modal barrier blocks background ZoomDeck* & ScrollDeck while an overlay is open.
    app.view(ViewportOp::ResetDeckZoom { target: score })
        .unwrap();
    assert_eq!(app.editor().workspace().score_state().zoom, zoom_before);
    let step_before = app.editor().workspace().arrange().step;
    app.view(ViewportOp::ZoomDeckHorizontal {
        anchor: None,
        target: score,
        factor: 1.5,
    })
    .unwrap();
    app.view(ViewportOp::ScrollDeck {
        target: score,
        delta_x: 3.0,
        delta_y: 0.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().score_state().zoom, zoom_before);
    assert_eq!(app.editor().workspace().arrange().step, step_before);
    app.studio(crate::StudioCommand::DismissOverlay).unwrap();

    // 5. Non-finite zoom sanitation & full zoom reset across New document boundary.
    for (kind, factor) in [
        (DeckKind::Arrange, f32::NAN),
        (DeckKind::Pattern, f32::INFINITY),
    ] {
        app.view(ViewportOp::ZoomDeckVertical {
            target: ViewportTarget::active(kind),
            factor,
        })
        .unwrap();
    }
    app.view(crate::pointer::ViewportOp::ScrollDeck {
        target: crate::pointer::ViewportTarget::active(crate::DeckKind::Pattern),
        delta_x: 0.,
        delta_y: 5.,
    })
    .unwrap();
    app.view(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Rack),
        factor: 1.6,
        anchor: None,
    })
    .unwrap();
    let fv = app.frame_view(&AudioSnapshot::default(), "ok");
    assert!(score_view(&fv).vertical_zoom.is_finite());
    assert!(fv.deck_zoom.pattern_v.is_finite());
    app.session(crate::SessionOp::New { title: None }).unwrap();
    assert!((app.editor().workspace().score_state().zoom - 1.0).abs() < 1e-6);
    assert!((app.editor().workspace().score_state().v_zoom - 1.0).abs() < 1e-6);
    assert!((app.editor().workspace().pattern_state().pattern_zoom() - 1.0).abs() < 1e-6);
    assert!((app.editor().workspace().pattern_state().pattern_v_zoom() - 1.0).abs() < 1e-6);
    assert_eq!(
        app.editor()
            .workspace()
            .pattern_state()
            .pattern_pitch_scroll,
        0
    );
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
}

#[test]
fn empty_sound_design_lane_lifecycle_syncs_rack_rename_and_clip_playhead() {
    let mut app = App::new_in_memory(Project::empty(), "scratch.json".into()).unwrap();
    app.view(crate::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::SoundDesign,
    ))
    .unwrap();
    assert!(
        app.layout().find_kind(DeckKind::Bank).is_some()
            && app.layout().find_kind(DeckKind::Rack).is_none(),
        "empty Sound Design starts with Bank placeholder until first Voice Rack exists"
    );

    // 1. Adding the first Lane promotes the unpinned Bank placeholder to Rack in-place.
    app.pointer_score(ScoreOp::QuickAddLane).unwrap();
    assert_eq!(
        app.layout().active_preset(),
        Some(WorkspacePreset::SoundDesign)
    );
    assert!(
        app.layout().find_kind(DeckKind::Rack).is_some(),
        "first lane must promote empty Bank placeholder to Rack"
    );
    let lane_id = app.document().project().lanes[0].id;
    let rack_id = app.document().project().lanes[0].rack;
    assert_eq!(app.document().project().lanes[0].name, "Track 1");
    assert_eq!(
        app.document().project().rack(rack_id).unwrap().name,
        "Track 1 Synth"
    );

    // 2. Renaming the freshly created lane atomically syncs its default Synth Rack.
    app.author(crate::ScoreEdit::RenameLane {
        lane: lane_id,
        name: "Lead".into(),
    })
    .unwrap();
    assert_eq!(app.document().project().lane(lane_id).unwrap().name, "Lead");
    assert_eq!(
        app.document().project().rack(rack_id).unwrap().name,
        "Lead Synth"
    );

    // Single Undo reverts lane and Synth Rack together.
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project().lane(lane_id).unwrap().name,
        "Track 1"
    );
    assert_eq!(
        app.document().project().rack(rack_id).unwrap().name,
        "Track 1 Synth"
    );

    app.view(crate::WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::Compose,
    ))
    .unwrap();
    // 3. Double-clicking an empty lane snaps clip start AND cues playhead to bar start (step 16).
    let out = app
        .pointer_score(ScoreOp::CreateAndPlacePatternAt { lane_id, step: 23 })
        .unwrap();
    assert_eq!(app.editor().workspace().arrange().step, 16);
    assert_eq!(
        app.playback().song_step_heard(),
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
    app.pointer_score(ScoreOp::QuickAddLane).unwrap();
    let lane_id = app.document().project().lanes[0].id;
    app.pointer_score(ScoreOp::CreateAndPlacePatternAt { lane_id, step: 0 })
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
    app.pointer_material(MaterialOp::TogglePatternNote { step: 0, midi: 73 })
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
    app.view(crate::Cursor::Score(None, 16 * 16)).unwrap();
    app.view(ViewportOp::ZoomDeckHorizontal {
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
        app.commands()
            .menu()
            .build_radial_ring(crate::RadialTarget::TileLens { tile }),
        app.commands()
            .menu()
            .build_radial_ring(crate::RadialTarget::AddTile),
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
    assert!(!app.playback().takes().is_armed());
    app.pointer_performance(PerformanceOp::ToggleTakeArmed)
        .unwrap();
    assert!(app.playback().takes().is_armed());
    app.pointer_performance(PerformanceOp::ToggleTakeArmed)
        .unwrap();
    assert!(!app.playback().takes().is_armed());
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
    app.author(crate::MaterialEdit::CreateNode {
        name: Some("Spread".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![chord, other],
        },
    })
    .unwrap();
    let id = app.editor().workspace().selection().node().unwrap();
    let original = app.document().project().clone();
    app.pointer_material(MaterialOp::MarqueeSelectPatternNotes {
        start_step: 0,
        end_step: 5,
        min_midi: 60,
        max_midi: 62,
    })
    .unwrap();
    let values = |app: &App| {
        let NodeBody::Notes { events, .. } = &app.document().project().node(id).unwrap().body
        else {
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
    app.begin_drag();
    for gate in [1.0, 0.5, 0.25] {
        app.pointer_drag(DragOp::SetPatternNoteGate {
            step: 5,
            voice: 0,
            gate,
        })
        .unwrap();
    }
    check(&app, [2.0, 0.05, 1.05, 0.3, 0.7]);
    app.pointer_drag(DragOp::SetPatternNoteGate {
        step: 5,
        voice: 0,
        gate: 2.0,
    })
    .unwrap();
    check(&app, [2.0, 1.0, 2.0, 0.3, 0.7]);
    app.end_drag();
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &original);

    app.pointer_drag(DragOp::SetPatternNoteGate {
        step: 0,
        voice: 1,
        gate: 64.0,
    })
    .unwrap();
    check(&app, [2.0, 63.0, 64.0, 0.3, 0.7]);
    app.author(crate::HistoryStep::Undo).unwrap();
    app.pointer_drag(DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 1,
        velocity: 0.5,
    })
    .unwrap();
    check(&app, [2.0, 0.5, 1.5, 0.5, 0.9]);
    app.author(crate::HistoryStep::Undo).unwrap();
    app.pointer_drag(DragOp::SetPatternNoteGate {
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
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
        .unwrap();
    let frame = app.frame_view(&AudioSnapshot::default(), "test");
    let source = frame.focused_lens_source().unwrap();
    for item in [
        HoverItem::GraphNode { col: 0, row: 0 },
        HoverItem::SignalCable(0),
    ] {
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            HoveredContext {
                cursor_pos: [10.0, 30.0],
                tile: Some(frame.focused),
                deck: Some(DeckKind::Graph),
                entity: Some(frame.lens_hover(frame.focused, item).unwrap()),
                param: None,
                radial_target: None,
            },
        ));
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        let before = app.editor().workspace().graph().current().position();
        app.press_key("q").unwrap();
        assert!(app.editor().overlays().radial().is_none());
        app.pointer_lens(source.clone().graph(GraphOp::SelectNode {
            col: 0,
            row: 0,
            open: true,
        }))
        .unwrap();
        assert_eq!(
            app.editor().workspace().graph().mode(),
            GraphMode::Composition
        );
        assert_eq!(
            app.editor().workspace().graph().current().position(),
            before
        );
        app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
            .unwrap();
    }
    let mut changed = app.document().project().clone();
    changed.racks.reverse();
    app.session(crate::SessionOp::Recover {
        checkpoint: app.document().save_path().clone(),
        project: Box::new(changed),
        flags: LiveFlags::default(),
    })
    .unwrap();
    app.observe_pointer(crate::pointer::PointerObservation::Contact(
        HoveredContext {
            cursor_pos: [10.0, 30.0],
            tile: Some(frame.focused),
            deck: Some(DeckKind::Graph),
            entity: frame.lens_hover(frame.focused, HoverItem::GraphNode { col: 0, row: 0 }),
            param: None,
            radial_target: None,
        },
    ));
    app.press_key("q").unwrap();
    assert!(app.editor().overlays().radial().is_none());
    let before = app.document().revision();
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.document().revision(), before);
    assert!(app.document().flags().muted_racks.is_empty());
}
