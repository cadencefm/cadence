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
    app.apply(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.apply(cadence_app::StudioCommand::BrowsePresets(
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
            app.apply(cadence_app::StudioCommand::BrowsePresets(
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
    app.apply(cadence_app::StudioCommand::OpenPalette).unwrap();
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
    app.apply(cadence_app::StudioCommand::OpenPalette).unwrap();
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
        app.apply(cadence_app::StudioCommand::GoDeck(DeckKind::Mixer))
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
            app.apply(cadence_app::StudioCommand::DismissOverlay)
                .unwrap();
            app.apply(cadence_app::Command::OpenMenu(
                cadence_app::RadialTarget::Leader(cadence_app::RadialLeader::Go),
                cadence_app::RadialOrigin::Keyboard,
            ))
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
        app.apply(old_stamp.respond(SheetOp::Ring(RingOp::Activate { index: 0 })))
            .unwrap();
        assert_eq!(app.editor().overlays().radial(), Some(&active));
        assert_eq!(app.layout().focus(), focused);
        assert_eq!(ctrl.active_pie_key(), None);
    }
}
