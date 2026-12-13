use super::*;
use cadence_app::layout::SplitAxis;
use cadence_app::pointer::{SoundOp, WorkspaceOp};
use cadence_app::StudioCommand;

fn button([x, y]: [f32; 2], down: bool) -> PointerEvent {
    let button = PointerButtonKind::Left;
    let mods = PointerMods::default();
    if down {
        PointerEvent::ButtonDown { x, y, button, mods }
    } else {
        PointerEvent::ButtonUp { x, y, button, mods }
    }
}

#[test]
fn graph_press_cancels_when_a_lane_or_cable_is_reordered() {
    for (cable, stale_frame) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut app = demo_app("graph-press");
        app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let (frame, dl) = render_frame(&app);
        let target = if cable {
            dl.hits()
                .entries()
                .iter()
                .rev()
                .find(|e| matches!(e.target, HitTarget::Graph(GraphHit::SignalCable(_))))
                .unwrap()
                .target
        } else {
            HitTarget::Graph(GraphHit::SignalNode { col: 2, row: 1 })
        };
        let pos = visible_hit_point(&dl, target);
        let mut ctrl = PointerController::new();
        ctrl.handle_event(button(pos, true), &mut app, &frame, dl.hits());
        let lane = app.document().project().lanes[1].id;
        app.author(cadence_app::ScoreEdit::ReorderLane {
            lane,
            target_index: 0,
        })
        .unwrap();
        let selection = (
            app.editor().workspace().selection().lane(),
            app.editor().workspace().graph().current().position(),
        );
        app.set_status("Reordered");
        let (current, current_dl) = render_frame(&app);
        let (release, hits) = if stale_frame {
            (&frame, dl.hits())
        } else {
            (&current, current_dl.hits())
        };
        ctrl.handle_event(button(pos, false), &mut app, release, hits);
        assert_eq!(
            (
                app.editor().workspace().selection().lane(),
                app.editor().workspace().graph().current().position()
            ),
            selection
        );
        assert_eq!(app.status(), "Reordered");
    }
}

#[test]
fn rack_press_never_selects_or_mutes_a_replacement_row() {
    for zone in [true, false] {
        let mut app = App::new_in_memory(Project::empty(), "kit-press.json".into()).unwrap();
        app.author(cadence_app::RackOp::CreateRack {
            name: "Kit".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(
                cadence_core::rack::RackTemplate::SynthKit,
            )),
        })
        .unwrap();
        let rack = app.document().project().racks[0].id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        let hit = if zone {
            app.pointer_lens(crate::focused_source(&app).sound(SoundOp::ToggleRackKitGrid))
                .unwrap();
            RackHit::ZoneMute(0)
        } else {
            app.pointer_lens(crate::focused_source(&app).sound(SoundOp::SelectRackKitZone(0)))
                .unwrap();
            RackHit::ModulePill(1)
        };
        let (frame, dl) = render_frame(&app);
        let pos = visible_hit_point(&dl, HitTarget::Rack(hit));
        let mut ctrl = PointerController::new();
        ctrl.handle_event(button(pos, true), &mut app, &frame, dl.hits());
        let mut patch = app.document().project().voice_patch(rack).unwrap().clone();
        if zone {
            patch.swap_zones(0, 1).unwrap();
        } else {
            patch
                .try_edit_zone_at(0, |z| {
                    let mut modules = z.modules().to_vec();
                    let cables = z.cables().to_vec();
                    modules.swap(0, 1);
                    z.replace_graph(modules, cables)
                })
                .unwrap();
        }
        app.author(cadence_app::RackOp::SetRackPatch { rack, patch })
            .unwrap();
        let (current, current_dl) = render_frame(&app);
        let before = (
            app.editor().workspace().rack_ui().panel_slot,
            app.document().revision(),
        );
        ctrl.handle_event(button(pos, false), &mut app, &current, current_dl.hits());
        assert_eq!(
            (
                app.editor().workspace().rack_ui().panel_slot,
                app.document().revision()
            ),
            before
        );
        assert!(
            !app.document()
                .project()
                .voice_patch(rack)
                .unwrap()
                .first_zone()
                .muted
        );
    }
}

#[test]
fn sample_scrub_stops_when_the_pressed_tile_disappears() {
    for promoted in [false, true] {
        let tmp = TempDirGuard::new("sample-twin-scrub");
        let mut app = sample_app(&tmp);
        let first = app.layout().focus();
        app.view(WorkspaceOp::ToggleTilePin(first)).unwrap();
        app.view(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Sample),
        })
        .unwrap();
        let source = app.layout().focus();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let (frame, dl) = render_frame(&app);
        let [x, y] = visible_hit_point(&dl, HitTarget::Sample(SampleHit::WaveformCanvas));
        let mut ctrl = PointerController::new();
        let move_to = |x| PointerEvent::Move {
            x,
            y,
            mods: Default::default(),
        };
        ctrl.handle_event(button([x, y], true), &mut app, &frame, dl.hits());
        if promoted {
            ctrl.handle_event(move_to(x + 40.0), &mut app, &frame, dl.hits());
            assert!(app.editor().workspace().sample().cursor_frame() > 0);
        }
        app.view(WorkspaceOp::CloseTile(source)).unwrap();
        app.view(WorkspaceOp::FocusTile(first)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let cursor = app.editor().workspace().sample().cursor_frame();
        let (current, current_dl) = render_frame(&app);
        ctrl.handle_event(move_to(x + 80.0), &mut app, &current, current_dl.hits());
        assert!(!ctrl.is_dragging());
        ctrl.handle_event(
            button([x + 80.0, y], false),
            &mut app,
            &current,
            current_dl.hits(),
        );
        assert_eq!(app.editor().workspace().sample().cursor_frame(), cursor);
        assert!(!ctrl.is_dragging());
    }
}

#[test]
fn sound_links_follow_the_selected_placement_and_back_returns_to_the_same_step() {
    for scale in [0.85, 1.0, 1.5] {
        let mut app = demo_app("sound-destination");
        let mut pointer = PointerController::new();
        let (frame, dl) = render_frame_at_scale(&app, scale);
        let placement = dl
            .hits()
            .entries()
            .iter()
            .find_map(|e| {
                matches!(e.target, HitTarget::Arrange(ArrangeHit::Placement { .. }))
                    .then_some(e.target)
            })
            .unwrap();
        click_target(&mut pointer, &mut app, &frame, &dl, placement);
        let lane = app.editor().workspace().selection().lane().unwrap();
        let rack = app.document().project().lane(lane).unwrap().rack;
        let occurrence = app.editor().workspace().selection().placement().unwrap();
        let before = app.document().project().clone();
        for kind in [DeckKind::Arrange, DeckKind::Pattern] {
            app.studio(StudioCommand::GoDeck(kind)).unwrap();
            let tile = app.layout().focus();
            let (frame, dl) = render_frame_at_scale(&app, scale);
            let step = find_arrange_view(&frame).cursor_step;
            let hit = HitTarget::Chrome(ChromeHit::SoundRack { tile, lane, rack });
            click_target(&mut pointer, &mut app, &frame, &dl, hit);
            assert_eq!(
                app.editor().detail_rack(),
                Some(cadence_core::mixer::RackRef::Rack(rack))
            );
            app.press_keys(["Esc"]).unwrap();
            assert_eq!(app.layout().focus(), tile);
            assert_eq!(
                app.editor().workspace().selection().placement(),
                Some(occurrence)
            );
            assert_eq!(find_arrange_view(&render_frame(&app).0).cursor_step, step);
            assert!(!app.status().starts_with("Rack '"));
            assert_eq!(app.document().project(), &before);
        }
    }
}

#[test]
fn replacing_a_lens_in_the_same_tile_retires_its_stationary_hover() {
    let mut app = demo_app("lens-switch");
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    let tile = app.layout().focus();
    let (frame, dl) = render_frame(&app);
    let mut pointer = PointerController::new();
    let hit = HitTarget::Chrome(ChromeHit::DeckBody {
        tile,
        kind: DeckKind::Pattern,
    });
    let [x, y] = dl.hits().find_target(hit).unwrap().bounds.center();
    pointer.handle_event(
        PointerEvent::Move {
            x,
            y,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(
        app.editor().workspace().hovered_context().unwrap().deck,
        Some(DeckKind::Pattern)
    );
    app.press_keys(["3"]).unwrap();
    assert_eq!(app.layout().focus(), tile);
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack)
    );
    assert!(app.editor().workspace().hovered_context().is_none());
    let (frame, dl) = render_frame(&app);
    pointer.sync_hover_with_app(&mut app, &frame, dl.hits());
    assert!(app.editor().workspace().hovered_context().is_none());
    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    app.press_keys(["q"]).unwrap();
    assert!(!matches!(
        app.editor().overlays().radial().unwrap().target,
        cadence_app::RadialTarget::MaterialNode { .. }
    ));
}

#[test]
fn rack_switch_context_menus_preserve_sound_and_fast_primary_clicks_each_toggle_once() {
    for switch in [
        RackHit::ZoneMute(0),
        RackHit::ZoneSolo(0),
        RackHit::ModuleBypass(1),
    ] {
        let mut app = demo_app("rack-switches");
        let rack = app.document().project().voice_racks().next().unwrap().id;
        app.author(cadence_app::RackOp::SetRackPatch {
            rack,
            patch: RackPatch::default_synth_kit(),
        })
        .unwrap();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let mut ctrl = PointerController::new();
        let switch = if matches!(switch, RackHit::ModuleBypass(_)) {
            app.pointer_lens(crate::focused_source(&app).sound(SoundOp::SelectRackKitZone(0)))
                .unwrap();
            app.view(cadence_app::Cursor::Panel(1)).unwrap();
            let (_, dl) = render_frame(&app);
            dl.hits()
                .entries()
                .iter()
                .find(|e| matches!(e.target, HitTarget::Rack(RackHit::ModuleBypass(_))))
                .unwrap()
                .target
        } else {
            app.pointer_lens(crate::focused_source(&app).sound(SoundOp::ToggleRackKitGrid))
                .unwrap();
            HitTarget::Rack(switch)
        };
        let initial = app.document().project().clone();
        let flags = app.document().flags().clone();
        let revision = app.document().revision();
        let (frame, dl) = render_frame(&app);
        let [x, y] = visible_hit_point(&dl, switch);
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::RightClick {
                x,
                y,
                mods: PointerMods::default(),
            },
            &mut app,
            &cadence_core::runtime::AudioSnapshot::default(),
            &frame,
            dl.hits(),
        );
        assert!(app.editor().overlays().radial().is_some());
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.document().flags(), &flags);
        assert_eq!(app.document().project(), &initial);
        app.studio(cadence_app::StudioCommand::DismissOverlay)
            .unwrap();
        for step in 1..=2 {
            let (frame, dl) = render_frame(&app);
            click_target(&mut ctrl, &mut app, &frame, &dl, switch);
            assert_eq!(app.document().revision(), revision + step);
        }
        assert_eq!(app.document().project(), &initial);
    }
}
