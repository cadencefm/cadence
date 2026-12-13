use super::*;

const WIDTH: f32 = 1440.0;
const HEIGHT: f32 = 900.0;

fn scene(app: &App) -> (FrameView, DisplayList) {
    let frame = snapshot_frame(app);
    let dl = build_display_list(
        &frame,
        WIDTH,
        HEIGHT,
        1.0,
        &Theme::from_id(frame.chrome.theme),
    );
    (frame, dl)
}

fn center(dl: &DisplayList, target: OverlayHit) -> [f32; 2] {
    dl.hits()
        .find_target(HitTarget::Overlay(target))
        .unwrap()
        .bounds
        .center()
}

fn click_at(
    ctrl: &mut PointerController,
    app: &mut App,
    now: Instant,
    frame: &FrameView,
    dl: &DisplayList,
    [x, y]: [f32; 2],
) {
    let button = PointerButtonKind::Left;
    let mods = PointerMods::default();
    for event in [
        PointerEvent::ButtonDown { x, y, button, mods },
        PointerEvent::ButtonUp { x, y, button, mods },
    ] {
        ctrl.handle_event_at(now, event, app, frame, dl.hits());
    }
}

fn presets() -> App {
    let mut app = demo_app();
    let rack = app.document().project().voice_racks().next().unwrap().id;
    app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    app
}

#[test]
fn double_click_resolves_the_previewed_preset_again_on_the_second_frame() {
    let mut app = presets();
    let (frame, dl) = scene(&app);
    let row = usize::from(
        app.projection(&Default::default())
            .preset_browser()
            .unwrap()
            .cursor
            == 0,
    );
    let [x, y] = center(&dl, OverlayHit::Row(row));
    dispatch_pointer_gesture_on_frame(
        &mut PointerController::new(),
        SyntheticPointerGesture::DoubleClick {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        WIDTH,
        HEIGHT,
        1.0,
    );
    assert!(app
        .projection(&Default::default())
        .preset_browser()
        .is_none());
}

#[test]
fn changing_the_filter_or_reopening_identical_presets_interrupts_a_double_click() {
    for reopen in [false, true] {
        let mut app = presets();
        let revision = app.document().revision();
        let (first, dl) = scene(&app);
        let start = Instant::now();
        let pos = center(&dl, OverlayHit::Row(0));
        let mut ctrl = PointerController::new();
        click_at(&mut ctrl, &mut app, start, &first, &dl, pos);
        let original = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        if reopen {
            app.studio(cadence_app::StudioCommand::BrowsePresets(
                app.editor()
                    .workspace()
                    .active_voice_rack(app.document().project()),
            ))
            .unwrap();
        } else {
            app.press_keys(["/", "s"]).unwrap();
        }
        let current = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        assert!(!current.items.is_empty());
        if reopen {
            assert_eq!(original.items[0].name, current.items[0].name);
        } else {
            assert_eq!(current.query, "s");
        }
        let (second, next_dl) = scene(&app);
        assert_eq!(
            next_dl.hits().hit_test(pos[0], pos[1]).unwrap().target,
            HitTarget::Overlay(OverlayHit::Row(0))
        );
        click_at(
            &mut ctrl,
            &mut app,
            start + Duration::from_millis(40),
            &second,
            &next_dl,
            pos,
        );
        let still_open = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        assert_eq!(app.document().revision(), revision);
        assert_eq!(still_open.cursor, current.cursor);
        assert_eq!(still_open.live_preview_name, current.live_preview_name);
    }
}

#[test]
fn stale_palette_clicks_are_rejected_at_paint_press_and_release() {
    let mut app = demo_app();
    let mut ctrl = PointerController::new();
    let start = Instant::now();
    app.studio(cadence_app::StudioCommand::OpenPalette).unwrap();
    app.press_keys([cadence_app::KeyStep::text("mix")]).unwrap();
    let (first, dl) = scene(&app);
    let [x, y] = center(&dl, OverlayHit::Row(0));
    let button = PointerButtonKind::Left;
    let mods = PointerMods::default();
    ctrl.handle_event_at(
        start,
        PointerEvent::ButtonDown { x, y, button, mods },
        &mut app,
        &first,
        dl.hits(),
    );
    app.studio(cadence_app::StudioCommand::OpenPalette).unwrap();
    app.press_keys([cadence_app::KeyStep::text("mix")]).unwrap();
    let (second, fresh) = scene(&app);
    ctrl.handle_event_at(
        start,
        PointerEvent::ButtonUp { x, y, button, mods },
        &mut app,
        &second,
        fresh.hits(),
    );
    assert!(app.projection(&Default::default()).palette().is_some());
    click_at(&mut ctrl, &mut app, start, &second, &dl, [x, y]);
    assert!(app.projection(&Default::default()).palette().is_some());
    click_at(&mut ctrl, &mut app, start, &first, &dl, [x, y]);
    assert!(app.projection(&Default::default()).palette().is_some());
    click_at(
        &mut ctrl,
        &mut app,
        start + DOUBLE_CLICK_MAX_DURATION + Duration::from_millis(1),
        &second,
        &fresh,
        [x, y],
    );
    assert!(app.projection(&Default::default()).palette().is_none());
}

#[test]
fn a_keyboard_launched_sheet_starts_a_new_click_sequence() {
    let mut app = demo_app();
    let mut ctrl = PointerController::new();
    let start = Instant::now();
    app.press_keys(["Ctrl+n"]).unwrap();
    let (first, dl) = scene(&app);
    let pos = center(&dl, OverlayHit::ActionButton(1));
    click_at(&mut ctrl, &mut app, start, &first, &dl, pos);
    assert!(!app.bindings().authoring());
    app.press_keys(["Ctrl+n"]).unwrap();
    let (second, dl) = scene(&app);
    click_at(
        &mut ctrl,
        &mut app,
        start + Duration::from_millis(30),
        &second,
        &dl,
        pos,
    );
    assert!(
        !app.bindings().authoring(),
        "an explicit keyboard launch starts an independent click"
    );
}

#[test]
fn a_held_ray_cannot_fire_on_a_different_ring_or_reopened_menu() {
    for reopen in [true, false] {
        let mut app = demo_app();
        app.studio(cadence_app::StudioCommand::GoDeck(DeckKind::Mixer))
            .unwrap();
        let mut ctrl = PointerController::new();
        let (frame, dl) = scene(&app);
        ctrl.begin_key_pie(
            app.bindings().workspace_pie_for_key('g').unwrap(),
            &mut app,
            &frame,
            dl.hits(),
            [720.0, 450.0],
        );
        let (original, target) = scene(&app);
        ctrl.handle_event(
            PointerEvent::Move {
                x: 720.0,
                y: 360.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &original,
            target.hits(),
        );
        let old_stamp = original.overlay_stamp.as_ref().unwrap();
        if reopen {
            app.studio(cadence_app::StudioCommand::DismissOverlay)
                .unwrap();
            app.open_menu(
                cadence_app::RadialTarget::Leader(cadence_app::RadialLeader::Go),
                cadence_app::RadialOrigin::Keyboard,
            )
            .unwrap();
        } else {
            app.press_keys(["f"]).unwrap();
            assert!(app.editor().overlays().radial().unwrap().can_go_back());
        }
        let current = snapshot_frame(&app);
        assert_ne!(current.overlay_stamp.as_ref(), Some(old_stamp));
        let active = app.editor().overlays().radial().unwrap().clone();
        let focused = app.layout().focus();
        ctrl.finish_key_pie('g', &mut app, &current);
        assert_eq!(app.editor().overlays().radial(), Some(&active));
        app.pointer_overlay(old_stamp.respond(SheetOp::Ring(RingOp::Activate { index: 0 })))
            .unwrap();
        assert_eq!(app.editor().overlays().radial(), Some(&active));
        assert_eq!(app.layout().focus(), focused);
        assert_eq!(ctrl.active_pie_key(), None);
    }
}

#[test]
fn confirmation_and_file_hub_buttons_match_rendered_shortcuts_and_hits() {
    use cadence_app::view::OverlayView;

    let mut app = demo_app();
    let mut ctrl = PointerController::new();
    let start = Instant::now();

    // 1. File Hub header action pill renders binding shortcut and dispatches native file dialog.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(cadence_app::FileHubTab::Quick),
    ))
    .unwrap();
    let (frame, dl) = scene(&app);
    let Some(OverlayView::FileHub(hub)) = &frame.overlay else {
        panic!("expected FileHub overlay");
    };
    assert_eq!(hub.actions.len(), 1);
    assert_eq!(hub.actions[0].label, "Native Finder");
    assert_eq!(hub.actions[0].shortcut, "F");
    assert!(dl.text_runs().any(|r| r.text.contains("Native Finder · F")));
    let [fx, fy] = center(&dl, OverlayHit::ActionButton(0));
    let mods = PointerMods::default();
    let button = PointerButtonKind::Left;
    ctrl.handle_event_at(
        start,
        PointerEvent::ButtonDown {
            x: fx,
            y: fy,
            button,
            mods,
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    let finder = ctrl.handle_event_at(
        start,
        PointerEvent::ButtonUp {
            x: fx,
            y: fy,
            button,
            mods,
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(
        finder.outcome.file_dialog.unwrap().description(),
        &cadence_app::FileDialogKind::OpenProject
    );
    app.studio(cadence_app::StudioCommand::DismissOverlay)
        .unwrap();

    // 2. Two-button Confirmation ([0=Delete (Y/Enter), 1=Cancel (Esc)]).
    let lane_id = app.document().project().lanes[0].id;
    let lanes_before = app.document().project().lanes.len();
    app.studio(cadence_app::StudioCommand::DeleteEntity(
        cadence_app::EntityRef::Lane(lane_id),
    ))
    .unwrap();
    let (frame, dl) = scene(&app);
    let Some(OverlayView::Confirm { buttons, .. }) = &frame.overlay else {
        panic!("expected Delete confirmation overlay");
    };
    let pairs: Vec<(&str, &str)> = buttons
        .iter()
        .map(|b| (b.label.as_str(), b.shortcut.as_str()))
        .collect();
    assert_eq!(pairs, vec![("Delete", "Y/Enter"), ("Cancel", "Esc")]);
    for (idx, (label, shortcut)) in pairs.iter().enumerate() {
        assert!(dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::ActionButton(idx)))
            .is_some());
        assert!(dl.text_runs().any(|r| r.text.contains(label)));
        assert!(dl.text_runs().any(|r| r.text.contains(shortcut)));
    }
    let cancel_pos = center(&dl, OverlayHit::ActionButton(1));
    click_at(
        &mut ctrl,
        &mut app,
        start + Duration::from_secs(1),
        &frame,
        &dl,
        cancel_pos,
    );
    assert!(!app.bindings().confirming());
    assert_eq!(app.document().project().lanes.len(), lanes_before);

    app.studio(cadence_app::StudioCommand::DeleteEntity(
        cadence_app::EntityRef::Lane(lane_id),
    ))
    .unwrap();
    let (frame, dl) = scene(&app);
    let confirm_pos = center(&dl, OverlayHit::ActionButton(0));
    click_at(
        &mut ctrl,
        &mut app,
        start + Duration::from_secs(2),
        &frame,
        &dl,
        confirm_pos,
    );
    assert!(!app.bindings().confirming());
    assert_eq!(app.document().project().lanes.len(), lanes_before - 1);

    // 3. Three-button dirty Quit Confirmation ([0=Save & Quit (S), 1=Discard & Quit (Y/Enter), 2=Cancel (Esc)]).
    assert!(app.document().dirty());
    let _ = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    let (frame, dl) = scene(&app);
    let Some(OverlayView::Confirm { buttons, .. }) = &frame.overlay else {
        panic!("expected dirty Quit confirmation overlay");
    };
    let dirty_pairs: Vec<(&str, &str)> = buttons
        .iter()
        .map(|b| (b.label.as_str(), b.shortcut.as_str()))
        .collect();
    assert_eq!(
        dirty_pairs,
        vec![
            ("Save & Quit", "S"),
            ("Discard & Quit", "Y/Enter"),
            ("Cancel", "Esc"),
        ]
    );
    let mut prev_x = f32::NEG_INFINITY;
    for (idx, (label, shortcut)) in dirty_pairs.iter().enumerate() {
        let entry = dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::ActionButton(idx)))
            .unwrap();
        assert!(entry.bounds.x > prev_x);
        prev_x = entry.bounds.x;
        assert!(dl.text_runs().any(|r| r.text.contains(label)));
        assert!(dl.text_runs().any(|r| r.text.contains(shortcut)));
    }
    let cancel_pos = center(&dl, OverlayHit::ActionButton(2));
    click_at(
        &mut ctrl,
        &mut app,
        start + Duration::from_secs(3),
        &frame,
        &dl,
        cancel_pos,
    );
    assert!(!app.bindings().confirming());
}

#[test]
fn synthetic_double_click_cancels_second_click_when_first_dismisses_sheet_and_preserves_live_snapshot(
) {
    // 1. First click on a single-click Picker row picks and dismisses the overlay:
    // synthetic DoubleClick must cancel the second click via the `same_sheet` guard so
    // nothing on the canvas underneath gets clicked.
    let mut app = demo_app();
    let lane_id = app.document().project().lanes[0].id;
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenLaneReplaceRack { lane_id })
        .unwrap();
    let (frame, dl) = scene(&app);
    assert!(matches!(frame.overlay, Some(OverlayView::Picker(_))));
    let [x, y] = center(&dl, OverlayHit::Row(0));
    let mut ctrl = PointerController::new();
    let res = dispatch_pointer_gesture_on_frame(
        &mut ctrl,
        SyntheticPointerGesture::DoubleClick {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        WIDTH,
        HEIGHT,
        1.0,
    );
    assert!(
        app.frame_view(&Default::default(), "").overlay.is_none(),
        "first click must have picked and closed the picker"
    );
    assert!(
        ctrl.last_click.is_none(),
        "cancelled second click must clear last_click after sheet dismissal"
    );
    assert!(res.redraw);

    // 2. Synthetic DoubleClick threads the caller's live AudioSnapshot into the refreshed
    // second frame (never downgrading to AudioSnapshot::default() mid-gesture).
    let mut app_live = demo_app();
    let live_snap = cadence_core::runtime::AudioSnapshot {
        playing: true,
        absolute_step: 80,
        ..Default::default()
    };
    let live_frame = app_live.frame_view(&live_snap, "Live");
    assert!(live_frame.chrome.playing);
    let dl_live = build_display_list(
        &live_frame,
        WIDTH,
        HEIGHT,
        1.0,
        &Theme::from_id(live_frame.chrome.theme),
    );
    let [px, py] = dl_live
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::PlayToggle))
        .expect("Play button hit")
        .bounds
        .center();
    let mut ctrl_live = PointerController::new();
    let live_res = ctrl_live.apply_synthetic_gesture(
        SyntheticPointerGesture::DoubleClick {
            x: px,
            y: py,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app_live,
        &live_snap,
        &live_frame,
        dl_live.hits(),
    );
    assert!(live_res.redraw);
    assert!(
        !live_res.outcome.transport.is_empty(),
        "synthetic DoubleClick on PlayToggle must dispatch transport intent"
    );
}
