mod list_tiles;
mod patch_cable;
mod sheet_gestures;

use super::*;
use cadence_app::view::RackTab;
use cadence_app::Action;
use cadence_core::material::Project;
use cadence_core::runtime::AudioSnapshot;
use std::path::PathBuf;

fn find_arrange_view(frame: &FrameView) -> Option<&ArrangeDeckView> {
    find_arrange_view_for_tile(frame, None)
}
fn demo_app() -> App {
    App::new_in_memory(Project::demo(), PathBuf::from("pointer_ctrl_test.json")).unwrap()
}

fn snapshot_frame(app: &App) -> FrameView {
    app.frame_view(&AudioSnapshot::default(), "ready")
}

#[test]
fn pointer_mods_from_winit_and_precision_scale() {
    let none = PointerMods::from_winit(ModifiersState::empty());
    assert!(!none.shift && !none.ctrl && !none.alt && !none.meta);
    assert!((none.precision_scale() - 1.0).abs() < 1e-6);

    let all = PointerMods::from_winit(
        ModifiersState::SHIFT
            | ModifiersState::CONTROL
            | ModifiersState::ALT
            | ModifiersState::SUPER,
    );
    assert!(all.shift && all.ctrl && all.alt && all.meta);
    assert!((all.precision_scale() - FINE_PRECISION_SCALE).abs() < 1e-6);

    assert_eq!(
        PointerCursorKind::EwResize.to_winit_cursor_icon(),
        CursorIcon::EwResize
    );
    assert_eq!(
        PointerCursorKind::Grabbing.to_winit_cursor_icon(),
        CursorIcon::Grabbing
    );
    assert_eq!(
        PointerCursorKind::Crosshair.to_winit_cursor_icon(),
        CursorIcon::Crosshair
    );
    assert_eq!(
        PointerButtonKind::from_winit(MouseButton::Left),
        Some(PointerButtonKind::Left)
    );
    assert_eq!(
        PointerButtonKind::from_winit(MouseButton::Right),
        Some(PointerButtonKind::Right)
    );
    assert_eq!(PointerButtonKind::from_winit(MouseButton::Other(9)), None);
}

#[test]
fn double_click_window_and_distance_thresholds() {
    let mut app = demo_app();
    let frame = snapshot_frame(&app);
    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);

    let (pl_lane, pl_id, pl_start, pl_len) = app
        .project()
        .lanes
        .iter()
        .find_map(|l| {
            l.placements
                .first()
                .map(|p| (l.id, p.id, p.start_step as u32, p.length_steps))
        })
        .expect("demo placement");
    let target = HitTarget::Arrange(ArrangeHit::Placement {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
        length_steps: pl_len,
    });
    let mut hits = HitMap::default();
    hits.push(
        HitLayer::Base,
        HitShape::Rect(Rect::new(100.0, 100.0, 120.0, 32.0)),
        full,
        target,
    );

    let mut ctrl = PointerController::new();
    let t0 = Instant::now();
    let click_at = |ctrl: &mut PointerController, app: &mut App, t: Instant, x: f32, y: f32| {
        ctrl.handle_event_at(
            t,
            PointerEvent::ButtonDown {
                x,
                y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            app,
            &frame,
            &hits,
        );
        ctrl.handle_event_at(
            t,
            PointerEvent::ButtonUp {
                x,
                y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            app,
            &frame,
            &hits,
        )
    };

    // Two clicks separated by > 320 ms stay single-clicks (Arrange remains focused).
    click_at(&mut ctrl, &mut app, t0, 120.0, 112.0);
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));
    click_at(
        &mut ctrl,
        &mut app,
        t0 + DOUBLE_CLICK_MAX_DURATION + Duration::from_millis(5),
        120.0,
        112.0,
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    // Two clicks within 320 ms but > 6.0 px apart do NOT register as a double-click.
    click_at(
        &mut ctrl,
        &mut app,
        t0 + Duration::from_millis(450),
        120.0 + DOUBLE_CLICK_MAX_DIST_PX + 2.0,
        112.0,
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    // Two clicks within 320 ms and <= 6.0 px open the placement into Pattern deck.
    let t_fast = t0 + Duration::from_millis(500);
    click_at(&mut ctrl, &mut app, t_fast, 130.0, 112.0);
    click_at(
        &mut ctrl,
        &mut app,
        t_fast + Duration::from_millis(120),
        133.0,
        114.0,
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
}

#[test]
fn drag_slop_promotion_shift_fine_precision_and_single_undo() {
    let mut app = demo_app();
    app.apply_pointer_op(WorkspaceOp::OpenDeck(DeckKind::Mixer))
        .unwrap();
    let ch = RackRef::Rack(app.project().racks[0].id);
    let gain_addr = ParamRef::Out {
        rack: ch,
        param: OutParam::Gain,
    };
    app.apply_pointer_op(DragOp::SetRackFader {
        rack: ch,
        norm: 0.5,
    })
    .unwrap();
    let start_norm = app.read_param_normalized(gain_addr).unwrap();
    let frame = snapshot_frame(&app);

    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let fader_rect = Rect::new(100.0, 100.0, 28.0, 200.0);
    let mut hits = HitMap::default();
    hits.push(
        HitLayer::Base,
        HitShape::Rect(fader_rect),
        full,
        HitTarget::Mixer(MixerHit::Fader(ch)),
    );

    let mut ctrl = PointerController::new();

    // Hover over fader reports NsResize cursor.
    let hover_res = ctrl.handle_event(
        PointerEvent::Move {
            x: 114.0,
            y: 200.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert_eq!(hover_res.cursor, PointerCursorKind::NsResize);
    assert_eq!(
        hover_res.hovered,
        Some(HitTarget::Mixer(MixerHit::Fader(ch)))
    );

    // Sub-slop movement (< 3.0 px) must NOT promote a drag or mutate fader gain.
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: 114.0,
            y: 200.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: 114.0,
            y: 198.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(!ctrl.is_dragging());
    assert!(!app.pointer_drag_session().is_active());
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: 114.0,
            y: 198.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!((app.read_param_normalized(gain_addr).unwrap() - start_norm).abs() < 1e-4);

    // Full multi-step drag upward by 60 px without Shift -> coalesced single Undo step.
    let drag_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: 114.0,
            from_y: 200.0,
            to_x: 114.0,
            to_y: 140.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 6,
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(drag_res.outcome.changed);
    assert!(!ctrl.is_dragging());
    assert!(!app.pointer_drag_session().is_active());
    let coarse_delta = app.read_param_normalized(gain_addr).unwrap() - start_norm;
    assert!(
        coarse_delta > 0.25,
        "expected +0.30 norm delta, got {coarse_delta}"
    );

    // Single Undo reverts the entire 6-step drag cleanly!
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(gain_addr).unwrap() - start_norm).abs() < 1e-4);

    // Identical 60 px drag WITH Shift held moves exactly `0.1x` (10x fine precision) as far!
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: 114.0,
            from_y: 200.0,
            to_x: 114.0,
            to_y: 140.0,
            button: PointerButtonKind::Left,
            mods: PointerMods {
                shift: true,
                ..PointerMods::default()
            },
            steps: 6,
        },
        &mut app,
        &frame,
        &hits,
    );
    let fine_delta = app.read_param_normalized(gain_addr).unwrap() - start_norm;
    let ratio = fine_delta / coarse_delta;
    assert!(
        (ratio - FINE_PRECISION_SCALE).abs() < 0.03,
        "expected Shift fine-precision ratio ~0.1, got {ratio:.3} (fine={fine_delta:.4}, coarse={coarse_delta:.4})"
    );
}

#[test]
fn magnetic_patchbay_port_snapping_and_overlay_rendering() {
    let mut app = demo_app();
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.open_rack(RackRef::Rack(rack_id)).unwrap();
    app.apply_pointer_op(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(SoundOp::SelectRackTab(RackTab::Patchbay)),
    )
    .unwrap();
    let frame = snapshot_frame(&app);

    let (from_mod, to_mod) = match &find_rack_view(&frame).unwrap().visual {
        RackLensVisualView::Voice(rack) => {
            let src = rack
                .patchbay
                .nodes
                .iter()
                .find(|n| n.has_output && n.kind == ModuleKindTag::Lfo)
                .or_else(|| rack.patchbay.nodes.iter().find(|n| n.has_output))
                .expect("output module")
                .module_id;
            let dst = rack
                .patchbay
                .nodes
                .iter()
                .find(|n| n.module_id != src && !n.incoming_ports.is_empty())
                .expect("input module")
                .module_id;
            (src, dst)
        }
        other => panic!("expected voice rack visual, got {other:?}"),
    };

    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let mut hits = HitMap::default();
    hits.record_frame(&frame, 1.0);
    hits.push(
        HitLayer::Base,
        HitShape::Rect(full),
        full,
        HitTarget::Chrome(ChromeHit::DeckBody {
            tile: frame.focused,
            kind: DeckKind::Rack,
        }),
    );
    hits.push(
        HitLayer::Base,
        HitShape::Circle {
            center: [200.0, 200.0],
            radius: 8.0,
        },
        full,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: from_mod,
            is_output: true,
            port_index: None,
        }),
    );
    hits.push(
        HitLayer::Base,
        HitShape::Circle {
            center: [420.0, 260.0],
            radius: 8.0,
        },
        full,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: to_mod,
            is_output: false,
            port_index: None,
        }),
    );

    let cables_before = match &find_rack_view(&frame).unwrap().visual {
        RackLensVisualView::Voice(r) => r.patchbay.cables.len(),
        _ => 0,
    };

    let mut ctrl = PointerController::new();
    // Start drag from output port and stop OUTSIDE snap radius (> 18 px): must NOT connect.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: 200.0,
            from_y: 200.0,
            to_x: 420.0,
            to_y: 260.0 + MAGNETIC_PORT_SNAP_RADIUS_PX + 10.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 4,
        },
        &mut app,
        &frame,
        &hits,
    );
    let after_miss = snapshot_frame(&app);
    let cables_after_miss = match &find_rack_view(&after_miss).unwrap().visual {
        RackLensVisualView::Voice(r) => r.patchbay.cables.len(),
        _ => 0,
    };
    assert_eq!(cables_after_miss, cables_before);

    // Start drag and move within <= 18 px magnetic radius -> snaps & renders glowing cord.
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: 200.0,
            y: 200.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    let mid_res = ctrl.handle_event(
        PointerEvent::Move {
            x: 420.0 + 10.0,
            y: 260.0 + 10.0, // dist = 14.14 px <= 18.0 px
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(ctrl.is_patching());
    assert_eq!(mid_res.cursor, PointerCursorKind::Grabbing);

    let theme = Theme::cadence_dark();
    let mut dl = DisplayList::new(1200.0, 800.0, 1.0);
    dl.hits = hits.clone();
    ctrl.draw_pointer_overlays(&mut dl, &theme);
    assert_eq!(dl.clip_depth(), 1);
    assert!(
        !dl.base_float.curve_vertices.is_empty(),
        "live cubic Bézier patch cord must emit curve vertices on base_float"
    );
    assert!(
        !dl.base_float.quads.is_empty(),
        "magnetic snap halo & plug dots must emit quads on base_float"
    );

    // Releasing while snapped connects the Rack cable cleanly.
    let up_res = ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: 420.0 + 10.0,
            y: 260.0 + 10.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(!ctrl.is_patching());
    assert!(up_res.outcome.changed);
    let after_hit = snapshot_frame(&app);
    let cables_after_hit = match &find_rack_view(&after_hit).unwrap().visual {
        RackLensVisualView::Voice(r) => r.patchbay.cables.len(),
        _ => 0,
    };
    assert_eq!(cables_after_hit, cables_before + 1);
}

#[test]
fn wheel_zoom_modifier_routing_and_pinch_dispatch() {
    let mut app = demo_app();
    let frame = snapshot_frame(&app);
    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let mut hits = HitMap::default();
    hits.push(
        HitLayer::Base,
        HitShape::Rect(full),
        full,
        HitTarget::Chrome(ChromeHit::DeckBody {
            tile: frame.focused,
            kind: DeckKind::Arrange,
        }),
    );

    let mut ctrl = PointerController::new();
    let h_before = find_arrange_view(&frame).unwrap().zoom;
    let v_before = find_arrange_view(&frame).unwrap().vertical_zoom;

    // Ctrl+Wheel zooms horizontally.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: 400.0,
            y: 300.0,
            delta_x: 0.0,
            delta_y: 2.0,
            mods: PointerMods {
                ctrl: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &frame,
        &hits,
    );
    let after_h = snapshot_frame(&app);
    assert!(find_arrange_view(&after_h).unwrap().zoom > h_before);

    // Alt/Option+Wheel zooms vertically.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: 400.0,
            y: 300.0,
            delta_x: 0.0,
            delta_y: 2.0,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &after_h,
        &hits,
    );
    let after_v = snapshot_frame(&app);
    assert!(find_arrange_view(&after_v).unwrap().vertical_zoom > v_before);

    // Pinch gesture zooms horizontally.
    let h_pre_pinch = find_arrange_view(&after_v).unwrap().zoom;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Pinch {
            x: 400.0,
            y: 300.0,
            delta: 0.35,
            mods: PointerMods::default(),
        },
        &mut app,
        &after_v,
        &hits,
    );
    let after_pinch = snapshot_frame(&app);
    assert!(find_arrange_view(&after_pinch).unwrap().zoom > h_pre_pinch);

    // Plain Wheel pans Arrange `lane_scroll` downward without mutating `selected_lane`.
    let lane_before = find_arrange_view(&after_pinch).unwrap().selected_lane;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: 400.0,
            y: 300.0,
            delta_x: 0.0,
            delta_y: -1.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &after_pinch,
        &hits,
    );
    let after_scroll = snapshot_frame(&app);
    assert_eq!(
        find_arrange_view(&after_scroll).unwrap().selected_lane,
        lane_before
    );
    assert_eq!(
        find_arrange_view(&after_scroll).unwrap().lane_scroll,
        Some(1)
    );
}

#[test]
fn right_click_returns_anchored_radial_without_mutating_toggles() {
    let mut app = demo_app();
    let lane_id = app.project().lanes[0].id;
    assert!(!app.flags().lane_muted(lane_id));
    let frame = snapshot_frame(&app);
    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let mut hits = HitMap::default();
    let mute_target = HitTarget::Arrange(ArrangeHit::LaneMute { lane_id });
    hits.push(
        HitLayer::Base,
        HitShape::Rect(Rect::new(40.0, 120.0, 22.0, 22.0)),
        full,
        mute_target,
    );

    let mut ctrl = PointerController::new();
    let res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::RightClick {
            x: 51.0,
            y: 131.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(
        !app.flags().lane_muted(lane_id),
        "right-click must not toggle mute"
    );
    assert_eq!(
        res.radial,
        Some(RadialRequest {
            target: mute_target,
            anchor_x: 51.0,
            anchor_y: 131.0,
        })
    );
    assert_eq!(ctrl.take_radial_request(), res.radial);
    assert_eq!(ctrl.last_radial_request(), None);
    assert!(app.radial().is_some());
}

#[test]
fn effect_2d_eq_handle_drag_updates_freq_and_gain_atomically() {
    let mut app = demo_app();
    let ch = RackRef::Rack(app.project().racks[0].id);
    app.apply(Action::AddEffect {
        rack: ch,
        kind: "eq".into(),
    })
    .unwrap();
    let eq_id = app.project().racks[0].chain.last().unwrap().id;
    app.open_effect(eq_id).unwrap();
    let frame = snapshot_frame(&app);

    let addr_freq = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::MidFreq,
    };
    let addr_gain = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::Mid,
    };
    let freq_before = app.read_param_normalized(addr_freq).unwrap();
    let gain_before = app.read_param_normalized(addr_gain).unwrap();

    let plot = Rect::new(60.0, 80.0, 480.0, 260.0);
    let mut hits = HitMap::default();
    hits.push(
        HitLayer::Base,
        HitShape::Circle {
            center: [300.0, 220.0],
            radius: 12.0,
        },
        plot,
        HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)),
    );

    let mut ctrl = PointerController::new();
    let res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: 300.0,
            from_y: 220.0,
            to_x: 366.0, // +66 px right -> higher MidFreq
            to_y: 172.0, // +48 px up -> higher Mid gain
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 6,
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(res.outcome.changed);
    assert!(app.read_param_normalized(addr_freq).unwrap() > freq_before + 0.15);
    assert!(app.read_param_normalized(addr_gain).unwrap() > gain_before + 0.15);

    // One Undo reverses both MidFreq and Mid gain atomically.
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(addr_freq).unwrap() - freq_before).abs() < 1e-4);
    assert!((app.read_param_normalized(addr_gain).unwrap() - gain_before).abs() < 1e-4);
}

#[test]
fn patchbay_node_double_click_opens_module_in_panel_tab() {
    let mut app = demo_app();
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.open_rack(RackRef::Rack(rack_id)).unwrap();
    app.apply_pointer_op(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(SoundOp::SelectRackTab(RackTab::Patchbay)),
    )
    .unwrap();
    let frame = snapshot_frame(&app);
    let target_node = match &find_rack_view(&frame).unwrap().visual {
        RackLensVisualView::Voice(r) => r.patchbay.nodes.last().unwrap().clone(),
        other => panic!("expected voice rack, got {other:?}"),
    };

    let dl = build_display_list(&frame, 1440.0, 1080.0, 1.0, &Theme::cadence_dark());
    let [x, y] = dl
        .hits()
        .find_target(HitTarget::Rack(RackHit::PatchbayNode {
            col: target_node.col,
            row: target_node.row,
            module_id: target_node.module_id,
        }))
        .unwrap()
        .bounds
        .center();

    let mut ctrl = PointerController::new();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::DoubleClick {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    let after = snapshot_frame(&app);
    let RackLensVisualView::Voice(rack) = &find_rack_view(&after).unwrap().visual else {
        panic!("expected voice rack");
    };
    assert_eq!(rack.active_tab, RackTab::Panel);
    assert!(rack
        .modules
        .iter()
        .any(|m| m.active && m.module_id == Some(target_node.module_id)));
}

#[test]
fn arrange_placement_move_and_resize_coalesce_into_single_undo_steps() {
    for (px_per_step, move_steps, resize_steps) in [(10.0_f32, 8, 4), (0.5, 1, 1)] {
        exercise_score_drag(px_per_step, move_steps, resize_steps);
    }
}

fn exercise_score_drag(px_per_step: f32, move_steps: u32, resize_steps: u32) {
    let mut app = demo_app();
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
        .expect("demo placement");
    let frame = snapshot_frame(&app);
    let arrange = find_arrange_view(&frame).unwrap();
    let timeline_w = arrange.page_steps as f32 * px_per_step;
    let full = Rect::new(0.0, 0.0, timeline_w + 320.0, 600.0);

    let mut hits = HitMap::default();
    hits.push(
        HitLayer::Base,
        HitShape::Rect(full),
        full,
        HitTarget::Chrome(ChromeHit::DeckBody {
            tile: frame.focused,
            kind: DeckKind::Arrange,
        }),
    );
    hits.push(
        HitLayer::Base,
        HitShape::Rect(Rect::new(50.0, 60.0, timeline_w, 300.0)),
        full,
        HitTarget::Arrange(ArrangeHit::TimelineBody),
    );
    hits.push(
        HitLayer::Base,
        HitShape::Rect(Rect::new(
            100.0,
            100.0,
            (pl_len as f32 * px_per_step).max(48.0),
            32.0,
        )),
        full,
        HitTarget::Arrange(ArrangeHit::Placement {
            lane_id: pl_lane,
            placement_id: pl_id,
            start_step: pl_start,
            length_steps: pl_len,
        }),
    );
    hits.push(
        HitLayer::Base,
        HitShape::Rect(Rect::new(
            100.0 + (pl_len as f32 * px_per_step).max(48.0) - 8.0,
            100.0,
            8.0,
            32.0,
        )),
        full,
        HitTarget::Arrange(ArrangeHit::PlacementResizeRight {
            lane_id: pl_lane,
            placement_id: pl_id,
            start_step: pl_start,
            length_steps: pl_len,
        }),
    );

    let find_placement = |app: &App, id: u64| -> (i32, u32) {
        app.project()
            .lanes
            .iter()
            .find_map(|l| {
                l.placements
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| (p.start_step, p.length_steps))
            })
            .expect("placement present")
    };

    let mut ctrl = PointerController::new();
    let move_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: 120.0,
            from_y: 116.0,
            to_x: 120.0 + move_steps as f32 * px_per_step,
            to_y: 116.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 8,
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(move_res.outcome.changed);
    assert_eq!(
        find_placement(&app, pl_id).0,
        (pl_start + move_steps) as i32
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(find_placement(&app, pl_id).0, pl_start as i32);

    let edge_x = 100.0 + (pl_len as f32 * px_per_step).max(48.0) - 4.0;
    let resize_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: edge_x,
            from_y: 116.0,
            to_x: edge_x + resize_steps as f32 * px_per_step,
            to_y: 116.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 4,
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(resize_res.outcome.changed);
    assert_eq!(find_placement(&app, pl_id).1, pl_len + resize_steps);
    app.apply(Action::Undo).unwrap();
    assert_eq!(find_placement(&app, pl_id).1, pl_len);
}

#[test]
fn control_row_and_macro_dial_scrub_and_hover_overlay_balance() {
    let mut app = demo_app();
    app.apply_pointer_op(WorkspaceOp::OpenDeck(DeckKind::Macros))
        .unwrap();
    let frame = snapshot_frame(&app);
    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let mut hits = HitMap::default();
    let dial_rect = Rect::new(60.0, 100.0, 96.0, 96.0);
    hits.push(
        HitLayer::Base,
        HitShape::Rect(dial_rect),
        full,
        HitTarget::Macros(MacroHit::Dial(0)),
    );
    let macro_addr = ParamRef::Macro { index: 0 };
    let macro_before = app.read_param_normalized(macro_addr).unwrap_or(0.0);

    let mut ctrl = PointerController::new();
    let hover = ctrl.handle_event(
        PointerEvent::Move {
            x: 108.0,
            y: 148.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(hover.redraw);
    assert_eq!(hover.cursor, PointerCursorKind::NsResize);

    // Hover halo renders cleanly onto base_float without leaking clips.
    let theme = Theme::cadence_dark();
    let mut dl = DisplayList::new(1200.0, 800.0, 1.0);
    ctrl.draw_pointer_overlays(&mut dl, &theme);
    assert_eq!(dl.clip_depth(), 1);
    assert!(!dl.base_float.quads.is_empty());

    // Drag macro dial upward by 90 px -> increases M1 cleanly.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: 108.0,
            from_y: 148.0,
            to_x: 108.0,
            to_y: 58.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 5,
        },
        &mut app,
        &frame,
        &hits,
    );
    let macro_after = app.read_param_normalized(macro_addr).unwrap();
    assert!(
        macro_after > macro_before + 0.35 || (macro_before > 0.65 && macro_after >= 0.99),
        "expected M1 dial drag to move value upward (before={macro_before}, after={macro_after})"
    );

    // Overlay-layer hover halo renders on Overlay layer cleanly without calling begin_base_float.
    let mut ov_hits = HitMap::default();
    ov_hits.push(
        HitLayer::Overlay,
        HitShape::Rect(Rect::new(200.0, 200.0, 300.0, 26.0)),
        full,
        HitTarget::Overlay(OverlayHit::Row(0)),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: 240.0,
            y: 212.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &ov_hits,
    );
    let mut ov_dl = DisplayList::new(1200.0, 800.0, 1.0);
    ov_dl.begin_overlay();
    ctrl.draw_pointer_overlays(&mut ov_dl, &theme);
    assert_eq!(ov_dl.clip_depth(), 1);
    assert!(!ov_dl.overlay.quads.is_empty());

    // `Leave` clears hover state and requests redraw.
    let leave_res = ctrl.handle_event(PointerEvent::Leave, &mut app, &frame, &ov_hits);
    assert!(leave_res.redraw);
    assert_eq!(ctrl.hovered(), None);
    assert_eq!(ctrl.cursor_pos(), None);
}

#[test]
fn chrome_click_and_overlay_backdrop_dismiss_and_non_finite_rect_guard() {
    assert!(Rect::new(f32::NAN, 0.0, 20.0, 20.0).is_empty());
    assert!(Rect::new(0.0, 0.0, f32::INFINITY, 20.0).is_empty());

    let mut app = demo_app();
    assert!(!app.playing());
    let frame = snapshot_frame(&app);
    let full = Rect::new(0.0, 0.0, 1200.0, 800.0);
    let mut hits = HitMap::default();
    hits.push(
        HitLayer::Base,
        HitShape::Rect(Rect::new(10.0, 6.0, 48.0, 22.0)),
        full,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );

    let mut ctrl = PointerController::new();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: 24.0,
            y: 16.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        &hits,
    );
    assert!(app.playing());

    // Open Help overlay and dismiss by clicking Backdrop.
    app.open_help_view(None, 0);
    let help_frame = snapshot_frame(&app);
    assert!(help_frame.overlay.is_some());
    let help = build_display_list(&help_frame, full.w, full.h, 1.0, &Theme::cadence_dark());
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: 12.0,
            y: 12.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &help_frame,
        help.hits(),
    );
    assert!(snapshot_frame(&app).overlay.is_none());
}

#[test]
fn dispatch_pointer_gesture_on_frame_exercises_live_display_list_hits() {
    let mut app = demo_app();
    assert!(!app.playing());
    let frame = snapshot_frame(&app);
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let play_entry = dl
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::PlayToggle))
        .expect("chrome emits PlayToggle hit target");
    let [px, py] = play_entry.shape.anchor_point();

    let mut ctrl = PointerController::new();
    let res = dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::Click {
            x: px,
            y: py,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        1440.0,
        900.0,
        1.0,
    );
    assert!(app.playing());
    assert!(res.redraw);
    assert_eq!(res.hovered, Some(HitTarget::Chrome(ChromeHit::PlayToggle)));
}

#[test]
fn non_destructive_radial_petal_click_piano_roll_zoom_hit_shift_wheel_and_hover_layer_sync() {
    let mut app = demo_app();
    let ch = app.selected_rack();
    let gain_addr = ParamRef::Out {
        rack: ch,
        param: OutParam::Gain,
    };
    let initial_gain = app.read_param_normalized(gain_addr).unwrap();

    // 1. Single Left-Click on a Sculpt RadialHit::Petal focuses petal without jumping value.
    app.apply_pointer_op(OverlayOp::OpenRadial {
        target: RadialTarget::MixerRack { rack: ch },
        anchor_x: 420.0,
        anchor_y: 360.0,
    })
    .unwrap();
    let frame = snapshot_frame(&app);
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let petal0 = dl
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Petal(0)))
        .expect("RadialHit::Petal(0) hit target");
    let mut ctrl = PointerController::new();
    dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::Click {
            x: petal0.bounds.x + petal0.bounds.w * 0.92,
            y: petal0.bounds.y + petal0.bounds.h * 0.5,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        1440.0,
        900.0,
        1.0,
    );
    assert!(
        (app.read_param_normalized(gain_addr).unwrap() - initial_gain).abs() < 1e-5,
        "single Left-Click on a Sculpt petal must select petal without jumping parameter value"
    );

    // 2. Pinch & Ctrl+Wheel are blocked while an overlay is open, and closing the overlay never renders stale Overlay hover halo on Base.
    let zoom_before = app.score_viewport().zoom;
    ctrl.handle_event(
        PointerEvent::Pinch {
            x: 400.0,
            y: 300.0,
            delta: 0.4,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert!((app.score_viewport().zoom - zoom_before).abs() < 1e-6);

    app.press_keys(["Esc"]).unwrap();
    let base_frame = snapshot_frame(&app);
    let mut base_dl = build_display_list(&base_frame, 1440.0, 900.0, 1.0, &theme);
    ctrl.sync_hover(base_dl.hits());
    ctrl.draw_pointer_overlays(&mut base_dl, &theme);
    assert!(
        !matches!(ctrl.hovered(), Some((HitTarget::Radial(_), _))),
        "sync_hover after Esc must clear stale Radial hover target"
    );

    // 3. Right-click on non-radial ChromeHit::PlayToggle returns radial: None.
    let play_hit = base_dl
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::PlayToggle))
        .unwrap();
    let [px, py] = play_hit.shape.anchor_point();
    let right_res = ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: px,
            y: py,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &base_frame,
        base_dl.hits(),
    );
    assert!(right_res.radial.is_none());

    // 4. `Shift+Wheel` remaps 1D vertical wheel delta_y into horizontal Arrange scroll.
    app.zoom_deck_horizontal(
        cadence_app::layout::DeckKind::Arrange,
        2.0 / app.score_viewport().zoom,
    );
    let base_frame = snapshot_frame(&app);
    let base_dl = build_display_list(&base_frame, 1280.0, 800.0, 1.0, &theme);
    let arrange_hit = base_dl
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
        .or_else(|| {
            base_dl
                .hits()
                .find_target(HitTarget::Arrange(ArrangeHit::Ruler))
        })
        .unwrap();
    let [ax, ay] = arrange_hit.shape.anchor_point();
    let step0 = app.arrange_ui().step;
    ctrl.handle_event(
        PointerEvent::Wheel {
            x: ax,
            y: ay,
            delta_x: 0.0,
            delta_y: -2.0,
            mods: PointerMods {
                shift: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &base_frame,
        base_dl.hits(),
    );
    assert_eq!(
        app.arrange_ui().step,
        step0,
        "Shift+Wheel horizontal scroll must preserve arrange cursor"
    );
    assert!(
        app.score_viewport().viewport_start_step > 0,
        "Shift+Wheel horizontal scroll must pan Arrange viewport_start_step"
    );

    // 5. PianoRollPitchLayout matches zoomed & scrolled row geometry for pattern_midi_at_y.
    let grid = Rect::new(100.0, 200.0, 400.0, 100.0);
    let layout = crate::decks::pattern::PianoRollPitchLayout::new((48, 72), grid, 2.0, Some(60), 2);
    let target_midi = 58;
    let row_center_y = layout.y_for_midi(target_midi) + layout.row_h * 0.5;
    assert_eq!(layout.midi_at_y(row_center_y), target_midi);
}

#[test]
fn marking_menu_ray_flick_sculpt_park_subring_chain_and_sibling_reanchor() {
    let mut app = demo_app();
    app.apply_pointer_op(WorkspaceOp::OpenDeck(DeckKind::Mixer))
        .unwrap();
    let ch0 = RackRef::Rack(app.project().racks[0].id);
    let ch_sibling = RackRef::Master;
    let gain0_addr = ParamRef::Out {
        rack: ch0,
        param: OutParam::Gain,
    };
    let gain0_before = app.read_param_normalized(gain0_addr).unwrap();

    let frame = snapshot_frame(&app);
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let strip0 = dl
        .hits()
        .find_target(HitTarget::Mixer(MixerHit::Strip(ch0)))
        .expect("MixerHit::Strip(ch0)");
    let strip_sib = dl
        .hits()
        .find_target(HitTarget::Mixer(MixerHit::Strip(ch_sibling)))
        .expect("MixerHit::Strip(Master)");
    let [s0x, s0y] = strip0.shape.anchor_point();
    let [s1x, s1y] = strip_sib.shape.anchor_point();

    let mut ctrl = PointerController::new();
    let t0 = Instant::now();

    // 1. `0ms` Right-Down opens Radial immediately; sliding ray >= 18px upward to petal 0 (Fader Sculpt)
    // aims at the petal without mutating value, and releasing parks the pie open for deliberate Left-Drag!
    ctrl.handle_event_at(
        t0,
        PointerEvent::ButtonDown {
            x: s0x,
            y: s0y,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert!(app.radial().is_some());
    let rad_frame = snapshot_frame(&app);
    let rad_dl = build_display_list(&rad_frame, 1440.0, 900.0, 1.0, &theme);

    // Slide straight up by 48px into sector 0 (Fader Sculpt petal): dwell-free aiming never mutates value!
    ctrl.handle_event_at(
        t0 + Duration::from_millis(10),
        PointerEvent::Move {
            x: s0x,
            y: s0y - 48.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &rad_frame,
        rad_dl.hits(),
    );
    // Horizontal cursor sweep while still holding Right-Button strictly aims — never scrubs gain!
    ctrl.handle_event_at(
        t0 + Duration::from_millis(200),
        PointerEvent::Move {
            x: s0x + 8.0,
            y: s0y - 48.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &rad_frame,
        rad_dl.hits(),
    );
    assert!(
        (app.read_param_normalized(gain0_addr).unwrap() - gain0_before).abs() < 1e-6,
        "hovering or sweeping a Sculpt petal while holding Right-Button must never mutate gain"
    );
    // Releasing Right-Button while aimed at a Sculpt petal parks the pie open without mutating value!
    ctrl.handle_event_at(
        t0 + Duration::from_millis(220),
        PointerEvent::ButtonUp {
            x: s0x + 8.0,
            y: s0y - 48.0,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &rad_frame,
        rad_dl.hits(),
    );
    assert!(
        app.radial().is_some(),
        "releasing Right-Button on a Sculpt petal must park the pie open"
    );
    assert!(
        (app.read_param_normalized(gain0_addr).unwrap() - gain0_before).abs() < 1e-6,
        "releasing Right-Button on a Sculpt petal must leave gain untouched"
    );

    // Explicit Left-Press + horizontal Drag on the parked Sculpt petal scrubs Fader gain smoothly!
    let parked_frame = snapshot_frame(&app);
    let parked_dl = build_display_list(&parked_frame, 1440.0, 900.0, 1.0, &theme);
    let petal0 = parked_dl
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Petal(0)))
        .expect("parked Sculpt petal 0 hit");
    let [p0x, p0y] = petal0.bounds.center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: p0x,
            from_y: p0y,
            to_x: p0x + 72.0,
            to_y: p0y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 6,
        },
        &mut app,
        &parked_frame,
        parked_dl.hits(),
    );
    assert!(
        app.read_param_normalized(gain0_addr).unwrap() > gain0_before + 0.15,
        "explicit Left-Drag on parked Sculpt petal must scrub Fader gain"
    );
    // Single Undo reverts the entire Left-Drag scrub!
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(gain0_addr).unwrap() - gain0_before).abs() < 1e-4);

    // 2. While the radial is open on ch0, single Left-Click on uncovered sibling strip ch1
    // re-anchors the open radial directly to ch1 without requiring Esc first!
    let open_frame = snapshot_frame(&app);
    let open_dl = build_display_list(&open_frame, 1440.0, 900.0, 1.0, &theme);
    let reanchor_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: s1x,
            y: s1y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &open_frame,
        open_dl.hits(),
    );
    assert!(
        app.radial().is_some(),
        "radial must remain open and re-anchor to sibling strip"
    );
    assert_eq!(app.selected_rack(), ch_sibling);
    assert!(reanchor_res.radial.is_some());

    // 3. Single Left-Click on non-sibling empty Chrome (top bar) closes the radial cleanly.
    let ch1_frame = snapshot_frame(&app);
    let ch1_dl = build_display_list(&ch1_frame, 1440.0, 900.0, 1.0, &theme);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: 8.0,
            y: 8.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &ch1_frame,
        ch1_dl.hits(),
    );
    assert!(
        app.radial().is_none(),
        "clicking empty chrome backdrop must close radial"
    );
}

#[test]
fn middle_click_plays_from_exactly_where_the_pointer_is() {
    use cadence_app::ArrangeView;
    let mut app = demo_app();
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();
    let mut click = |app: &mut App, name: &str, target: &dyn Fn(HitTarget) -> bool, across: f32| {
        app.apply(Action::Play { playing: false }).unwrap();
        let frame = snapshot_frame(app);
        let theme = Theme::from_id(frame.chrome.theme);
        let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
        let hits = dl.hits();
        // The spot has to be the topmost thing there, as it is for a person.
        let [x, y] = hits
            .entries()
            .iter()
            .filter(|entry| target(entry.target))
            .flat_map(|entry| {
                let area = entry.bounds;
                (1..40).map(move |row| {
                    let down = row as f32 / 40.0;
                    [area.x + area.w * across, area.y + area.h * down]
                })
            })
            .find(|&[x, y]| hits.hit_test(x, y).is_some_and(|top| target(top.target)))
            .unwrap_or_else(|| panic!("nowhere to click for {name}"));
        let tile = app.layout().find_kind(DeckKind::Arrange);
        let expected = find_arrange_view_for_tile(&frame, tile).and_then(|score| {
            let ruler = hits
                .entries()
                .iter()
                .find(|entry| entry.target == HitTarget::Arrange(ArrangeHit::Ruler))?;
            Some(arrange_step_at_x(ruler.bounds, x, score))
        });
        let mods = PointerMods::default();
        let button = PointerButtonKind::Middle;
        ctrl.handle_event(PointerEvent::Move { x, y, mods }, app, &frame, hits);
        for event in [
            PointerEvent::ButtonDown { x, y, button, mods },
            PointerEvent::ButtonUp { x, y, button, mods },
        ] {
            ctrl.handle_event(event, app, &frame, hits);
        }
        assert!(app.radial().is_none());
        (app.playing(), app.song_step_heard(), expected)
    };

    app.open_deck(DeckKind::Arrange).unwrap();
    type Spot = fn(ArrangeHit) -> bool;
    let on_score = |hit, spot: Spot| matches!(hit, HitTarget::Arrange(on) if spot(on));
    let along_the_song: [(&str, ArrangeView, Spot); 5] = [
        ("placement", ArrangeView::Placements, |on| {
            matches!(on, ArrangeHit::Placement { .. })
        }),
        ("open timeline", ArrangeView::Placements, |on| {
            on == ArrangeHit::TimelineBody
        }),
        ("ruler", ArrangeView::Placements, |on| {
            on == ArrangeHit::Ruler
        }),
        ("section", ArrangeView::Placements, |on| {
            matches!(on, ArrangeHit::SectionBand { .. })
        }),
        ("overview lane", ArrangeView::Overview, |on| {
            matches!(on, ArrangeHit::LaneTimelineRow { .. })
        }),
    ];
    let chosen_section = |app: &App| match app.score_viewport().inline_focus {
        cadence_app::layout::ScoreInlineFocus::Section(section) => Some(section),
        _ => None,
    };
    for (name, view, spot) in along_the_song {
        app.apply(Action::SetArrangeView { view }).unwrap();
        let mut steps = Vec::new();
        for across in [0.3, 0.7] {
            let target = |hit| on_score(hit, spot);
            let (playing, step, expected) = click(&mut app, name, &target, across);
            assert!(playing, "{name}");
            assert_eq!(Some(step), expected.map(u64::from), "{name} at {across}");
            let section = app.project().instance_at(step).map(|(_, section)| section);
            let section = section.filter(|_| name == "section").map(|s| s.id);
            assert_eq!(chosen_section(&app), section, "{name} at {across}");
            steps.push(step);
        }
        assert!(steps[0] < steps[1], "{name} ignored the pointer: {steps:?}");
    }

    let cards: Vec<(u64, u64)> = {
        let project = app.project();
        let mut first_visits: Vec<_> = project.placed_sections().collect();
        first_visits.sort_by_key(|(visit, _)| visit.start_step);
        let mut seen = std::collections::BTreeSet::new();
        first_visits.retain(|(_, section)| seen.insert(section.id));
        let starts = first_visits.iter();
        starts
            .map(|(visit, section)| (section.id, u64::from(visit.start_step)))
            .collect()
    };
    assert!(cards.len() > 1);
    for (section, start) in cards {
        let card = |hit| {
            matches!(hit, HitTarget::Arrange(ArrangeHit::FormSectionCard { section_id, .. })
                if section_id == section)
        };
        let (playing, step, _) = click(&mut app, "section card", &card, 0.5);
        assert_eq!((playing, step), (true, start));
        assert_eq!(chosen_section(&app), Some(section));
    }

    let lane_name = |hit| matches!(hit, HitTarget::Arrange(ArrangeHit::LaneHeader { .. }));
    let (playing, ..) = click(&mut app, "lane name", &lane_name, 0.5);
    assert!(!playing, "a lane's name is no place in the song");

    let start = app.project().bar_map().bar_start(3);
    app.apply(Action::CueBar { bar: 2 }).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Advance { steps: 40 }).unwrap();
    app.apply(Action::Play { playing: false }).unwrap();
    app.apply(Action::SetTakeArmed { armed: false }).unwrap();
    app.open_deck(DeckKind::Take).unwrap();
    let second_bar = |hit| hit == HitTarget::Take(TakeHit::BarCard(1));
    let (playing, step, _) = click(&mut app, "take bar", &second_bar, 0.5);
    assert_eq!((playing, step), (true, start));
    assert_eq!(
        chosen_section(&app),
        None,
        "no section is under the pointer"
    );

    app.open_deck(DeckKind::Orbit).unwrap();
    let start_of = |hit| match hit {
        HitTarget::Orbit(OrbitHit::PartPill { start_step, .. }) => Some(u64::from(start_step)),
        _ => None,
    };
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &Theme::cadence_dark());
    let mut starts: Vec<u64> = dl
        .hits()
        .entries()
        .iter()
        .filter_map(|entry| start_of(entry.target))
        .collect();
    starts.dedup();
    assert!(!starts.is_empty());
    for start in starts {
        let part = |hit| start_of(hit) == Some(start);
        let (playing, step, _) = click(&mut app, "Orbit part", &part, 0.5);
        assert_eq!((playing, step), (true, start));
    }
}

#[test]
fn middle_click_toggles_phrase_bloom_or_plays_from_the_pointer_and_middle_drag_pans() {
    let mut app = demo_app();
    let frame = snapshot_frame(&app);
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let timeline = dl
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
        .expect("Arrange TimelineBody hit");
    let [tx, ty] = timeline.bounds.center();

    let mut ctrl = PointerController::new();
    assert_eq!(app.mode_name(), "STUDIO");

    // 1. A still Middle-Click (< 4px jitter) on the Score plays from there.
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: tx,
            y: ty,
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: tx + 2.5,
            y: ty + 1.5,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: tx + 2.5,
            y: ty + 1.5,
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert!(app.radial().is_none());
    assert!(app.playing());
    app.apply(Action::Play { playing: false }).unwrap();
    assert_eq!(app.mode_name(), "STUDIO");

    // 2. Stationary Middle-Click on editable Pattern Notes toggles `Phrase Bloom` (`COMPOSE`) ON and OFF.
    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, cadence_core::material::NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    let pat_frame = snapshot_frame(&app);
    let pat_dl = build_display_list(&pat_frame, 1440.0, 900.0, 1.0, &theme);
    let roll = pat_dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .expect("Pattern PianoRollBody hit");
    let [rx, ry] = roll.bounds.center();
    dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::Click {
            x: rx,
            y: ry,
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &pat_frame,
        1440.0,
        900.0,
        1.0,
    );
    assert_eq!(app.mode_name(), "COMPOSE");
    let compose_frame = snapshot_frame(&app);
    dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::Click {
            x: rx,
            y: ry,
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &compose_frame,
        1440.0,
        900.0,
        1.0,
    );
    assert_eq!(app.mode_name(), "STUDIO");

    // 3. Middle-Drag (>= 4px) on Arrange grab-pans the canvas with `PointerCursorKind::Grabbing`!
    app.open_deck(DeckKind::Arrange).unwrap();
    app.zoom_deck_horizontal(
        cadence_app::layout::DeckKind::Arrange,
        2.0 / app.score_viewport().zoom,
    );
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let [tx2, ty2] = dl
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
        .expect("Arrange TimelineBody hit after split")
        .bounds
        .center();
    let step_before = app.arrange_ui().step;
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: tx2,
            y: ty2,
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    let pan_move = ctrl.handle_event(
        PointerEvent::Move {
            x: tx2 - 96.0,
            y: ty2,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(pan_move.cursor, PointerCursorKind::Grabbing);
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: tx2 - 96.0,
            y: ty2,
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(
        app.mode_name(),
        "STUDIO",
        "Middle-Drag >= 4px must pan without opening any modal"
    );
    assert_eq!(
        app.arrange_ui().step,
        step_before,
        "grab-panning must preserve arrange selection cursor"
    );
    assert!(
        app.score_viewport().viewport_start_step > 0,
        "grab-panning left must advance Arrange viewport_start_step"
    );

    // 4. `ThreeFingerTapTracker` fires strictly on clean 3-finger taps and rejects 2/4-finger, swipe, slow, and cancelled gestures.
    let t0 = Instant::now();
    let mut tracker = ThreeFingerTapTracker::new();
    let f3_down = [(1, [0.30, 0.50]), (2, [0.50, 0.52]), (3, [0.70, 0.49])];
    let f3_slight = [(1, [0.31, 0.51]), (2, [0.51, 0.52]), (3, [0.70, 0.50])];
    assert!(!tracker.update(t0, &f3_down, false));
    assert!(!tracker.update(t0 + Duration::from_millis(60), &f3_slight, false));
    assert!(tracker.update(t0 + Duration::from_millis(120), &[], false));

    // 2-finger tap must NOT fire.
    assert!(!tracker.update(t0, &[(1, [0.4, 0.5]), (2, [0.6, 0.5])], false));
    assert!(!tracker.update(t0 + Duration::from_millis(80), &[], false));

    // 4-finger desktop gesture must NOT fire even if 1 finger lifts early.
    assert!(!tracker.update(
        t0,
        &[
            (1, [0.2, 0.5]),
            (2, [0.4, 0.5]),
            (3, [0.6, 0.5]),
            (4, [0.8, 0.5])
        ],
        false,
    ));
    assert!(!tracker.update(t0 + Duration::from_millis(40), &f3_down, false));
    assert!(!tracker.update(t0 + Duration::from_millis(90), &[], false));

    // 3-finger swipe (> 0.055 normalized drift) must NOT fire.
    assert!(!tracker.update(t0, &f3_down, false));
    assert!(!tracker.update(
        t0 + Duration::from_millis(70),
        &[(1, [0.42, 0.50]), (2, [0.62, 0.52]), (3, [0.82, 0.49])],
        false,
    ));
    assert!(!tracker.update(t0 + Duration::from_millis(110), &[], false));

    // 3-finger hold (> 320 ms) must NOT fire.
    assert!(!tracker.update(t0, &f3_down, false));
    assert!(!tracker.update(t0 + Duration::from_millis(380), &[], false));
}

#[test]
fn key_hold_cursor_pie_flick_tap_park_alt_reset_alt_duplicate_and_conductor_orbit_phase() {
    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // 1. `G` Key-Hold + Mouse-Flick (`>= 18px` straight up to petal 0 = Arrange, or sector for Mixer)
    //    fires action & closes pie in 0 clicks; quick tap (`< 18px`) parks pie open!
    let frame0 = snapshot_frame(&app);
    let dl0 = build_display_list(&frame0, 1440.0, 900.0, 1.0, &theme);
    ctrl.handle_event(
        PointerEvent::Move {
            x: 500.0,
            y: 420.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame0,
        dl0.hits(),
    );
    ctrl.begin_key_pie(
        app.workspace_pie_for_key('g').unwrap(),
        &mut app,
        &frame0,
        dl0.hits(),
        [720.0, 450.0],
    );
    assert_eq!(ctrl.active_pie_key(), Some('g'));
    assert!(app.radial().is_some());

    // Quick tap (< 18px) parks the Go Pie open.
    let pie_frame = snapshot_frame(&app);
    ctrl.finish_key_pie('g', &mut app, &pie_frame);
    assert_eq!(ctrl.active_pie_key(), None);
    assert!(
        app.radial().is_some(),
        "quick tap < 18px must park Cursor Pie open"
    );
    app.press_keys(["Esc"]).unwrap();
    assert!(app.radial().is_none());

    // Hold `G`, flick >= 18px straight up (sector 0 = Arrange / first petal), and release `G` -> fires & closes!
    app.open_deck(DeckKind::Mixer).unwrap();
    let mix_frame = snapshot_frame(&app);
    let mix_dl = build_display_list(&mix_frame, 1440.0, 900.0, 1.0, &theme);
    ctrl.begin_key_pie(
        app.workspace_pie_for_key('g').unwrap(),
        &mut app,
        &mix_frame,
        mix_dl.hits(),
        [720.0, 450.0],
    );
    let go_frame = snapshot_frame(&app);
    let go_dl = build_display_list(&go_frame, 1440.0, 900.0, 1.0, &theme);
    ctrl.handle_event(
        PointerEvent::Move {
            x: 500.0,
            y: 360.0, // 60px straight up -> sector 0 (Arrange)
            mods: PointerMods::default(),
        },
        &mut app,
        &go_frame,
        go_dl.hits(),
    );
    ctrl.finish_key_pie('g', &mut app, &go_frame);
    assert!(
        app.radial().is_none(),
        "key-hold flick >= 18px + release must close pie in 0 clicks"
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    // 2. Hover-first `HoveredContext` + `Alt+Left-Click` reset on Mixer Fader.
    app.open_deck(DeckKind::Mixer).unwrap();
    let ch0 = RackRef::Rack(app.project().racks[0].id);
    let gain_addr = ParamRef::Out {
        rack: ch0,
        param: OutParam::Gain,
    };
    app.apply_pointer_op(DragOp::SetRackFader {
        rack: ch0,
        norm: 0.25,
    })
    .unwrap();
    assert!((app.read_param_native(gain_addr).unwrap() - 1.0).abs() > 0.1);
    let mf = snapshot_frame(&app);
    let mdl = build_display_list(&mf, 1440.0, 900.0, 1.0, &theme);
    let fader_hit = mdl
        .hits()
        .find_target(HitTarget::Mixer(MixerHit::Fader(ch0)))
        .expect("MixerHit::Fader");
    let [fx, fy] = fader_hit.bounds.center();
    dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::Click {
            x: fx,
            y: fy,
            button: PointerButtonKind::Left,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &mf,
        1440.0,
        900.0,
        1.0,
    );
    assert!(
        (app.read_param_native(gain_addr).unwrap() - 1.0).abs() < 1e-4,
        "Alt+Left-Click on fader must reset channel gain to 0.0 dB unity"
    );
    assert_eq!(app.hovered_context().and_then(|h| h.param), Some(gain_addr));

    // 3. Standalone `Orbit` Lens phase handle circular angular drag rotates `offset_steps` and `Alt+Click` resets to 0.
    let placement_id = app.project().lanes[0].placements[0].id;
    app.open_placement(placement_id).unwrap();
    app.apply_pointer_op(ScoreOp::OpenOrbitLens { instance_id: None })
        .unwrap();
    let of = snapshot_frame(&app);
    let odl = build_display_list(&of, 1440.0, 900.0, 1.0, &theme);
    let phase_hit = odl
        .hits()
        .entries()
        .iter()
        .find(|e| {
            matches!(
                e.target,
                HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id: pid, .. }) if pid == placement_id
            )
        })
        .copied()
        .expect("Orbit PhaseHandle for focused placement");
    let HitTarget::Orbit(OrbitHit::PhaseHandle {
        center_x_bits,
        center_y_bits,
        ..
    }) = phase_hit.target
    else {
        unreachable!();
    };
    let cx = f32::from_bits(center_x_bits);
    let cy = f32::from_bits(center_y_bits);
    let [hx, hy] = phase_hit.bounds.center();

    // Drag handle to 3 o'clock (`cx + 60, cy` -> +25% cycle rotation).
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: hx,
            from_y: hy,
            to_x: cx + 60.0,
            to_y: cy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 4,
        },
        &mut app,
        &of,
        odl.hits(),
    );
    let rotated_offset = app.project().lanes[0].placements[0].offset_steps;
    assert!(
        rotated_offset > 0,
        "dragging Orbit PhaseHandle to 3 o'clock must rotate offset_steps > 0, got {rotated_offset}"
    );

    // `Alt+Click` on the rotated PhaseHandle resets `offset_steps` back to 0!
    let of2 = snapshot_frame(&app);
    let odl2 = build_display_list(&of2, 1440.0, 900.0, 1.0, &theme);
    let phase_hit2 = odl2
        .hits()
        .entries()
        .iter()
        .find(|e| {
            matches!(
                e.target,
                HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id: pid, .. }) if pid == placement_id
            )
        })
        .copied()
        .unwrap();
    let [hx2, hy2] = phase_hit2.bounds.center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: hx2,
            y: hy2,
            button: PointerButtonKind::Left,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &of2,
        odl2.hits(),
    );
    assert_eq!(app.project().lanes[0].placements[0].offset_steps, 0);
}

#[test]
fn bank_material_click_and_double_click_never_jump_scroll_and_preview_then_open_pattern() {
    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    assert!(app.project().nodes.len() >= 9);
    let initial_node = app.project().nodes[0].id;
    app.apply(Action::SelectNode { node: initial_node })
        .unwrap();
    let material = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: material,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Bank),
    })
    .unwrap();
    app.press_keys(["1"]).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    let f0 = snapshot_frame(&app);
    let dl0 = build_display_list(&f0, 1440.0, 900.0, 1.0, &theme);
    let mat_rows_before: Vec<(usize, Rect)> = dl0
        .hits()
        .entries()
        .iter()
        .filter_map(|e| match e.target {
            HitTarget::Bank(BankHit::MaterialRow(idx)) => Some((idx, e.bounds)),
            _ => None,
        })
        .collect();
    assert!(
        mat_rows_before.len() >= 4,
        "expected >= 4 visible BankHit::MaterialRow targets, got {:?}",
        mat_rows_before
    );
    // Pick a lower visible row (`pos >= 3`) to verify click selection keeps the material list scroll anchored.
    let &(clicked_idx, clicked_rect) = mat_rows_before
        .get(3)
        .unwrap_or_else(|| mat_rows_before.last().unwrap());
    let expected_node_id = app.project().nodes[clicked_idx].id;
    let [cx, cy] = clicked_rect.center();

    // Click 1: selects `expected_node_id` AND updates the open Working `Pattern` pane immediately
    // WITHOUT shifting any `BankHit::MaterialRow` y-position under the cursor!
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: cx,
            y: cy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    assert_eq!(app.selected_node(), Some(expected_node_id));

    let f1 = snapshot_frame(&app);
    let pat_preview_id = f1
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => p.node_id,
            _ => None,
        })
        .expect("open Working Pattern deck must preview clicked Material node");
    assert_eq!(
        pat_preview_id, expected_node_id,
        "single-clicking Bank MaterialRow must immediately preview that node in an open Working Pattern pane"
    );

    let dl1 = build_display_list(&f1, 1440.0, 900.0, 1.0, &theme);
    let mat_rows_after: Vec<(usize, Rect)> = dl1
        .hits()
        .entries()
        .iter()
        .filter_map(|e| match e.target {
            HitTarget::Bank(BankHit::MaterialRow(idx)) => Some((idx, e.bounds)),
            _ => None,
        })
        .collect();
    assert_eq!(
        mat_rows_after, mat_rows_before,
        "BANK · MATERIAL rows must NEVER shift vertically under the cursor on single-click"
    );

    // Click 2 at the EXACT same `(cx, cy)` within double-click window opens & focuses `Deck::Pattern`
    // on `expected_node_id` (never landing 2 rows away!).
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: cx,
            y: cy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f1,
        dl1.hits(),
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    assert_eq!(app.selected_node(), Some(expected_node_id));
}

#[test]
fn arrange_overview_and_roll_resolve_hovered_placement_and_lane_for_q_right_click_mute_and_solo() {
    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // 1. Switch Arrange to `Evaluated Overview` (`v -> e`).
    //    In `Project::demo()`, lane 2 (`Bass`, id=2) has NO placement at steps `0..64` and a placement
    //    (id=3) at steps `64..256`, while lane 1 (`Lead`, id=1) has placement 1 at `0..64`!
    app.press_keys(["1"]).unwrap();
    app.press_keys(["v", "e"]).unwrap();
    let f_ov = snapshot_frame(&app);
    let dl_ov = build_display_list(&f_ov, 1440.0, 900.0, 1.0, &theme);

    let lead_row = dl_ov
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
            lane_id: 1,
        }))
        .expect("Overview LaneTimelineRow for lane 1");
    let bass_row = dl_ov
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
            lane_id: 2,
        }))
        .expect("Overview LaneTimelineRow for lane 2");

    // Near the left edge (`x = bounds.x + 12.0`, inside bar 1 / steps `0..16`):
    // - Lane 1 resolves to `ArrangePlacement { lane_id: 1, placement_id: 1, start_step: 0 }`!
    // - Lane 2 (empty in `0..64`) resolves to `ArrangeLane { lane_id: 2 }`!
    let lead_x = lead_row.bounds.x + 12.0;
    let lead_y = lead_row.bounds.center()[1];
    ctrl.handle_event(
        PointerEvent::Move {
            x: lead_x,
            y: lead_y,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_ov,
        dl_ov.hits(),
    );
    ctrl.sync_hover_with_app(&mut app, &f_ov, dl_ov.hits());
    assert_eq!(
        app.hovered_context().and_then(|h| h.radial_target),
        Some(cadence_app::RadialTarget::ArrangePlacement {
            lane_id: 1,
            placement_id: 1,
            start_step: 0,
        })
    );
    app.press_keys(["q"]).unwrap();
    assert_eq!(
        app.radial().map(|r| r.target),
        Some(cadence_app::RadialTarget::ArrangePlacement {
            lane_id: 1,
            placement_id: 1,
            start_step: 0,
        }),
        "`Q` over an Overview placement span must open Placement Pie instead of generic ARRANGE RADIAL"
    );
    app.press_keys(["Esc"]).unwrap();

    let bass_empty_x = bass_row.bounds.x + 12.0;
    let bass_y = bass_row.bounds.center()[1];
    ctrl.handle_event(
        PointerEvent::Move {
            x: bass_empty_x,
            y: bass_y,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_ov,
        dl_ov.hits(),
    );
    ctrl.sync_hover_with_app(&mut app, &f_ov, dl_ov.hits());
    assert_eq!(
        app.hovered_context().and_then(|h| h.radial_target),
        Some(cadence_app::RadialTarget::ArrangeLane { lane_id: 2 })
    );
    // Hovering lane 2 in Overview and pressing `W` / `S` mutes and solos lane 2!
    assert!(!app.flags().lane_muted(2));
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().lane_muted(2));
    app.press_keys(["w"]).unwrap();
    assert!(!app.flags().lane_muted(2));

    // 2. Switch Arrange to `Lane Roll` (`v -> r`) on lane 1 and verify hover/Right-Click over bar 1
    //    resolves `ArrangePlacement { lane_id: 1, placement_id: 1, start_step: 0 }`!
    app.apply_pointer_op(ScoreOp::SelectArrangeLane { lane_id: 1 })
        .unwrap();
    app.press_keys(["v", "r"]).unwrap();
    let f_roll = snapshot_frame(&app);
    let dl_roll = build_display_list(&f_roll, 1440.0, 900.0, 1.0, &theme);
    let roll_row = dl_roll
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
            lane_id: 1,
        }))
        .expect("Lane Roll LaneTimelineRow for lane 1");
    let rx = roll_row.bounds.x + 16.0;
    let ry = roll_row.bounds.center()[1];
    dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::Click {
            x: rx,
            y: ry,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_roll,
        1440.0,
        900.0,
        1.0,
    );
    assert_eq!(
        app.radial().map(|r| r.target),
        Some(cadence_app::RadialTarget::ArrangePlacement {
            lane_id: 1,
            placement_id: 1,
            start_step: 0,
        }),
        "Right-Click on Lane Roll placement span must open Placement Pie"
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn pie_key_ray_ignores_stray_right_release_and_macro_dial_hover_q_matches_right_click() {
    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // 1. Start a `PieKey` hold (`G` Go Pie), flick >= 28px so a sector is aimed, then inject a
    //    stray `ButtonUp::Right` before releasing `'g'`: the key-pie ray must stay alive!
    let f0 = snapshot_frame(&app);
    let dl0 = build_display_list(&f0, 1440.0, 900.0, 1.0, &theme);
    ctrl.handle_event(
        PointerEvent::Move {
            x: 600.0,
            y: 420.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    ctrl.sync_hover_with_app(&mut app, &f0, dl0.hits());
    ctrl.begin_key_pie(
        app.workspace_pie_for_key('g').unwrap(),
        &mut app,
        &f0,
        dl0.hits(),
        [720.0, 450.0],
    );
    assert_eq!(ctrl.active_pie_key(), Some('g'));
    assert!(app.radial().is_some());

    let f_pie = snapshot_frame(&app);
    let dl_pie = build_display_list(&f_pie, 1440.0, 900.0, 1.0, &theme);
    ctrl.handle_event(
        PointerEvent::Move {
            x: 600.0,
            y: 372.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pie,
        dl_pie.hits(),
    );
    // Stray right mouse button release while `'g'` is still held:
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: 600.0,
            y: 372.0,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pie,
        dl_pie.hits(),
    );
    assert!(
        ctrl.active_pie_key() == Some('g') && app.radial().is_some(),
        "stray Right ButtonUp must NOT steal or terminate an active PieKey hold"
    );
    let f_pie2 = snapshot_frame(&app);
    let _ = ctrl.finish_key_pie('g', &mut app, &f_pie2);
    assert_eq!(ctrl.active_pie_key(), None);
    assert!(app.radial().is_none());

    // 2. On `DeckKind::Macros`, hovering `MacroHit::Dial(2)` and pressing `Q` opens
    //    `RadialTarget::MacroSlot { index: 2 }` — matching `Right-Click`!
    app.open_deck(DeckKind::Macros).unwrap();
    let fm = snapshot_frame(&app);
    let dlm = build_display_list(&fm, 1440.0, 900.0, 1.0, &theme);
    let dial2 = dlm
        .hits()
        .find_target(HitTarget::Macros(MacroHit::Dial(2)))
        .expect("MacroHit::Dial(2)");
    let [dx, dy] = dial2.bounds.center();
    ctrl.handle_event(
        PointerEvent::Move {
            x: dx,
            y: dy,
            mods: PointerMods::default(),
        },
        &mut app,
        &fm,
        dlm.hits(),
    );
    ctrl.sync_hover_with_app(&mut app, &fm, dlm.hits());
    app.press_keys(["q"]).unwrap();
    assert_eq!(
        app.radial().map(|r| r.target),
        Some(cadence_app::RadialTarget::MacroSlot { index: 2 }),
        "`Q` over MacroHit::Dial(2) must open MacroSlot Pie matching Right-Click"
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn piano_roll_ruler_enharmonics_orbit_leader_lines_and_radial_badges_render_cleanly() {
    let mut app = demo_app();
    let theme = Theme::cadence_dark();

    // 1. Piano Roll pitch ruler spells pure flats in `F3 Minor` and pure sharps in `E3 Major`.
    let notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, cadence_core::material::NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.apply(Action::SelectNode { node: notes_id }).unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    app.press_keys(["z", "s"]).unwrap(); // Only Pattern pane so Base texts come purely from Chrome + Pattern

    app.apply(Action::SetKey {
        root_midi: 53, // F3 Minor -> prefers flats (`Db`, `Eb`, `Gb`, `Ab`, `Bb`)
        scale: cadence_core::music::named_scale("minor").unwrap(),
    })
    .unwrap();
    let f_flat = snapshot_frame(&app);
    let dl_flat = build_display_list(&f_flat, 1440.0, 900.0, 1.0, &theme);
    let flat_texts: Vec<&str> = dl_flat.base.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(
        flat_texts
            .iter()
            .any(|t| t.starts_with("D♭") || t.starts_with("A♭")),
        "Piano Roll in F Minor must render flat pitch ruler labels, got {flat_texts:?}"
    );
    assert!(
        flat_texts.iter().all(|t| !t.contains('♯')),
        "Piano Roll in F Minor must not mix sharp pitch ruler labels: {flat_texts:?}"
    );

    app.apply(Action::SetKey {
        root_midi: 52, // E3 Major -> prefers sharps (`C#`, `D#`, `F#`, `G#`, `A#`)
        scale: cadence_core::music::named_scale("major").unwrap(),
    })
    .unwrap();
    let f_sharp = snapshot_frame(&app);
    let dl_sharp = build_display_list(&f_sharp, 1440.0, 900.0, 1.0, &theme);
    let sharp_texts: Vec<&str> = dl_sharp
        .base
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(
        sharp_texts
            .iter()
            .any(|t| t.starts_with("F♯") || t.starts_with("C♯")),
        "Piano Roll in E Major must render sharp pitch ruler labels, got {sharp_texts:?}"
    );
    assert!(
        sharp_texts.iter().all(|t| !t.contains('♭')),
        "Piano Roll in E Major must not mix flat pitch ruler labels: {sharp_texts:?}"
    );

    // 2. `LENS · SOUND RACK` renders full `"ACTIVE"` badge without `"ACTI…"` ellipsis truncation,
    //    and Rack VCO discrete `Wave` sculpt petal omits redundant `"STEP"` badge!
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.open_rack(RackRef::Rack(rack_id)).unwrap();
    app.press_keys(["v"]).unwrap();
    let f_lens = snapshot_frame(&app);
    let dl_lens = build_display_list(&f_lens, 1440.0, 900.0, 1.0, &theme);
    let lens_texts: Vec<&str> = dl_lens
        .overlay
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(
        lens_texts.contains(&"ACTIVE"),
        "LENS · SOUND RACK must render untruncated `ACTIVE` badge, got {lens_texts:?}"
    );
    assert!(
        lens_texts.iter().all(|t| !t.contains('…')),
        "LENS · SOUND RACK must have zero truncated ellipsis text runs: {lens_texts:?}"
    );
    app.press_keys(["Esc"]).unwrap();

    let voice = app.voice_patch(rack_id).unwrap();
    let zone_id = voice.zones[0].id;
    let vco_id = voice.zones[0]
        .modules
        .iter()
        .find(|m| matches!(m.kind, cadence_core::rack::ModuleKind::Vco(_)))
        .unwrap()
        .id;
    app.open_radial(
        cadence_app::RadialTarget::RackModule {
            rack_id,
            zone_id,
            module_id: vco_id,
        },
        cadence_app::RadialOrigin::Keyboard,
    );
    let f_vco = snapshot_frame(&app);
    let dl_vco = build_display_list(&f_vco, 1440.0, 900.0, 1.0, &theme);
    let vco_texts: Vec<&str> = dl_vco
        .overlay
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(
        !vco_texts.contains(&"STEP") && vco_texts.iter().all(|t| !t.starts_with("ST…")),
        "discrete radial sculpt capsules must omit redundant/truncated `STEP` badge: {vco_texts:?}"
    );
    app.press_keys(["Esc"]).unwrap();

    // 3. Activating section (`Motion`, 3 concurrent lanes) opens standalone `Orbit` Lens with
    //    3 clickable part callout pills and angled leader-line curve strokes with balanced clip stacks.
    app.apply_pointer_op(ScoreOp::OpenArrangeSection { instance_id: 2 })
        .unwrap();
    let f_orbit = snapshot_frame(&app);
    let dl_orbit = build_display_list(&f_orbit, 1440.0, 900.0, 1.0, &theme);
    assert_eq!(dl_orbit.current_clip(), dl_orbit.viewport);
    let pill_hits = dl_orbit
        .hits()
        .entries()
        .iter()
        .filter(|e| matches!(e.target, HitTarget::Orbit(OrbitHit::PartPill { .. })))
        .count();
    assert_eq!(
        pill_hits, 3,
        "Motion section Orbit Lens must emit 3 clickable PartPill callouts"
    );
    assert!(
        dl_orbit.base.curve_vertices.len() > 60,
        "Motion section Conductor Orbit must emit ring arcs, phase rays, and callout leader lines"
    );
}

#[test]
fn bsp_workspace_preset_gutter_resize_header_dock_and_tile_controls() {
    use cadence_app::layout::{SplitAxis, TileNode, WorkspacePreset};

    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    assert_eq!(app.layout().active_preset(), Some(WorkspacePreset::Compose));
    assert_eq!(app.layout().tile_count(), 2);
    app.press_keys(["z", "d", "3"]).unwrap();
    let mix = snapshot_frame(&app);
    assert_eq!(mix.active_preset, Some(WorkspacePreset::Mix));
    assert!(mix.decks.iter().any(|d| d.kind == DeckKind::Mixer));
    app.press_keys(["z", "d", "1"]).unwrap();
    let f1 = snapshot_frame(&app);
    assert_eq!(f1.active_preset, Some(WorkspacePreset::Compose));
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: app.layout().find_kind(DeckKind::Pattern).unwrap(),
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Rack),
    })
    .unwrap();
    let f1 = snapshot_frame(&app);
    let dl1 = build_display_list(&f1, 1440.0, 900.0, 1.0, &theme);

    // 2. Drag vertical split gutter downward and confirm BSP root split ratio updates live.
    let root_ratio_before = match &f1.tile_tree {
        TileNode::Split { ratio, .. } => *ratio,
        TileNode::Leaf(_) => panic!("Compose preset must have a root split"),
    };
    let v_gutter = dl1
        .hits()
        .entries()
        .iter()
        .find(|e| {
            matches!(
                e.target,
                HitTarget::Chrome(ChromeHit::SplitGutter {
                    axis: SplitAxis::Vertical,
                    ..
                })
            )
        })
        .expect("vertical split gutter hit target")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: v_gutter[0],
            from_y: v_gutter[1],
            to_x: v_gutter[0],
            to_y: v_gutter[1] + 90.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 6,
        },
        &mut app,
        &f1,
        dl1.hits(),
    );
    let f_resized = snapshot_frame(&app);
    let root_ratio_after = match &f_resized.tile_tree {
        TileNode::Split { ratio, .. } => *ratio,
        TileNode::Leaf(_) => panic!("expected root split after resize"),
    };
    assert!(
        root_ratio_after > root_ratio_before + 0.05,
        "dragging vertical split gutter down must grow top ratio ({root_ratio_before} -> {root_ratio_after})"
    );

    // 3. Click Pin button on Pattern tile -> flips from Follow (false) to Pinned (true).
    let dl_resized = build_display_list(&f_resized, 1440.0, 900.0, 1.0, &theme);
    let pat_tile = f_resized
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Pattern)
        .expect("Pattern tile")
        .id;
    let pin_btn = dl_resized
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::TilePinButton(pat_tile)))
        .expect("Pattern pin button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: pin_btn[0],
            y: pin_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_resized,
        dl_resized.hits(),
    );
    let f_pinned = snapshot_frame(&app);
    assert!(
        f_pinned
            .decks
            .iter()
            .find(|d| d.id == pat_tile)
            .expect("Pattern tile")
            .pinned
    );

    // 4. Click Split button on Pattern tile -> adds a sibling Pattern tile with show_tree auto-collapsed.
    let dl_pinned = build_display_list(&f_pinned, 1440.0, 900.0, 1.0, &theme);
    let split_btn = dl_pinned
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::TileSplitButton(pat_tile)))
        .expect("Pattern split button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: split_btn[0],
            y: split_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pinned,
        dl_pinned.hits(),
    );
    let f_split = snapshot_frame(&app);
    assert_eq!(f_split.decks.len(), 4);
    let new_pat = f_split
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Pattern && d.id != pat_tile)
        .expect("new sibling Pattern tile");
    assert_eq!(new_pat.kind, DeckKind::Pattern);

    // 5. Click Lens button on new sibling tile -> opens TileLens 8-petal radial picker.
    let dl_split = build_display_list(&f_split, 1440.0, 900.0, 1.0, &theme);
    let lens_btn = dl_split
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::TileLensButton(new_pat.id)))
        .expect("sibling lens button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: lens_btn[0],
            y: lens_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_split,
        dl_split.hits(),
    );
    let f_rad = snapshot_frame(&app);
    assert!(
        matches!(f_rad.overlay, Some(OverlayView::Radial(ref r)) if r.petals.len() == 8),
        "clicking tile lens button must open 8-petal TileLens radial picker"
    );
    app.press_keys(["Esc"]).unwrap();

    // 6. Drag Rack tile header onto Arrange right edge -> auto-snap preview draws cleanly and docks on drop!
    let f_pre_dock = snapshot_frame(&app);
    let dl_pre_dock = build_display_list(&f_pre_dock, 1440.0, 900.0, 1.0, &theme);
    let rack_tile = f_pre_dock
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Rack)
        .expect("Rack tile")
        .id;
    let arrange_body = dl_pre_dock
        .hits()
        .entries()
        .iter()
        .find(|e| {
            matches!(
                e.target,
                HitTarget::Chrome(ChromeHit::DeckBody {
                    kind: DeckKind::Arrange,
                    ..
                })
            )
        })
        .expect("Arrange body hit")
        .bounds;
    let rack_hdr = dl_pre_dock
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::TileHeader(rack_tile)))
        .expect("Rack tile header hit")
        .bounds;
    let start = [rack_hdr.x + 24.0, rack_hdr.center()[1]];
    let drop_right = [arrange_body.right() - 20.0, arrange_body.center()[1]];

    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: start[0],
            y: start[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pre_dock,
        dl_pre_dock.hits(),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: drop_right[0],
            y: drop_right[1],
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pre_dock,
        dl_pre_dock.hits(),
    );
    let mut overlay_dl = build_display_list(&f_pre_dock, 1440.0, 900.0, 1.0, &theme);
    ctrl.draw_pointer_overlays(&mut overlay_dl, &theme);
    assert!(
        overlay_dl
            .base_float
            .texts
            .iter()
            .any(|t| t.text == "SNAP RIGHT"),
        "dragging tile header over another tile's right edge must draw SNAP RIGHT preview overlay"
    );
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: drop_right[0],
            y: drop_right[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pre_dock,
        dl_pre_dock.hits(),
    );
    let f_docked = snapshot_frame(&app);
    assert_eq!(f_docked.decks.len(), 4);
    assert!(
        matches!(
            &f_docked.tile_tree,
            TileNode::Split { first, .. }
                if matches!(
                    first.as_ref(),
                    TileNode::Split { axis: SplitAxis::Horizontal, second, .. }
                        if matches!(second.as_ref(), TileNode::Leaf(t) if t.id == rack_tile)
                )
        ),
        "releasing Rack on Arrange right edge must dock Rack horizontally beside Arrange"
    );

    // 7. Click Close button on new sibling tile -> returns to 3 tiles cleanly.
    let dl_docked = build_display_list(&f_docked, 1440.0, 900.0, 1.0, &theme);
    let close_btn = dl_docked
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::TileCloseButton(new_pat.id)))
        .expect("sibling close button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: close_btn[0],
            y: close_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_docked,
        dl_docked.hits(),
    );
    assert_eq!(snapshot_frame(&app).decks.len(), 3);
}

#[test]
fn pattern_material_tree_branch_transform_dials_and_free_polyphonic_paint() {
    use cadence_app::layout::SplitAxis;
    use cadence_app::view::NodeParam;
    use cadence_app::BranchPatternPreset;
    use cadence_core::material::{NodeBody, TransformOp};

    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // Create a clean empty 16-step literal Notes pattern to exercise free polyphonic paint.
    let prev_max = app.project().max_id();
    app.apply(Action::CreateNode {
        name: Some("Chord Idea".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: Vec::new(),
        },
    })
    .unwrap();
    let idea_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.id > prev_max)
        .expect("created Chord Idea")
        .id;
    app.apply(Action::SelectNode { node: idea_id }).unwrap();
    app.set_zoomed(true);

    let f0 = snapshot_frame(&app);
    let pat_tile = f0.focused;
    let dl0 = build_display_list(&f0, 1440.0, 900.0, 1.0, &theme);
    let roll = dl0
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .expect("PianoRollBody hit")
        .bounds;

    // 1. Click-drag horizontally across empty PianoRollBody to paint a sustained note (>= 3 steps).
    let step_w = roll.w / 16.0;
    let y_a = roll.y + roll.h * 0.60;
    let x_start = roll.x + step_w * 0.5;
    let x_end = roll.x + step_w * 4.0;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: x_start,
            from_y: y_a,
            to_x: x_end,
            to_y: y_a,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 6,
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    let first_events = match &app.project().node(idea_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.clone(),
        _ => panic!("expected Notes body"),
    };
    assert_eq!(first_events.len(), 1);
    assert!(
        first_events[0].gate.as_f32() >= 3.5,
        "click-drag across 4 steps must paint sustained duration, got {}",
        first_events[0].gate
    );

    // Single Undo removes the entire swept paint gesture atomically.
    app.apply(Action::Undo).unwrap();
    assert!(matches!(
        &app.project().node(idea_id).unwrap().body,
        NodeBody::Notes { events, .. } if events.is_empty()
    ));

    // Re-paint pitch A (4 steps) and stack pitch B (~2 steps) on the EXACT same step 0!
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: x_start,
            from_y: y_a,
            to_x: x_end,
            to_y: y_a,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 5,
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    let f1 = snapshot_frame(&app);
    let dl1 = build_display_list(&f1, 1440.0, 900.0, 1.0, &theme);
    let roll1 = dl1
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .expect("PianoRollBody hit")
        .bounds;
    let y_b = roll1.y + roll1.h * 0.35;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: roll1.x + step_w * 0.5,
            from_y: y_b,
            to_x: roll1.x + step_w * 2.0,
            to_y: y_b,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 4,
        },
        &mut app,
        &f1,
        dl1.hits(),
    );
    let stacked = match &app.project().node(idea_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.clone(),
        _ => panic!("expected Notes body"),
    };
    assert_eq!(
        stacked.len(),
        1,
        "stacked polyphonic voices share step 0 event"
    );
    assert_eq!(
        stacked[0].chord.len(),
        1,
        "painting at a different pitch on step 0 must stack an independent voice without overwriting"
    );
    assert!(
        (stacked[0].gate.as_f32() - stacked[0].chord[0].gate.as_f32()).abs() >= 1.0,
        "stacked voices retain independent painted durations ({} vs {})",
        stacked[0].gate,
        stacked[0].chord[0].gate
    );

    // 2. Clear Pitch Row removes only pitch A, keeping pitch B intact; Undo restores both.
    let (root_midi, scale) = app.project().key_at(0);
    let midi_a = stacked[0].pitch.midi(root_midi, scale);
    app.apply_pointer_op(MaterialOp::ClearPatternPitchRow {
        node_id: idea_id,
        midi: midi_a,
    })
    .unwrap();
    let after_row_clear = match &app.project().node(idea_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.clone(),
        _ => panic!("expected Notes body"),
    };
    assert_eq!(after_row_clear.len(), 1);
    assert!(after_row_clear[0].chord.is_empty());
    app.apply(Action::Undo).unwrap();

    // 3. Right-click `+ Stage` in Material Rack strip -> opens BranchPattern 8-petal radial;
    //    left-click `+ Stage` -> opens searchable MaterialAddStage picker.
    let f_tree = snapshot_frame(&app);
    let dl_tree = build_display_list(&f_tree, 1440.0, 900.0, 1.0, &theme);
    let add_stage_btn = dl_tree
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::AddStage {
            tile: pat_tile,
            anchor_node: idea_id,
        }))
        .expect("Material Rack + Stage button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: add_stage_btn[0],
            y: add_stage_btn[1],
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_tree,
        dl_tree.hits(),
    );
    assert!(
        matches!(snapshot_frame(&app).overlay, Some(OverlayView::Radial(ref r)) if r.petals.len() == 8),
        "right-clicking + Stage on Notes pattern must open 8-petal BranchPattern radial"
    );
    app.press_keys(["Esc"]).unwrap();

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: add_stage_btn[0],
            y: add_stage_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_tree,
        dl_tree.hits(),
    );
    assert!(
        matches!(snapshot_frame(&app).overlay, Some(OverlayView::Picker(_))),
        "left-clicking + Stage must open searchable MaterialAddStage picker"
    );
    app.press_keys(["Esc"]).unwrap();

    // Create a non-destructive Transpose +12 branch wired to `idea_id`.
    app.apply_pointer_op(MaterialOp::BranchPatternNode {
        tile: Some(pat_tile),
        node_id: idea_id,
        preset: BranchPatternPreset::TransposeUpOctave,
    })
    .unwrap();
    let f_branch = snapshot_frame(&app);
    let branch_pv = find_pattern_view(&f_branch).expect("branched Pattern view");
    let branch_id = branch_pv.node_id.expect("branched node id");
    assert_ne!(branch_id, idea_id);
    let mr = branch_pv
        .material_rack
        .as_ref()
        .expect("MaterialRackView projected");
    assert!(
        mr.stages.iter().any(|s| s.id == idea_id) && mr.output_node_id == branch_id,
        "branched child must list parent Chord Idea upstream in MaterialRack stages"
    );
    let stage = branch_pv
        .transform_stage
        .as_ref()
        .expect("TransformStageView projected for Apply node");
    assert_eq!(stage.source_node_id, idea_id);
    assert_eq!(stage.controls.len(), 1);
    assert_eq!(stage.controls[0].param, NodeParam::Transpose);

    // 4. Drag Transpose RotaryDial up -> changes semitones live; click Bypass -> toggles bypassed.
    let dl_branch = build_display_list(&f_branch, 1440.0, 900.0, 1.0, &theme);
    let dial_pt = dl_branch
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::TransformDial {
            node_id: branch_id,
            param: NodeParam::Transpose,
        }))
        .expect("TransformDial hit target")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: dial_pt[0],
            from_y: dial_pt[1],
            to_x: dial_pt[0],
            to_y: dial_pt[1] - 40.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 5,
        },
        &mut app,
        &f_branch,
        dl_branch.hits(),
    );
    let semi_after = match &app.project().node(branch_id).unwrap().body {
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones },
            ..
        } => *semitones,
        other => panic!("expected Transpose Apply, got {other:?}"),
    };
    assert!(
        semi_after > 12,
        "dragging Transpose dial upward must increase semitones beyond +12, got {semi_after}"
    );

    let f_byp = snapshot_frame(&app);
    let dl_byp = build_display_list(&f_byp, 1440.0, 900.0, 1.0, &theme);
    let byp_pt = dl_byp
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::TransformBypass {
            node_id: branch_id,
        }))
        .expect("TransformBypass hit target")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: byp_pt[0],
            y: byp_pt[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_byp,
        dl_byp.hits(),
    );
    assert!(app.project().node(branch_id).unwrap().body.is_bypassed());

    // 5. Pin branched child, split sibling Pattern tile (tree auto-collapses), and navigate tile 2 to parent!
    app.set_zoomed(false);
    app.apply_pointer_op(WorkspaceOp::ToggleTilePin(pat_tile))
        .unwrap();
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: pat_tile,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Pattern),
    })
    .unwrap();
    let f_split = snapshot_frame(&app);
    let sibling_tile = f_split.focused;
    assert_ne!(sibling_tile, pat_tile);
    assert!(
        f_split
            .decks
            .iter()
            .any(|d| d.id == sibling_tile && d.kind == DeckKind::Pattern),
        "sibling Pattern tile starts as independent Material Rack lens"
    );
    app.apply_pointer_op(MaterialOp::SelectPatternNodeInTile {
        tile: sibling_tile,
        node_id: idea_id,
    })
    .unwrap();
    let f_dual = snapshot_frame(&app);
    let tile1_node = f_dual
        .decks
        .iter()
        .find(|d| d.id == pat_tile)
        .and_then(|d| match &d.view {
            DeckView::Pattern(p) => p.node_id,
            _ => None,
        });
    let tile2_node = f_dual
        .decks
        .iter()
        .find(|d| d.id == sibling_tile)
        .and_then(|d| match &d.view {
            DeckView::Pattern(p) => p.node_id,
            _ => None,
        });
    assert_eq!(tile1_node, Some(branch_id), "pinned child stays locked");
    assert_eq!(tile2_node, Some(idea_id), "sibling tile inspects parent");
}

#[test]
fn zero_modal_creation_quantized_gate_drag_and_material_node_radial() {
    use cadence_app::view::OverlayView;
    use cadence_core::material::NodeBody;

    let mut app = demo_app();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // 1. Clicking inline `+ Lane` in Arrange lane gutter adds a lane + synth rack + channel in 1 click.
    let lanes_before = app.project().lanes.len();
    let f0 = snapshot_frame(&app);
    let dl0 = build_display_list(&f0, 1440.0, 900.0, 1.0, &theme);
    let add_lane_hit = dl0
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::AddLaneButton))
        .expect("inline + Lane button hit")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: add_lane_hit.center()[0],
            y: add_lane_hit.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    assert_eq!(app.project().lanes.len(), lanes_before + 1);
    let new_lane_id = app.project().lanes.last().unwrap().id;
    assert!(app
        .project()
        .lane(new_lane_id)
        .unwrap()
        .placements
        .is_empty());

    // 2. Double-clicking empty space on the newly added lane creates & places a pattern immediately.
    let f1 = snapshot_frame(&app);
    let dl1 = build_display_list(&f1, 1440.0, 900.0, 1.0, &theme);
    let empty_row = dl1
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
            lane_id: new_lane_id,
        }))
        .expect("new lane timeline row hit")
        .bounds;
    let click_x = empty_row.x + 24.0;
    let click_y = empty_row.center()[1];
    let t0 = Instant::now();
    for dt in [0_u64, 40] {
        let now = t0 + Duration::from_millis(dt);
        ctrl.handle_event_at(
            now,
            PointerEvent::ButtonDown {
                x: click_x,
                y: click_y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f1,
            dl1.hits(),
        );
        ctrl.handle_event_at(
            now + Duration::from_millis(10),
            PointerEvent::ButtonUp {
                x: click_x,
                y: click_y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f1,
            dl1.hits(),
        );
    }
    let placements_after = app.project().lane(new_lane_id).unwrap().placements.len();
    assert_eq!(
        placements_after, 1,
        "double-clicking an empty lane row must create and place a new pattern"
    );
    let created_node_id = app.project().lane(new_lane_id).unwrap().placements[0].node;
    assert_eq!(app.selected_node(), Some(created_node_id));

    // Single Undo removes the created pattern + placement atomically; redo restores it for next steps.
    app.apply(Action::Undo).unwrap();
    assert!(app
        .project()
        .lane(new_lane_id)
        .unwrap()
        .placements
        .is_empty());
    app.apply(Action::Redo).unwrap();
    assert_eq!(app.project().lane(new_lane_id).unwrap().placements.len(), 1);
    app.apply(Action::SelectNode {
        node: created_node_id,
    })
    .unwrap();

    // 3. Clicking `+ New` in Pattern Material Tree opens the `NewMaterial` radial (never a giant form).
    app.open_deck(DeckKind::Pattern).unwrap();
    app.set_zoomed(true);
    let f2 = snapshot_frame(&app);
    let pat_tile = f2.focused;
    let dl2 = build_display_list(&f2, 1440.0, 900.0, 1.0, &theme);
    let new_mat_btn = dl2
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::NewMaterialButton {
            tile: pat_tile,
        }))
        .expect("+ New Material Tree button")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: new_mat_btn.center()[0],
            y: new_mat_btn.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f2,
        dl2.hits(),
    );
    let f_new_rad = snapshot_frame(&app);
    let new_rad = match &f_new_rad.overlay {
        Some(OverlayView::Radial(r)) => r,
        other => panic!("expected NewMaterial radial, got {other:?}"),
    };
    assert!(
        new_rad.petals.iter().any(|p| p.label.contains("Notes"))
            && new_rad.petals.iter().any(|p| p.label.contains("Rhythm"))
            && new_rad.petals.iter().any(|p| p.label.contains("Values")),
        "NewMaterial radial must offer Notes, Rhythm, and Values root creators"
    );
    app.close_radial();

    // 4. Right-clicking a Material Rack stage chip opens MaterialNode radial (not Note editing radial).
    let stage_hit = dl2
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::StageChip {
            tile: pat_tile,
            node_id: created_node_id,
        }))
        .expect("StageChip hit")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: stage_hit.center()[0],
            y: stage_hit.center()[1],
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &f2,
        dl2.hits(),
    );
    let f_mat_rad = snapshot_frame(&app);
    let mat_rad = match &f_mat_rad.overlay {
        Some(OverlayView::Radial(r)) => r,
        other => panic!("expected MaterialNode radial on StageChip right-click, got {other:?}"),
    };
    assert!(
        mat_rad.petals.iter().any(|p| p.label.contains("Rename"))
            && !mat_rad.petals.iter().any(|p| p.label == "Delete Note"),
        "MaterialNode radial must offer material actions, not Note editing petals: {:?}",
        mat_rad.petals.iter().map(|p| &p.label).collect::<Vec<_>>()
    );
    app.close_radial();

    // 5. Quantized note-tail drag snaps by default (`0.25`/`0.5`/`1.0`), while Alt allows free continuous gate.
    app.apply_pointer_op(DragOp::PaintPatternNote {
        step: 0,
        midi: 60,
        gate: 1.0,
    })
    .unwrap();
    let f3 = snapshot_frame(&app);
    let dl3 = build_display_list(&f3, 1440.0, 900.0, 1.0, &theme);
    let tail_hit = dl3
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::NoteResizeRight {
            step: 0,
            voice: 0,
            midi: 60,
        }))
        .expect("NoteResizeRight hit")
        .bounds;
    let roll = dl3
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .expect("PianoRollBody")
        .bounds;
    let step_w = roll.w / 16.0;
    // Default drag (+0.83 steps -> ~1.83) snaps cleanly to 2.0 (0.5-step grid above 1.0).
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: tail_hit.center()[0],
            from_y: tail_hit.center()[1],
            to_x: tail_hit.center()[0] + step_w * 0.83,
            to_y: tail_hit.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 4,
        },
        &mut app,
        &f3,
        dl3.hits(),
    );
    let snapped_gate = match &app.project().node(created_node_id).unwrap().body {
        NodeBody::Notes { events, .. } => events[0].gate.as_f32(),
        _ => panic!("expected Notes"),
    };
    assert!(
        (snapped_gate * 2.0 - (snapped_gate * 2.0).round()).abs() < 1e-4,
        "default gate-tail drag must snap to grid increments, got {snapped_gate}"
    );

    // Alt-drag bypasses quantization for smooth continuous gate length.
    let f4 = snapshot_frame(&app);
    let dl4 = build_display_list(&f4, 1440.0, 900.0, 1.0, &theme);
    let tail_hit4 = dl4
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::NoteResizeRight {
            step: 0,
            voice: 0,
            midi: 60,
        }))
        .expect("NoteResizeRight hit")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: tail_hit4.center()[0],
            from_y: tail_hit4.center()[1],
            to_x: tail_hit4.center()[0] + step_w * 0.37,
            to_y: tail_hit4.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
            steps: 4,
        },
        &mut app,
        &f4,
        dl4.hits(),
    );
    let free_gate = match &app.project().node(created_node_id).unwrap().body {
        NodeBody::Notes { events, .. } => events[0].gate.as_f32(),
        _ => panic!("expected Notes"),
    };
    assert!(
        (free_gate * 4.0 - (free_gate * 4.0).round()).abs() > 0.05,
        "Alt+drag on note tail must bypass grid snap for continuous gate, got {free_gate}"
    );
}

#[test]
fn arrange_form_rail_sibling_pass_fork_and_mixer_routing_gutter() {
    use cadence_core::material::{Item, Placement, Section, SectionInstance};
    use cadence_core::mixer::{Rack, RackRef, RackSend};

    let mut project = Project::demo();
    project.bars = cadence_core::domain::BarCount::new(24).unwrap();
    let lane_id = project.lanes[0].id;
    let node_id = project.nodes[0].id;
    let base_id = project.max_id() + 1;
    let sec_verse_id = base_id;
    let sec_chorus_id = base_id + 1;
    let sec_break_id = base_id + 2;
    let chorus_item_id = base_id + 3;
    let mut chorus = Section::new(sec_chorus_id, "Chorus", 64);
    chorus.items.push(Item::Play {
        lane: lane_id,
        placement: Placement::new(chorus_item_id, node_id, 0, 64),
    });
    project.sections = vec![
        Section::new(sec_verse_id, "Verse", 64),
        chorus,
        Section::new(sec_break_id, "Break", 64),
    ];
    project.instances = vec![
        SectionInstance::new(base_id + 10, sec_verse_id, 0),
        SectionInstance::new(base_id + 11, sec_chorus_id, 64),
        SectionInstance::new(base_id + 12, sec_break_id, 128),
        SectionInstance::new(base_id + 13, sec_chorus_id, 192),
    ];

    // Add a Bus rack + Return rack + active send for Mixer routing gutter coverage.
    let grp_id = base_id + 20;
    let ret_id = base_id + 21;
    project.racks.push(Rack::bus(grp_id, "Synth Bus"));
    project.racks.push(Rack::return_rack(ret_id, "Plate"));
    if let Some(r0) = project.racks.first_mut() {
        r0.out.output = RackRef::Rack(grp_id);
        r0.out.sends.push(RackSend {
            target: ret_id,
            amount: 0.45,
        });
    }

    let mut app = App::new_in_memory(project, "form-and-routing.json".into()).unwrap();
    app.open_deck(DeckKind::Arrange).unwrap();
    app.set_zoomed(true);
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // 1. Form rail emits cards, return arc (Break -> Chorus), and toggles cleanly via `§ Form` pill.
    let f0 = snapshot_frame(&app);
    let arr_tile = f0.focused;
    let arr0 = find_arrange_view(&f0).expect("Arrange deck view");
    assert_eq!(arr0.form_cards.len(), 3);
    assert_eq!(arr0.form_cards[1].name, "Chorus");
    assert_eq!(arr0.form_cards[1].pass_count, 2);
    assert!(
        arr0.form_return_arcs.contains(&(2, 1)),
        "returning from Break back to Chorus must emit a return arc, got {:?}",
        arr0.form_return_arcs
    );

    let dl0 = build_display_list(&f0, 1440.0, 900.0, 1.0, &theme);
    let chorus_card = dl0
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::FormSectionCard {
            section_id: sec_chorus_id,
            instance_id: base_id + 11,
        }))
        .expect("Chorus form card hit")
        .bounds;

    // 2. Clicking Chorus card jumps to pass 1 (step 64) and highlights pass 2 as `sibling_pass`.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: chorus_card.center()[0],
            y: chorus_card.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    let f1 = snapshot_frame(&app);
    let arr1 = find_arrange_view(&f1).unwrap();
    assert_eq!(arr1.cursor_step, 64);
    assert!(arr1
        .sections
        .iter()
        .any(|s| s.instance == base_id + 11 && s.under_cursor));
    assert!(arr1
        .sections
        .iter()
        .any(|s| s.instance == base_id + 13 && s.sibling_pass));

    // Clicking Chorus card a second time (after double-click window) cycles directly to pass 2 (step 192).
    let dl1 = build_display_list(&f1, 1440.0, 900.0, 1.0, &theme);
    let mut ctrl_pass2 = PointerController::new();
    ctrl_pass2.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: chorus_card.center()[0],
            y: chorus_card.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f1,
        dl1.hits(),
    );
    assert_eq!(
        find_arrange_view(&snapshot_frame(&app))
            .unwrap()
            .cursor_step,
        192
    );

    // 3. Right-clicking Chorus placement in pass 2 offers `Fork This Pass Only (Δ)`, then `Revert to Shared (§)`.
    let ring = app.build_radial_ring(cadence_app::RadialTarget::ArrangePlacement {
        lane_id,
        placement_id: chorus_item_id,
        start_step: 192,
    });
    let fork_idx = ring
        .petals
        .iter()
        .position(|p| p.label.contains("Fork Pass"))
        .expect("Fork Pass (Δ PASS) petal on repeated section placement");
    app.apply_pointer_op(OverlayOp::OpenRadial {
        target: cadence_app::RadialTarget::ArrangePlacement {
            lane_id,
            placement_id: chorus_item_id,
            start_step: 192,
        },
        anchor_x: 400.0,
        anchor_y: 300.0,
    })
    .unwrap();
    app.apply_pointer_op(
        app.overlay_stamp()
            .unwrap()
            .respond(SheetOp::Ring(RingOp::Activate { index: fork_idx })),
    )
    .unwrap();
    let f2 = snapshot_frame(&app);
    let arr2 = find_arrange_view(&f2).unwrap();
    assert!(
        arr2.form_cards[1].has_overrides,
        "Chorus form card must show Δ override indicator after pass-local fork"
    );
    let own_id = app.project().instance(base_id + 13).unwrap().overrides[0].id();
    let ring_own = app.build_radial_ring(cadence_app::RadialTarget::ArrangePlacement {
        lane_id,
        placement_id: own_id,
        start_step: 192,
    });
    assert!(
        ring_own
            .petals
            .iter()
            .any(|p| p.label.contains("Revert Shared")),
        "pass-local override radial must offer Revert Shared (§ SYNC)"
    );

    // 4. Form toggle pill collapses and expands the form rail cleanly; `+ §` adds a new section.
    let dl2 = build_display_list(&f2, 1440.0, 900.0, 1.0, &theme);
    let toggle_btn = dl2
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::FormToggle(arr_tile)))
        .expect("Arrange § Form toggle pill")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: toggle_btn.center()[0],
            y: toggle_btn.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f2,
        dl2.hits(),
    );
    assert!(!snapshot_frame(&app).decks[0].show_form);

    let add_sec_btn = dl2
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::AddSectionButton))
        .expect("Arrange + § button")
        .bounds;
    let prev_sections = app.project().sections.len();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: add_sec_btn.center()[0],
            y: add_sec_btn.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f2,
        dl2.hits(),
    );
    assert_eq!(app.project().sections.len(), prev_sections + 1);
    assert!(snapshot_frame(&app).decks[0].show_form);

    // 5. Mixer routing gutter renders bus/send cables and clickable output pins.
    app.open_deck(DeckKind::Mixer).unwrap();
    app.set_zoomed(true);
    let fm = snapshot_frame(&app);
    let dlm = build_display_list(&fm, 1440.0, 900.0, 1.0, &theme);
    assert!(
        dlm.text_runs().any(|r| r.text == "45%"),
        "focused Mixer strip send cable must display inline send percentage badge"
    );
    assert!(
        dlm.hits()
            .find_target(HitTarget::Mixer(MixerHit::DetailRow {
                rack: RackRef::Rack(app.project().racks[0].id),
                slot: cadence_app::MixerSlot::Output,
            }))
            .is_some(),
        "Mixer routing gutter must emit clickable output pin target"
    );
}

#[test]
fn song_graph_follow_sync_mode_pills_and_cross_tile_macro_assign() {
    use cadence_app::layout::{SplitAxis, WorkspacePreset};
    use cadence_app::GraphMode;

    let mut app =
        App::new_in_memory(Project::demo(), "graph-and-macro-assign.json".into()).unwrap();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::new();

    // 1. Switch to Song Map preset with the graph, Score and Material Rack.
    app.apply_pointer_op(WorkspaceOp::ApplyWorkspacePreset(WorkspacePreset::SongMap))
        .unwrap();
    let f0 = snapshot_frame(&app);
    let dl0 = build_display_list(&f0, 1440.0, 900.0, 1.0, &theme);

    // Clicking `[Composition]` header pill switches Graph mode in 1 click.
    let comp_pill = dl0
        .hits()
        .find_target(HitTarget::Graph(GraphHit::ModeToggle(
            GraphMode::Composition,
        )))
        .expect("Composition mode toggle pill")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: comp_pill.center()[0],
            y: comp_pill.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f0,
        dl0.hits(),
    );
    assert_eq!(app.graph_mode(), GraphMode::Composition);

    // Switch back to Signal mode via `[Signal]` header pill.
    let f_comp = snapshot_frame(&app);
    let dl_comp = build_display_list(&f_comp, 1440.0, 900.0, 1.0, &theme);
    let sig_pill = dl_comp
        .hits()
        .find_target(HitTarget::Graph(GraphHit::ModeToggle(GraphMode::Signal)))
        .expect("Signal mode toggle pill")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: sig_pill.center()[0],
            y: sig_pill.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_comp,
        dl_comp.hits(),
    );
    assert_eq!(app.graph_mode(), GraphMode::Signal);

    // 2. Clicking a node in Signal Graph syncs global selection & sibling Follow tiles.
    let f_sig = snapshot_frame(&app);
    let dl_sig = build_display_list(&f_sig, 1440.0, 900.0, 1.0, &theme);
    let target_rack_id = app.project().voice_racks().last().expect("voice rack").id;
    let target_rack_ref = RackRef::Rack(target_rack_id);
    let inst_col_row = f_sig
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Graph(g) => {
                g.columns.iter().enumerate().find_map(|(c, col)| {
                    col.nodes.iter().enumerate().find_map(|(r, n)| {
                        (n.target == cadence_app::view::GraphTarget::Rack(target_rack_ref))
                            .then_some((c, r))
                    })
                })
            }
            _ => None,
        })
        .expect("target voice rack node in Signal Graph");
    let node_bounds = dl_sig
        .hits()
        .find_target(HitTarget::Graph(GraphHit::SignalNode {
            col: inst_col_row.0,
            row: inst_col_row.1,
        }))
        .expect("SignalNode hit")
        .bounds;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: node_bounds.center()[0],
            y: node_bounds.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_sig,
        dl_sig.hits(),
    );
    assert_eq!(
        app.selected_rack(),
        target_rack_ref,
        "single-clicking a Voice Rack node in Signal Graph must sync global selection"
    );

    // 3. Focusing another deck while Graph is unpinned causes Graph's selected chain to Follow live.
    let first_rack_ref = RackRef::Rack(app.project().voice_racks().next().unwrap().id);
    let score_tile = snapshot_frame(&app)
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Arrange)
        .unwrap()
        .id;
    app.apply_pointer_op(WorkspaceOp::FocusTile(score_tile))
        .unwrap();
    app.apply(Action::SelectRack {
        rack: first_rack_ref,
    })
    .unwrap();
    let f_follow = snapshot_frame(&app);
    let graph_selected_target = f_follow
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Graph(g) => g
                .columns
                .iter()
                .flat_map(|c| &c.nodes)
                .find(|n| n.selected)
                .map(|n| n.target),
            _ => None,
        })
        .expect("selected node in unpinned Follow Graph");
    assert_eq!(
        graph_selected_target,
        cadence_app::view::GraphTarget::Rack(first_rack_ref),
        "unpinned Graph tile must follow global rack selection live"
    );

    // 4. Cross-tile Macro `⊕` drag-to-bind: tile Macros beside Rack and drag M1 `⊕` onto a Rack dial.
    app.apply_pointer_op(WorkspaceOp::ApplyWorkspacePreset(
        WorkspacePreset::SoundDesign,
    ))
    .unwrap();
    let rack_tile_sd = snapshot_frame(&app)
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Rack)
        .expect("Rack tile")
        .id;
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: rack_tile_sd,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Macros),
    })
    .unwrap();
    let f_mac = snapshot_frame(&app);
    let dl_mac = build_display_list(&f_mac, 1440.0, 900.0, 1.0, &theme);
    let assign_bounds = dl_mac
        .hits()
        .find_target(HitTarget::Macros(MacroHit::AssignHandle(0)))
        .expect("M1 ⊕ assign handle")
        .bounds;
    let target_dial = dl_mac
        .hits()
        .entries()
        .iter()
        .find(|e| {
            if let HitTarget::Rack(RackHit::ControlRow(_)) = e.target {
                let tile = resolve_tile_at(
                    e.bounds.center()[0],
                    e.bounds.center()[1],
                    e.target,
                    &f_mac,
                    dl_mac.hits(),
                );
                primary_param_for_hit_for_tile(e.target, tile, &f_mac)
                    .is_some_and(|a| a.is_automatable())
            } else {
                false
            }
        })
        .expect("automatable Rack dial in sibling tile");
    let expected_addr = primary_param_for_hit_for_tile(
        target_dial.target,
        resolve_tile_at(
            target_dial.bounds.center()[0],
            target_dial.bounds.center()[1],
            target_dial.target,
            &f_mac,
            dl_mac.hits(),
        ),
        &f_mac,
    )
    .expect("target ParamRef");
    let before_bindings = app
        .project()
        .macro_control(0)
        .map_or(0, |m| m.bindings.len());

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: assign_bounds.center()[0],
            from_y: assign_bounds.center()[1],
            to_x: target_dial.bounds.center()[0],
            to_y: target_dial.bounds.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 6,
        },
        &mut app,
        &f_mac,
        dl_mac.hits(),
    );
    let after_bindings = app
        .project()
        .macro_control(0)
        .map_or(0, |m| m.bindings.len());
    assert_eq!(
        after_bindings,
        before_bindings + 1,
        "dropping M1 ⊕ wire onto sibling Rack dial must bind M1 atomically"
    );
    assert!(
        app.project()
            .macro_control(0)
            .unwrap()
            .bindings
            .iter()
            .any(|b| b.target == expected_addr),
        "M1 binding must target the exact dropped Rack parameter"
    );

    // Single Undo removes the cross-tile Macro binding cleanly.
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.project()
            .macro_control(0)
            .map_or(0, |m| m.bindings.len()),
        before_bindings
    );
}

#[test]
fn deck_controls_preserve_follow_exit_kit_grid_sync_mixer_slot_and_target_hovered_tile_radial() {
    let mut app = demo_app();
    let theme = Theme::cadence_dark();

    // 1. Clicking an Arrange lane header preserves active Playhead Follow.
    app.apply(Action::SetFollow { enabled: true }).unwrap();
    let lane_id = app.project().lanes[0].id;
    app.apply_pointer_op(ScoreOp::SelectArrangeLane { lane_id })
        .unwrap();
    assert_eq!(
        app.follow_mode(),
        cadence_core::follow::FollowMode::Active,
        "selecting a vertical Arrange lane header must not suspend horizontal playhead Follow"
    );

    // 2. Clicking a Rack zone bar pill exits Kit Grid back into that zone's circuit view.
    let rack_id = app.project().voice_racks().next().unwrap().id;
    app.open_rack(RackRef::Rack(rack_id)).unwrap();
    app.apply_pointer_op(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(SoundOp::ToggleRackKitGrid),
    )
    .unwrap();
    assert!(app.rack_ui().kit_grid);
    app.apply_pointer_op(
        app.frame_view(&Default::default(), "test")
            .focused_lens_source()
            .unwrap()
            .sound(SoundOp::SelectRackZone(0)),
    )
    .unwrap();
    assert!(
        !app.rack_ui().kit_grid,
        "clicking a Rack Zone Bar pill must exit Kit Grid into the selected zone circuit"
    );

    // 3. Selecting Mixer Insert(N) updates both mixer_slot and status to the exact clicked FX.
    let master = RackRef::Master;
    app.apply(Action::AddEffect {
        rack: master,
        kind: "eq".into(),
    })
    .unwrap();
    app.apply(Action::AddEffect {
        rack: master,
        kind: "limiter".into(),
    })
    .unwrap();
    let last_idx = app.project().master.chain.len() - 1;
    let last_name = app.project().master.chain[last_idx].name.clone();
    app.apply_pointer_op(MixerOp::SelectMixerRack(master))
        .unwrap();
    app.apply_pointer_op(MixerOp::SelectMixerSlot(MixerSlot::Insert(last_idx)))
        .unwrap();
    assert_eq!(app.mixer_ui().slot(), MixerSlot::Insert(last_idx));
    assert!(
        app.status().contains(&last_name),
        "selecting Mixer Insert({last_idx}) must report '{last_name}' in status, got: {}",
        app.status()
    );

    // 4. Hovering an unfocused Pattern tile body and opening Q radial targets that Pattern, not Arrange.
    app.apply_pointer_op(WorkspaceOp::ApplyWorkspacePreset(
        cadence_app::layout::WorkspacePreset::Compose,
    ))
    .unwrap();
    let arrange_tile = app.layout().find_kind(DeckKind::Arrange).expect("Arrange");
    let pattern_tile = app.layout().find_kind(DeckKind::Pattern).expect("Pattern");
    app.apply_pointer_op(WorkspaceOp::FocusTile(arrange_tile))
        .unwrap();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &theme);
    let pat_body = dl
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
            tile: pattern_tile,
            kind: DeckKind::Pattern,
        }))
        .expect("Pattern DeckBody hit");
    let target = click::radial_target_for_hit_with_param(
        pat_body.target,
        pat_body.bounds,
        pat_body.bounds.center(),
        Some(pattern_tile),
        None,
        &frame,
    );
    assert!(
        matches!(
            target,
            Some(
                RadialTarget::PatternStep { .. }
                    | RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern
                    }
            )
        ),
        "Q over an unfocused sibling Pattern tile must resolve Pattern radial, got: {target:?}"
    );
}

#[test]
fn piano_roll_empty_click_add_tile_picker_maximized_pill_and_take_arm_button_work() {
    let mut app = App::new_in_memory(Project::demo(), "lenses-controls.json".into()).unwrap();
    let theme = Theme::cadence_dark();
    let mut ctrl = PointerController::default();

    // 1. Single Left-Click on empty PianoRollBody moves step cursor & pitch anchor.
    app.apply_pointer_op(WorkspaceOp::ApplyWorkspacePreset(
        cadence_app::layout::WorkspacePreset::Compose,
    ))
    .unwrap();
    let pat_tile = app.layout().find_kind(DeckKind::Pattern).expect("Pattern");
    app.apply_pointer_op(WorkspaceOp::FocusTile(pat_tile))
        .unwrap();
    app.set_zoomed(true);
    let f_zoom = snapshot_frame(&app);
    let dl_zoom = build_display_list(&f_zoom, 1440.0, 900.0, 1.0, &theme);

    // Maximized tile header shows clickable [MAXIMIZED] restore pill.
    let max_pill = dl_zoom
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::TileZoomButton(pat_tile)))
        .expect("MAXIMIZED restore pill on zoomed tile header")
        .bounds
        .center();

    let roll_bounds = dl_zoom
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .expect("PianoRollBody hit")
        .bounds;
    let click_x = roll_bounds.x + roll_bounds.w * 0.45;
    let click_y = roll_bounds.y + roll_bounds.h * 0.35;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: click_x,
            y: click_y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_zoom,
        dl_zoom.hits(),
    );
    assert!(
        app.cursor() > 0,
        "single Left-Click on empty PianoRollBody must move step cursor, got {}",
        app.cursor()
    );

    // 2. Clicking [MAXIMIZED] pill restores the split workspace.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: max_pill[0],
            y: max_pill[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_zoom,
        dl_zoom.hits(),
    );
    assert!(
        !app.layout().zoomed(),
        "clicking [MAXIMIZED] must restore split tiles"
    );

    // 3. Clicking top-bar `+ Tile` opens the 8-petal ADD TILE lens picker instead of cloning Pattern.
    let f_split = snapshot_frame(&app);
    let dl_split = build_display_list(&f_split, 1440.0, 900.0, 1.0, &theme);
    let add_btn = dl_split
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::AddTile))
        .expect("top-bar + Tile button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: add_btn[0],
            y: add_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_split,
        dl_split.hits(),
    );
    let f_add = snapshot_frame(&app);
    assert!(
        matches!(
            f_add.overlay,
            Some(OverlayView::Radial(ref r)) if r.title == "ADD TILE" && r.petals.len() == 8
        ),
        "clicking + Tile must open 8-petal ADD TILE picker, got: {:?}",
        f_add.overlay
    );
    app.press_keys(["Esc"]).unwrap();

    // 4. Take deck exposes clickable [● Arm Take] button that toggles take_armed live.
    app.apply_pointer_op(WorkspaceOp::OpenDeck(DeckKind::Take))
        .unwrap();
    let f_take = snapshot_frame(&app);
    let dl_take = build_display_list(&f_take, 1440.0, 900.0, 1.0, &theme);
    let arm_btn = dl_take
        .hits()
        .find_target(HitTarget::Take(TakeHit::ArmToggle))
        .expect("Take deck Arm Take button")
        .bounds
        .center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: arm_btn[0],
            y: arm_btn[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_take,
        dl_take.hits(),
    );
    let f_armed = snapshot_frame(&app);
    let take_view = f_armed
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Take(t) => Some(t),
            _ => None,
        })
        .expect("Take deck view");
    assert!(
        take_view.take_armed,
        "clicking [● Arm Take] must arm Take recording"
    );
}

fn visible_hit_point_in(hits: &HitMap, target: HitTarget) -> [f32; 2] {
    let entry = hits
        .find_target(target)
        .unwrap_or_else(|| panic!("expected hit target {target:?} in HitMap"));
    let anchor = entry.shape.anchor_point();
    if hits.hit_test(anchor[0], anchor[1]).map(|e| e.target) == Some(target) {
        return anchor;
    }
    let min_x = entry.bounds.x.max(entry.clip.x);
    let max_x = entry.bounds.right().min(entry.clip.right());
    let min_y = entry.bounds.y.max(entry.clip.y);
    let max_y = entry.bounds.bottom().min(entry.clip.bottom());
    let w = (max_x - min_x).max(0.0);
    let h = (max_y - min_y).max(0.0);
    for &fy in &[0.06_f32, 0.15, 0.5, 0.25, 0.75, 0.9, 0.02, 0.98] {
        for &fx in &[0.06_f32, 0.2, 0.5, 0.8, 0.12, 0.35, 0.65, 0.94, 0.02] {
            let x = min_x + w * fx;
            let y = min_y + h * fy;
            if hits.hit_test(x, y).map(|e| e.target) == Some(target) {
                return [x, y];
            }
        }
    }
    panic!("hit target {target:?} had no unoccluded point");
}

#[test]
fn mixer_bus_and_master_double_click_opens_sound_rack_chain_and_add_effect_radial() {
    use cadence_core::mixer::RackRole;

    let mut app = demo_app();
    let theme = Theme::cadence_dark();

    let bus_id = app
        .project()
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Bus)
        .expect("demo Bus rack")
        .id;
    let bus_ref = RackRef::Rack(bus_id);

    for (target_rack, fx_kind) in [(bus_ref, "eq"), (RackRef::Master, "limiter")] {
        app.apply(Action::AddEffect {
            rack: target_rack,
            kind: fx_kind.into(),
        })
        .unwrap();
        let fx_id = app
            .project()
            .rack_ref(target_rack)
            .expect("target rack")
            .chain
            .last()
            .expect("added FX device")
            .id;

        // (a) Double-clicking a Bus/Master Mixer strip opens its unified Sound Rack (`Detail::Rack`).
        app.open_deck(DeckKind::Mixer).unwrap();
        app.set_zoomed(true);
        let f_mix = snapshot_frame(&app);
        let dl_mix = build_display_list(&f_mix, 1440.0, 900.0, 1.0, &theme);
        let [sx, sy] = visible_hit_point_in(
            dl_mix.hits(),
            HitTarget::Mixer(MixerHit::Strip(target_rack)),
        );
        let mut ctrl = PointerController::new();
        dispatch_pointer_gesture_on_frame(
            &mut ctrl,
            SyntheticPointerGesture::DoubleClick {
                x: sx,
                y: sy,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_mix,
            1440.0,
            900.0,
            1.0,
        );
        assert_eq!(app.detail(), cadence_app::Detail::Rack(target_rack));
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Rack));

        let f_rack = snapshot_frame(&app);
        let rack_lens = find_rack_view(&f_rack).expect("Bus/Master RackLensView");
        assert_eq!(rack_lens.rack_ref, target_rack);
        assert!(matches!(rack_lens.visual, RackLensVisualView::Bus(_)));

        // (b) Clicking `RackHit::AddChainEffect` opens the `AddRackEffect` radial.
        let dl_rack = build_display_list(&f_rack, 1440.0, 900.0, 1.0, &theme);
        let [add_x, add_y] =
            visible_hit_point_in(dl_rack.hits(), HitTarget::Rack(RackHit::AddChainEffect));
        ctrl = PointerController::new();
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: add_x,
                y: add_y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_rack,
            dl_rack.hits(),
        );
        assert_eq!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::AddRackEffect { rack: target_rack }),
            "clicking RackHit::AddChainEffect on Bus/Master Sound Rack must open AddRackEffect radial"
        );
        app.close_radial();

        // (c) Clicking `RackHit::ChainEffect(id)` focuses that Effect device IN-PLACE inside the Sound Rack.
        let f_after = snapshot_frame(&app);
        let dl_after = build_display_list(&f_after, 1440.0, 900.0, 1.0, &theme);
        let [fx_x, fx_y] = visible_hit_point_in(
            dl_after.hits(),
            HitTarget::Rack(RackHit::ChainEffect(fx_id)),
        );
        ctrl = PointerController::new();
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: fx_x,
                y: fx_y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_after,
            dl_after.hits(),
        );
        assert_eq!(app.detail(), cadence_app::Detail::Rack(target_rack));
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Rack));
        assert_eq!(
            app.rack_chain_focus(target_rack),
            cadence_app::RackChainFocus::Effect(fx_id),
            "clicking RackHit::ChainEffect inside Sound Rack must edit that FX in-place"
        );

        // (d) Clicking `RackHit::AddModulator` opens the `AddRackModulator` radial.
        let f_mod = snapshot_frame(&app);
        let dl_mod = build_display_list(&f_mod, 1440.0, 900.0, 1.0, &theme);
        let [mod_x, mod_y] =
            visible_hit_point_in(dl_mod.hits(), HitTarget::Rack(RackHit::AddModulator));
        ctrl = PointerController::new();
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Click {
                x: mod_x,
                y: mod_y,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_mod,
            dl_mod.hits(),
        );
        assert_eq!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::AddRackModulator { rack: target_rack }),
            "clicking RackHit::AddModulator must open AddRackModulator radial"
        );
        app.close_radial();
    }
}

#[test]
fn normalized_material_output_drags_to_mixer_and_undo_removes_only_the_wire() {
    use cadence_app::layout::WorkspacePreset;
    let mut app = demo_app();
    app.apply_pointer_op(WorkspaceOp::ApplyWorkspacePreset(WorkspacePreset::Mix))
        .unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(WorkspaceOp::SetTileKind {
        tile: score,
        kind: DeckKind::Pattern,
    })
    .unwrap();
    app.apply_pointer_op(MaterialOp::SelectPatternNodeInTile {
        tile: score,
        node_id: 7,
    })
    .unwrap();
    let before = app.project().clone();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1600.0, 1000.0, 1.0, &Theme::cadence_dark());
    let hits = dl.hits();
    let chip = hits
        .find_target(HitTarget::Pattern(PatternHit::StageChip {
            tile: score,
            node_id: 7,
        }))
        .expect("Energy output");
    let [from_x, from_y] = chip.bounds.center();
    let (address, [to_x, to_y]) = hits
        .entries()
        .iter()
        .find_map(|e| {
            let HitTarget::Mixer(MixerHit::Fader(rack)) = e.target else {
                return None;
            };
            let address = ParamRef::Out {
                rack,
                param: OutParam::Gain,
            };
            (app.project().driver(address).is_none() && address.is_automatable())
                .then_some((address, e.bounds.center()))
        })
        .expect("Unbound mixer gain");
    let mut ctrl = PointerController::new();
    let mods = PointerMods::default();
    for event in [
        PointerEvent::ButtonDown {
            x: from_x,
            y: from_y,
            button: PointerButtonKind::Left,
            mods,
        },
        PointerEvent::Move {
            x: to_x,
            y: to_y,
            mods,
        },
        PointerEvent::ButtonUp {
            x: from_x,
            y: from_y,
            button: PointerButtonKind::Left,
            mods,
        },
    ] {
        ctrl.handle_event(event, &mut app, &frame, hits);
    }
    assert_eq!(
        app.project(),
        &before,
        "release off the fader must discard the preview"
    );
    let result = PointerController::new().apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x,
            from_y,
            to_x,
            to_y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 8,
        },
        &mut app,
        &frame,
        hits,
    );
    assert!(result.outcome.changed, "{:?}", app.status());
    assert_eq!(app.project().driver(address).unwrap().node, 7);
    assert!(app
        .apply_pointer_op(ControlOp::BindControl {
            source: BindingSource::Values(8),
            address
        })
        .is_err());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &before);
}

#[test]
fn rack_modulator_wires_require_the_owning_rack_and_reject_duplicates() {
    let mut project = Project::demo();
    let id = project.voice_racks().next().unwrap().id;
    let rack = RackRef::Rack(id);
    project
        .rack_mut(id)
        .unwrap()
        .modulators
        .push(cadence_core::mixer::RackModulator::lfo(1, "Panning"));
    let mut app = App::new_in_memory(project.clone(), "modulator.json".into()).unwrap();
    let bind = |owner| ControlOp::BindControl {
        source: BindingSource::RackMod { rack, id: 1 },
        address: ParamRef::Out {
            rack: owner,
            param: OutParam::Pan,
        },
    };
    assert!(app.apply_pointer_op(bind(RackRef::Master)).is_err());
    app.apply_pointer_op(bind(rack)).unwrap();
    assert_eq!(app.project().rack(id).unwrap().mod_links.len(), 1);
    assert!(app.apply_pointer_op(bind(rack)).is_err());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &project);
}

#[test]
fn compact_material_strip_keeps_selected_stage_and_adjacent_sources_reachable() {
    use cadence_core::material::{Node, NodeBody, TransformOp};
    let mut project = Project::demo();
    let mut main = project.nodes[0].id;
    for id in 8000..8012 {
        project.nodes.push(Node::named(
            id,
            format!("Shift {id}"),
            NodeBody::Apply {
                main,
                op: TransformOp::Shift { steps: 1 },
                side: vec![],
                bypassed: false,
            },
        ));
        main = id;
    }
    let mut app = App::new_in_memory(project, "long-chain.json".into()).unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply_pointer_op(MaterialOp::SelectPatternNodeInTile {
        tile,
        node_id: main,
    })
    .unwrap();
    for scale in [0.85, 1.0, 1.5] {
        let mut frame = snapshot_frame(&app);
        frame.chrome.ui_scale = scale;
        let dl = build_display_list(&frame, 480.0, 860.0, 1.0, &Theme::cadence_dark());
        for node_id in [main, main - 1] {
            assert!(
                dl.hits()
                    .find_target(HitTarget::Pattern(PatternHit::StageChip { tile, node_id }))
                    .is_some(),
                "missing stage {node_id} at {scale}"
            );
        }
        assert!(dl
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::AddStage {
                tile,
                anchor_node: main
            }))
            .is_some());
    }
}

fn note_drag_project() -> (App, u64) {
    use cadence_core::domain::Velocity;
    use cadence_core::material::{NodeBody, NoteEvent};
    let mut app = demo_app();
    app.apply(Action::CreateNode {
        name: Some("Chord Sequence".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![
                NoteEvent::midi(1, 60).with_velocity(Velocity::new(0.4).unwrap()),
                NoteEvent::midi(2, 60).with_velocity(Velocity::new(0.9).unwrap()),
                NoteEvent::midi(4, 67),
            ],
        },
    })
    .unwrap();
    let id = app.selected_node().unwrap();
    app.apply(Action::SelectNode { node: id }).unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();
    (app, id)
}

fn roll_note_positions(app: &App, id: u64) -> Vec<(u32, u8, u8)> {
    let cadence_core::material::NodeBody::Notes { events, .. } =
        &app.project().node(id).unwrap().body
    else {
        panic!("expected notes")
    };
    let mut notes =
        events
            .iter()
            .flat_map(|event| {
                let pitch = |p| app.project().midi_of(p);
                std::iter::once((event.step, pitch(event.pitch), event.velocity.to_midi_u7()))
                    .chain(event.chord.iter().map(move |tone| {
                        (event.step, pitch(tone.pitch), tone.velocity.to_midi_u7())
                    }))
            })
            .collect::<Vec<_>>();
    notes.sort_unstable();
    notes
}

/// The Notes lens under a hand that drags notes through it.
struct NoteDrag {
    app: App,
    id: u64,
    controller: PointerController,
    frame: FrameView,
    drawn: DisplayList,
    height: f32,
    mods: PointerMods,
}

/// What the lens shows: its lowest and highest pitch, and the height of a row.
type Rows = (u8, u8, f32);

impl NoteDrag {
    /// A 16-step phrase in D minor with these `(step, pitch)` notes.
    fn new(notes: &[(u32, u8)], zoom: f32, scroll: isize) -> Self {
        Self::in_window(900.0, notes, zoom, scroll)
    }

    fn in_window(height: f32, notes: &[(u32, u8)], zoom: f32, scroll: isize) -> Self {
        use cadence_core::material::{NodeBody, NoteEvent};
        let mut project = Project::empty();
        project.root_midi = 62;
        project.scale = vec![0, 2, 3, 5, 7, 8, 10];
        let mut app = App::new_in_memory(project, "drag.json".into()).unwrap();
        app.apply(Action::CreateNode {
            name: Some("Phrase".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: notes
                    .iter()
                    .map(|&(step, midi)| NoteEvent::midi(step, midi))
                    .collect(),
            },
        })
        .unwrap();
        let id = app.selected_node().unwrap();
        app.apply(Action::SelectNode { node: id }).unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        app.set_zoomed(true);
        app.apply_pointer_op(ViewportOp::ZoomDeckVertical {
            deck: DeckKind::Pattern,
            factor: zoom,
        })
        .unwrap();
        app.scroll_deck(DeckKind::Pattern, 0.0, scroll as f32);
        let (frame, drawn) = Self::draw(&app, height);
        Self {
            app,
            id,
            controller: PointerController::new(),
            frame,
            drawn,
            height,
            mods: PointerMods::default(),
        }
    }

    fn draw(app: &App, height: f32) -> (FrameView, DisplayList) {
        let frame = snapshot_frame(app);
        let drawn = build_display_list(&frame, 1440.0, height, 1.0, &Theme::cadence_dark());
        (frame, drawn)
    }

    fn redraw(&mut self) {
        (self.frame, self.drawn) = Self::draw(&self.app, self.height);
        self.controller
            .sync_hover_with_app(&mut self.app, &self.frame, self.drawn.hits());
    }

    fn key(&mut self, key: &str) {
        self.app.press_keys([key]).unwrap();
        self.redraw();
    }

    fn send(&mut self, event: PointerEvent) {
        self.controller
            .handle_event(event, &mut self.app, &self.frame, self.drawn.hits());
    }

    fn press(&mut self, step: usize, pitch: u8) -> [f32; 2] {
        let at = self
            .drawn
            .hits()
            .entries()
            .iter()
            .find(|entry| {
                matches!(entry.target, HitTarget::Pattern(PatternHit::NoteBar { step: s, midi, .. })
                    if (s, midi) == (step, pitch))
            })
            .unwrap()
            .bounds
            .center();
        self.button(at, true);
        self.redraw();
        at
    }

    fn button(&mut self, [x, y]: [f32; 2], down: bool) {
        let (button, mods) = (PointerButtonKind::Left, self.mods);
        self.send(if down {
            PointerEvent::ButtonDown { x, y, button, mods }
        } else {
            PointerEvent::ButtonUp { x, y, button, mods }
        });
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.send(PointerEvent::Move {
            x,
            y,
            mods: self.mods,
        });
    }

    fn roll(&self) -> Rect {
        self.drawn
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
            .unwrap()
            .bounds
    }

    fn layout(&self) -> crate::decks::pattern::PianoRollPitchLayout {
        let (frame, drawn) = Self::draw(&self.app, self.height);
        let roll = drawn
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
            .unwrap()
            .bounds;
        let (zoom, scroll) = pattern_slot_zoom_scroll(&frame, None);
        let view = find_pattern_view(&frame).unwrap();
        crate::decks::pattern::PianoRollPitchLayout::from_view(roll, view, zoom, scroll).unwrap()
    }

    fn rows(&self) -> Rows {
        let layout = self.layout();
        let roll = self.roll();
        (
            layout.midi_at_y(roll.bottom()),
            layout.midi_at_y(roll.y),
            layout.row_h,
        )
    }

    fn pitches(&self) -> Vec<u8> {
        roll_note_positions(&self.app, self.id)
            .into_iter()
            .map(|(_, midi, _)| midi)
            .collect()
    }
}

#[test]
fn a_note_dragged_past_the_edge_scrolls_the_lens_and_keeps_the_rows_the_same_size() {
    for zoom in [1.0, 1.6, 2.0] {
        for scroll in [0, -2, 3] {
            // The window can receive several moves before it draws the next frame.
            for moves_per_frame in [1, 3] {
                let case = (zoom, scroll, moves_per_frame);
                let mut drag = NoteDrag::new(&[(0, 60)], zoom, scroll);
                let start = drag.rows();
                let row_h = start.2;
                let roll = drag.roll();
                let [x, y] = drag.press(0, 60);
                assert_eq!(drag.rows(), start, "{case:?} press");

                let mut moves = 0;
                let mut go = |drag: &mut NoteDrag, y: f32| {
                    for _ in 0..3 {
                        drag.move_to(x, y);
                        moves += 1;
                        if moves % moves_per_frame == 0 {
                            drag.redraw();
                        }
                    }
                    (drag.pitches()[0], drag.rows())
                };

                assert_eq!(go(&mut drag, y - row_h), (61, start), "{case:?} inside");
                let mut last = start.1;
                for past in 1..=9 {
                    let y = roll.y - (past as f32 - 0.5) * row_h;
                    let (pitch, rows) = go(&mut drag, y);
                    assert_eq!(pitch, last + 1, "{case:?} up {past}");
                    assert_eq!((rows.1, rows.2), (pitch, row_h), "{case:?} up {past}");
                    last = pitch;
                }
                assert_eq!(go(&mut drag, y + row_h), (59, start), "{case:?} back");

                for past in 1..=9 {
                    let y = roll.bottom() + (past as f32 - 0.5) * row_h;
                    let (pitch, rows) = go(&mut drag, y);
                    assert_eq!(pitch, start.0 - past, "{case:?} down {past}");
                    assert_eq!(rows.2, row_h, "{case:?} down {past}");
                    let layout = drag.layout();
                    let bottom = layout.y_for_midi(pitch) + row_h;
                    assert!(
                        bottom <= roll.bottom() + 0.5 && bottom > roll.bottom() - row_h - 0.5,
                        "{case:?} down {past}: the note shows whole, in the last row"
                    );
                }
                assert_eq!(go(&mut drag, roll.y - 500.0 * row_h).0, 127, "{case:?}");
                assert_eq!(drag.rows().1, 127, "{case:?}");
                assert_eq!(
                    go(&mut drag, roll.bottom() + 500.0 * row_h).0,
                    0,
                    "{case:?}"
                );
                assert_eq!(go(&mut drag, y), (60, start), "{case:?} home");
            }
        }
    }
}

#[test]
fn a_note_dragged_sideways_keeps_its_pitch_when_the_lens_shows_only_some_of_the_rows() {
    let mut drag = NoteDrag::new(&[(0, 60), (4, 66), (8, 84)], 2.0, 0);
    let start = drag.rows();
    // Clicking the note first leaves it in the same place for the next press.
    let at = drag.press(4, 66);
    drag.button(at, false);
    drag.redraw();
    assert_eq!(drag.rows(), start);
    let [x, y] = drag.press(4, 66);
    assert_eq!([x, y], at);
    for dx in [8.0, 90.0, 180.0] {
        drag.move_to(x + dx, y);
        drag.redraw();
        assert_eq!(drag.pitches(), [60, 66, 84]);
        assert_eq!(drag.rows(), start);
    }
}

#[test]
fn a_wheel_turned_during_a_note_drag_leaves_the_note_under_the_hand() {
    let mut drag = NoteDrag::new(&[(0, 60)], 1.6, 0);
    let roll = drag.roll();
    let [x, y] = drag.press(0, 60);
    drag.move_to(x, roll.y - 40.0);
    drag.move_to(x, y - 1.0);
    drag.redraw();
    let mods = drag.mods;
    drag.send(PointerEvent::Wheel {
        x,
        y,
        delta_x: 0.0,
        delta_y: 3.0,
        mods,
    });
    let turned = drag.rows();
    drag.move_to(x, y);
    drag.redraw();
    assert_eq!(drag.rows(), turned);
    assert_eq!(drag.pitches()[0], drag.layout().midi_at_y(y));
    assert_ne!(drag.pitches()[0], 60);
}

#[test]
fn framing_the_lens_during_a_note_drag_leaves_the_note_under_the_hand() {
    for key in ["f", "Ctrl+0"] {
        let mut drag = NoteDrag::new(&[(0, 60), (4, 64)], 1.6, 0);
        let roll = drag.roll();
        let [x, _] = drag.press(0, 60);
        drag.move_to(x, roll.y - 300.0);
        drag.redraw();
        assert_ne!(drag.app.pattern_pitch_scroll(), 0);
        drag.key(key);
        assert_eq!(drag.app.pattern_pitch_scroll(), 0, "{key}");
        let framed = drag.rows();
        let y = roll.y + roll.h * 0.4;
        drag.move_to(x, y);
        drag.redraw();
        assert_eq!(drag.rows(), framed, "{key}");
        assert_eq!(drag.pitches()[0], drag.layout().midi_at_y(y), "{key}");
    }
}

#[test]
fn a_note_dragged_down_from_a_lens_scrolled_beyond_the_highest_pitch_brings_it_along() {
    let mut drag = NoteDrag::new(&[(0, 120)], 1.6, -60);
    let (bottom, _, row_h) = drag.rows();
    let roll = drag.roll();
    let [x, _] = drag.press(0, 120);
    drag.move_to(x, roll.bottom() + 0.5 * row_h);
    drag.redraw();
    let pitch = drag.pitches()[0];
    assert_eq!(pitch, bottom - 1);
    assert!(drag.layout().shown.shows(pitch));
}

#[test]
fn undoing_a_note_drag_shows_the_note_in_a_lens_too_short_for_every_row() {
    let mut drag = NoteDrag::in_window(420.0, &[(0, 66), (4, 24), (8, 108)], 1.0, 0);
    let [x, y] = drag.press(0, 66);
    let (bottom, top, row_h) = drag.rows();
    drag.move_to(x, y - 2.0 * row_h);
    drag.button([x, y - 2.0 * row_h], false);
    drag.redraw();
    assert_eq!(drag.pitches(), [68, 24, 108]);
    // Half a lens away: gone from view, though still among all the pitches the phrase spans.
    drag.app
        .scroll_deck(DeckKind::Pattern, 0.0, f32::from(top - bottom) / 2.0 + 4.0);
    drag.redraw();
    let shown = |drag: &NoteDrag, pitch| drag.layout().shown.shows(pitch);
    assert!(!shown(&drag, 66) && !shown(&drag, 68), "{:?}", drag.rows());
    drag.key("Ctrl+z");
    assert_eq!(drag.pitches(), [66, 24, 108]);
    assert!(shown(&drag, 66), "{:?}", drag.rows());
}

#[test]
fn a_group_or_a_copy_dragged_past_the_edge_moves_together_and_stays_visible() {
    for copy in [false, true] {
        let mut drag = NoteDrag::new(&[(0, 60), (2, 64)], 1.6, 0);
        drag.app
            .apply_pointer_op(MaterialOp::MarqueeSelectPatternNotes {
                start_step: 0,
                end_step: 3,
                min_midi: 58,
                max_midi: 66,
            })
            .unwrap();
        drag.redraw();
        let (_, top, row_h) = drag.rows();
        let roll = drag.roll();
        drag.mods.alt = copy;
        let [x, y] = drag.press(0, 60);
        drag.move_to(x, y - row_h);
        let at = roll.y - 2.5 * row_h;
        drag.move_to(x, at);
        drag.redraw();
        let hand = top + 3;
        assert_eq!(drag.rows().1, hand);
        if copy {
            assert_eq!(drag.pitches(), [60, 64], "a copy lands when it is dropped");
            let theme = Theme::cadence_dark();
            let (_, ghosts) = drag
                .controller
                .active_duplicate_ghost_rects(&drag.drawn, &theme)
                .unwrap();
            let [_, ghost_y] = ghosts[0].center();
            assert_eq!(drag.layout().midi_at_y(ghost_y), hand);
        } else {
            assert_eq!(drag.pitches(), [hand, hand + 4]);
        }
        // The whole group stops when its highest note runs out of pitches.
        drag.move_to(x, roll.y - 500.0 * row_h);
        drag.redraw();
        drag.button([x, roll.y - 500.0 * row_h], false);
        let mut pitches = drag.pitches();
        pitches.sort_unstable();
        let expected: &[u8] = if copy {
            &[60, 64, 123, 127]
        } else {
            &[123, 127]
        };
        assert_eq!(pitches, expected);
        drag.app.apply(Action::Undo).unwrap();
        assert_eq!(drag.pitches(), [60, 64]);
    }
}

#[test]
fn piano_roll_drag_crosses_occupied_pitches_without_losing_or_picking_up_notes() {
    for group in [false, true] {
        let (mut app, id) = note_drag_project();
        app.set_zoomed(true);
        if group {
            // Select two notes, keeping the stationary step 1 note outside the box.
            app.apply_pointer_op(MaterialOp::MarqueeSelectPatternNotes {
                start_step: 2,
                end_step: 4,
                min_midi: 60,
                max_midi: 67,
            })
            .unwrap();
        }
        let original = app.project().clone();
        let frame = snapshot_frame(&app);
        let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &Theme::cadence_dark());
        let roll = dl
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
            .unwrap()
            .bounds;
        let width = roll.w / find_pattern_view(&frame).unwrap().page_steps as f32;
        let source = if group { 2 } else { 1 };
        let hit = dl.hits().entries().iter().find(|e| {
            matches!(e.target, HitTarget::Pattern(PatternHit::NoteBar{step,midi:60,..}) if step == source)
        }).unwrap();
        let [start, y] = hit.bounds.center();
        let mut controller = PointerController::new();
        let mut send = |app: &mut App, event: PointerEvent| {
            controller.handle_event(event, app, &frame, dl.hits());
        };
        let mods = PointerMods::default();
        let button = PointerButtonKind::Left;
        send(
            &mut app,
            PointerEvent::ButtonDown {
                x: start,
                y,
                button,
                mods,
            },
        );
        let direction = if group { -1.0 } else { 1.0 };
        let blocked = start + direction * width;
        let free = start + 2.0 * direction * width;
        send(
            &mut app,
            PointerEvent::Move {
                x: blocked,
                y,
                mods,
            },
        );
        assert_eq!(
            app.project(),
            &original,
            "occupied destination must preserve all pitches"
        );
        for x in [free, blocked, start, blocked, free] {
            send(&mut app, PointerEvent::Move { x, y, mods });
        }
        send(
            &mut app,
            PointerEvent::ButtonUp {
                x: free,
                y,
                button,
                mods,
            },
        );
        let expected = if group {
            vec![(0, 60, 114), (1, 60, 51), (2, 67, 102)]
        } else {
            vec![(2, 60, 114), (3, 60, 51), (4, 67, 102)]
        };
        assert_eq!(roll_note_positions(&app, id), expected);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &original);
    }
}

#[test]
fn piano_roll_drag_uses_the_pressed_tile_when_two_pattern_lenses_are_visible() {
    let (mut app, id) = note_drag_project();
    let primary = snapshot_frame(&app).focused;
    app.apply_pointer_op(WorkspaceOp::ToggleTilePin(primary))
        .unwrap();
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: primary,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Pattern),
    })
    .unwrap();
    let sibling = snapshot_frame(&app).focused;
    app.apply_pointer_op(MaterialOp::SelectPatternNodeInTile {
        tile: sibling,
        node_id: id,
    })
    .unwrap();
    app.apply_pointer_op(ViewportOp::ZoomDeckHorizontal {
        anchor: None,
        deck: DeckKind::Pattern,
        factor: 2.0,
    })
    .unwrap();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 2200.0, 1400.0, 1.0, &Theme::cadence_dark());
    let rolls: Vec<_> = dl
        .hits()
        .entries()
        .iter()
        .filter(|e| e.target == HitTarget::Pattern(PatternHit::PianoRollBody))
        .map(|e| e.bounds)
        .collect();
    assert_eq!(rolls.len(), 2);
    let body = rolls[0];
    let note = dl
        .hits()
        .entries()
        .iter()
        .find(|e| {
            matches!(
                e.target,
                HitTarget::Pattern(PatternHit::NoteBar {
                    step: 1,
                    midi: 60,
                    ..
                })
            ) && !e.bounds.intersect(body).is_empty()
        })
        .unwrap();
    let [x, y] = note.bounds.center();
    let tile = resolve_tile_at(x, y, note.target, &frame, dl.hits()).unwrap();
    let width = body.w
        / find_pattern_view_for_tile(&frame, Some(tile))
            .unwrap()
            .page_steps as f32;
    let mut ctrl = PointerController::new();
    let drag = |ctrl: &mut PointerController, app: &mut App, shift: bool| {
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: x,
                from_y: y,
                to_x: x + 2.0 * width,
                to_y: y,
                button: PointerButtonKind::Left,
                mods: PointerMods {
                    shift,
                    ..Default::default()
                },
                steps: 3,
            },
            app,
            &frame,
            dl.hits(),
        );
    };
    drag(&mut ctrl, &mut app, false);
    assert_eq!(
        roll_note_positions(&app, id),
        vec![(2, 60, 114), (3, 60, 51), (4, 67, 102)]
    );
    app.apply(Action::Undo).unwrap();
    drag(&mut ctrl, &mut app, true);
    assert_eq!(
        app.pattern_selection()
            .selected_notes
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![(1, 60), (2, 60)]
    );
}

#[test]
fn piano_roll_drag_preserves_the_stationary_tone_when_crossing_a_chord() {
    use cadence_core::domain::Velocity;
    use cadence_core::material::NoteEvent;
    use cadence_core::music::{ChordTone, Pitch};
    let (mut app, id) = note_drag_project();
    app.apply(Action::SetNote {
        node: id,
        step: 1,
        events: vec![NoteEvent::midi(1, 60)
            .with_velocity(Velocity::new(0.4).unwrap())
            .with_chord(vec![ChordTone {
                pitch: Pitch::Midi(61),
                velocity: Velocity::new(0.9).unwrap(),
                gate: Default::default(),
            }])],
    })
    .unwrap();
    app.set_zoomed(true);
    let original = app.project().clone();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &Theme::cadence_dark());
    let note_position = |wanted| {
        dl.hits().entries().iter().find(|entry| {
        matches!(entry.target, HitTarget::Pattern(PatternHit::NoteBar{step:1,midi,..}) if midi==wanted)
    }).unwrap().bounds.center()
    };
    let [x, start] = note_position(60);
    let [_, occupied] = note_position(61);
    let mut controller = PointerController::new();
    controller.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: x,
            from_y: start,
            to_x: x,
            to_y: occupied + (occupied - start),
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 2,
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(
        roll_note_positions(&app, id),
        vec![(1, 61, 114), (1, 62, 51), (2, 60, 114), (4, 67, 102)]
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn piano_roll_drag_and_duplicate_target_the_later_hit_of_a_repeated_pitch() {
    use cadence_core::domain::{NoteGate, Velocity};
    use cadence_core::material::{NodeBody, NoteEvent};

    let (mut app, id) = note_drag_project();
    let hit = |offset, velocity| {
        NoteEvent::midi(1, 60)
            .with_offset(offset)
            .with_gate(NoteGate::new(0.25).unwrap())
            .with_velocity(Velocity::new(velocity).unwrap())
    };
    app.apply(Action::SetNote {
        node: id,
        step: 1,
        events: vec![hit(0.0, 0.4), hit(0.5, 0.7)],
    })
    .unwrap();
    app.set_zoomed(true);
    let original = app.project().clone();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 2200.0, 1200.0, 1.0, &Theme::cadence_dark());
    let target = |voice| {
        HitTarget::Pattern(PatternHit::NoteBar {
            step: 1,
            midi: 60,
            voice,
        })
    };
    let [first_x, _] = dl.hits().find_target(target(0)).unwrap().bounds.center();
    let [x, y] = dl
        .hits()
        .find_target(target(1))
        .expect("second onset needs a separate hit")
        .bounds
        .center();
    assert!(x > first_x);
    let roll = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .unwrap()
        .bounds;
    let width = roll.w / find_pattern_view(&frame).unwrap().page_steps as f32;
    let onsets = |app: &App| {
        let NodeBody::Notes { events, .. } = &app.project().node(id).unwrap().body else {
            panic!("expected notes")
        };
        events
            .iter()
            .filter(|e| app.project().midi_of(e.pitch) == 60)
            .map(|e| (e.step, e.offset, e.velocity.as_f32()))
            .collect::<Vec<_>>()
    };
    let drag = |app: &mut App, start: [f32; 2], distance: f32, alt: bool| {
        let frame = snapshot_frame(app);
        let dl = build_display_list(&frame, 2200.0, 1200.0, 1.0, &Theme::cadence_dark());
        PointerController::new().apply_synthetic_gesture(
            SyntheticPointerGesture::Drag {
                from_x: start[0],
                from_y: start[1],
                to_x: start[0] + distance,
                to_y: start[1],
                button: PointerButtonKind::Left,
                mods: PointerMods {
                    alt,
                    ..Default::default()
                },
                steps: 4,
            },
            app,
            &frame,
            dl.hits(),
        );
    };
    for duplicate in [false, true] {
        // Step 2 already holds C4 at onset zero. Its voice index is unrelated to
        // the half-step hit moving through the same pitch on the way to step 3.
        drag(&mut app, [x, y], 2.0 * width, duplicate);
        let mut expected = vec![(1, 0.0, 0.4), (2, 0.0, 0.9), (3, 0.5, 0.7)];
        if duplicate {
            expected.insert(1, (1, 0.5, 0.7));
        }
        assert_eq!(onsets(&app), expected);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &original);
    }
    let edge = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::NoteResizeRight {
            step: 1,
            voice: 1,
            midi: 60,
        }))
        .unwrap()
        .bounds
        .center();
    drag(&mut app, edge, width * 0.5, false);
    let NodeBody::Notes { events, .. } = &app.project().node(id).unwrap().body else {
        panic!("expected notes")
    };
    let lengths = events
        .iter()
        .filter(|e| e.step == 1)
        .map(|e| e.gate.as_f32())
        .collect::<Vec<_>>();
    assert_eq!(lengths, [0.25, 0.75]);
    app.apply(Action::Undo).unwrap();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 2200.0, 1200.0, 1.0, &Theme::cadence_dark());
    PointerController::new().apply_synthetic_gesture(
        SyntheticPointerGesture::DoubleClick {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(onsets(&app), vec![(1, 0.0, 0.4), (2, 0.0, 0.9)]);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &original);
}

#[test]
fn shift_marquee_then_dragging_one_gate_resizes_the_selection_and_undoes_once() {
    use cadence_core::material::NodeBody;
    let (mut app, id) = note_drag_project();
    app.set_zoomed(true);
    for (step, gate) in [(1, 0.5), (2, 1.5)] {
        app.apply_pointer_op(DragOp::SetPatternNoteGate {
            step,
            voice: 0,
            gate,
        })
        .unwrap();
    }
    let before = app.project().clone();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &Theme::cadence_dark());
    let roll = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .unwrap()
        .bounds;
    let width = roll.w / find_pattern_view(&frame).unwrap().page_steps as f32;
    let y = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::NoteBar {
            step: 1,
            voice: 0,
            midi: 60,
        }))
        .unwrap()
        .bounds
        .center()[1];
    let mut ctrl = PointerController::new();
    let drag = |from_x, from_y, to_x, to_y, shift| SyntheticPointerGesture::Drag {
        from_x,
        from_y,
        to_x,
        to_y,
        button: PointerButtonKind::Left,
        mods: PointerMods {
            shift,
            ..PointerMods::default()
        },
        steps: 8,
    };
    ctrl.apply_synthetic_gesture(
        drag(roll.x + width * 0.75, y, roll.x + width * 2.25, y, true),
        &mut app,
        &frame,
        dl.hits(),
    );
    let frame = snapshot_frame(&app);
    assert_eq!(
        find_pattern_view(&frame).unwrap().selected_notes,
        [(1, 60), (2, 60)]
    );
    let dl = build_display_list(&frame, 1440.0, 900.0, 1.0, &Theme::cadence_dark());
    let [x, y] = visible_hit_point_in(
        dl.hits(),
        HitTarget::Pattern(PatternHit::NoteResizeRight {
            step: 2,
            voice: 0,
            midi: 60,
        }),
    );
    ctrl.apply_synthetic_gesture(
        drag(x, y, x + width * 0.5, y, false),
        &mut app,
        &frame,
        dl.hits(),
    );
    let NodeBody::Notes { events, .. } = &app.project().node(id).unwrap().body else {
        panic!("expected Notes")
    };
    let gates = events.iter().map(|e| e.gate.as_f32()).collect::<Vec<_>>();
    assert_eq!(
        gates,
        [1.0, 2.0, cadence_app::view::NoteGate::DEFAULT.as_f32()]
    );
    assert_eq!(
        find_pattern_view(&snapshot_frame(&app))
            .unwrap()
            .selected_notes,
        [(1, 60), (2, 60)]
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &before);
}

#[test]
fn device_readout_opens_audio_and_number_keys_select_lenses_without_replacing_the_layout() {
    let mut project = Project::demo();
    project.racks.push(cadence_core::mixer::Rack::voice(
        99001,
        "Sampler",
        cadence_core::rack::RackPatch::default_sampler(),
    ));
    let mut app = App::new_in_memory(project, "direct-lenses.json".into()).unwrap();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1200., 800., 1., &Theme::cadence_dark());
    let [x, y] = visible_hit_point_in(dl.hits(), HitTarget::Chrome(ChromeHit::AudioDevices));
    PointerController::new().apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert!(snapshot_frame(&app).decks.iter().any(|d| d.focused && matches!(&d.view,DeckView::Midi(devices) if devices.active_tab==cadence_app::view::DevicesTab::Audio)));
    app.press_keys(["z", "d", "1"]).unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    let working = app.layout().find_kind(DeckKind::Pattern).unwrap();
    for (key, lens) in [
        ("1", DeckKind::Arrange),
        ("2", DeckKind::Pattern),
        ("3", DeckKind::Rack),
        ("4", DeckKind::Mixer),
        ("5", DeckKind::Sample),
    ] {
        app.press_keys([key]).unwrap();
        assert_eq!(
            app.focused_deck_kind(),
            Some(lens),
            "{key}: {}",
            app.status()
        );
        assert_eq!(app.layout().tile_count(), 2);
        assert_eq!(app.layout().find_kind(DeckKind::Arrange), Some(score));
        if key != "1" {
            assert_eq!(app.layout().focus(), working);
        }
    }
}

#[test]
fn pinch_and_pan_change_only_the_hovered_score_in_a_pair_of_pinned_scores() {
    let mut app = demo_app();
    let first = app.layout().find_kind(DeckKind::Arrange).unwrap();
    app.apply_pointer_op(WorkspaceOp::SplitTile {
        tile: first,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Arrange),
    })
    .unwrap();
    let second = app.layout().focus();
    assert_ne!(first, second);
    if !app.layout().is_pinned(second) {
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(second))
            .unwrap();
    }
    let mut ctrl = PointerController::new();
    let mut gesture = |app: &mut App, mode: usize| {
        let frame = snapshot_frame(app);
        let dl = build_display_list(&frame, 1440., 960., 1., &Theme::cadence_dark());
        let [x, y] = dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
                tile: first,
                kind: DeckKind::Arrange,
            }))
            .unwrap()
            .bounds
            .center();
        let mods = PointerMods::default();
        let action = match mode {
            0 => SyntheticPointerGesture::Pinch {
                x,
                y,
                delta: 1.,
                mods,
            },
            1 => SyntheticPointerGesture::Wheel {
                x,
                y,
                delta_x: 0.,
                delta_y: 2.,
                mods: PointerMods { alt: true, ..mods },
            },
            _ => SyntheticPointerGesture::Wheel {
                x,
                y,
                delta_x: -3.,
                delta_y: 0.,
                mods,
            },
        };
        ctrl.apply_synthetic_gesture(action, app, &frame, dl.hits());
    };
    for i in 0..3 {
        gesture(&mut app, i);
    }
    assert_eq!(app.layout().focus(), second);
    let frame = snapshot_frame(&app);
    let left = find_arrange_view_for_tile(&frame, Some(first)).unwrap();
    let right = find_arrange_view_for_tile(&frame, Some(second)).unwrap();
    assert!(
        left.zoom > 1. && left.vertical_zoom > 1. && left.page_start_step > 0,
        "{} {} {}",
        left.zoom,
        left.vertical_zoom,
        left.page_start_step
    );
    assert_eq!(
        (right.zoom, right.vertical_zoom, right.page_start_step),
        (1., 1., 0)
    );
}

#[test]
fn promoted_group_moves_stop_on_resize_and_remain_one_undo() {
    let (mut app, _) = note_drag_project();
    app.set_zoomed(true);
    app.apply_pointer_op(MaterialOp::MarqueeSelectPatternNotes {
        start_step: 1,
        end_step: 2,
        min_midi: 60,
        max_midi: 60,
    })
    .unwrap();
    let initial = app.project().clone();
    let mut pointer = PointerController::new();
    let theme = Theme::cadence_dark();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440., 900., 1., &theme);
    let hit = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::NoteBar {
            step: 1,
            midi: 60,
            voice: 0,
        }))
        .unwrap();
    let [x, y] = hit.bounds.center();
    let width = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .unwrap()
        .bounds
        .w
        / find_pattern_view(&frame).unwrap().page_steps as f32;
    let mods = PointerMods::default();
    let button = PointerButtonKind::Left;
    pointer.handle_event(
        PointerEvent::ButtonDown { x, y, button, mods },
        &mut app,
        &frame,
        dl.hits(),
    );
    for steps in [2., 3.] {
        let current = snapshot_frame(&app);
        let display = build_display_list(&current, 1440., 900., 1., &theme);
        pointer.handle_event(
            PointerEvent::Move {
                x: x + width * steps,
                y,
                mods,
            },
            &mut app,
            &current,
            display.hits(),
        );
    }
    assert_eq!(app.pointer_drag_session().edits_committed(), 2);
    assert_ne!(app.project(), &initial);
    let moved = app.project().clone();
    let current = snapshot_frame(&app);
    let resized = build_display_list(&current, 1000., 900., 1., &theme);
    pointer.handle_event(
        PointerEvent::Move {
            x: x + width * 6.,
            y,
            mods,
        },
        &mut app,
        &current,
        resized.hits(),
    );
    assert!(!app.pointer_drag_session().is_active());
    assert!(!pointer.is_dragging());
    assert_eq!(app.project(), &moved);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project(), &initial);
}

#[test]
fn releasing_a_duplicate_after_replacing_the_score_cannot_edit_the_new_tile() {
    let mut app = demo_app();
    app.set_zoomed(true);
    let theme = Theme::cadence_dark();
    let frame = snapshot_frame(&app);
    let dl = build_display_list(&frame, 1440., 900., 1., &theme);
    let hit = dl
        .hits()
        .entries()
        .iter()
        .find(|hit| matches!(hit.target, HitTarget::Arrange(ArrangeHit::Placement { .. })))
        .unwrap();
    let [x, y] = hit.bounds.center();
    let mods = PointerMods {
        alt: true,
        ..Default::default()
    };
    let button = PointerButtonKind::Left;
    let mut pointer = PointerController::new();
    let initial = app.project().clone();
    pointer.handle_event(
        PointerEvent::ButtonDown { x, y, button, mods },
        &mut app,
        &frame,
        dl.hits(),
    );
    pointer.handle_event(
        PointerEvent::Move {
            x: x + 200.,
            y,
            mods,
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert!(pointer.is_dragging());
    app.apply_pointer_op(WorkspaceOp::SetTileKind {
        tile: frame.focused,
        kind: DeckKind::Bank,
    })
    .unwrap();
    let current = snapshot_frame(&app);
    let display = build_display_list(&current, 1440., 900., 1., &theme);
    pointer.handle_event(
        PointerEvent::ButtonUp {
            x: x + 200.,
            y,
            button,
            mods,
        },
        &mut app,
        &current,
        display.hits(),
    );
    assert!(!pointer.is_dragging());
    assert_eq!(app.project(), &initial);
}
