use super::*;
use cadence_app::layout::SplitAxis;
use cadence_app::pointer::{SoundOp, WorkspaceOp};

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
        app.open_deck(DeckKind::Graph).unwrap();
        app.set_zoomed(true);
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
        let lane = app.project().lanes[1].id;
        app.apply(Action::ReorderLane {
            lane,
            target_index: 0,
        })
        .unwrap();
        let selection = (app.selected_lane(), app.graph_position());
        app.set_status("Reordered");
        let (current, current_dl) = render_frame(&app);
        let (release, hits) = if stale_frame {
            (&frame, dl.hits())
        } else {
            (&current, current_dl.hits())
        };
        ctrl.handle_event(button(pos, false), &mut app, release, hits);
        assert_eq!((app.selected_lane(), app.graph_position()), selection);
        assert_eq!(app.status(), "Reordered");
    }
}

#[test]
fn rack_press_never_selects_or_mutes_a_replacement_row() {
    for zone in [true, false] {
        let mut app = App::new_in_memory(Project::empty(), "kit-press.json".into()).unwrap();
        app.apply(Action::CreateRack {
            name: "Kit".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(
                cadence_core::rack::RackTemplate::SynthKit,
            )),
        })
        .unwrap();
        let rack = app.project().racks[0].id;
        app.open_rack(RackRef::Rack(rack)).unwrap();
        app.set_rack_tab(RackTab::Panel);
        let hit = if zone {
            app.apply_pointer_op(SoundOp::ToggleRackKitGrid).unwrap();
            RackHit::ZoneMute(0)
        } else {
            app.apply_pointer_op(SoundOp::SelectRackKitZone(0)).unwrap();
            RackHit::ModulePill(1)
        };
        let (frame, dl) = render_frame(&app);
        let pos = visible_hit_point(&dl, HitTarget::Rack(hit));
        let mut ctrl = PointerController::new();
        ctrl.handle_event(button(pos, true), &mut app, &frame, dl.hits());
        let mut patch = app.voice_patch(rack).unwrap().clone();
        if zone {
            patch.zones.swap(0, 1)
        } else {
            patch.zones[0].modules.swap(0, 1)
        }
        app.apply(Action::SetRackPatch { rack, patch }).unwrap();
        let (current, current_dl) = render_frame(&app);
        let before = (app.rack_ui().panel_slot, app.revision());
        ctrl.handle_event(button(pos, false), &mut app, &current, current_dl.hits());
        assert_eq!((app.rack_ui().panel_slot, app.revision()), before);
        assert!(!app.voice_patch(rack).unwrap().zones[0].muted);
    }
}

#[test]
fn sample_scrub_stops_when_the_pressed_tile_disappears() {
    for promoted in [false, true] {
        let tmp = TempDirGuard::new("sample-twin-scrub");
        let mut app = sample_app(&tmp);
        let first = app.layout().focus();
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(first))
            .unwrap();
        app.apply_pointer_op(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Sample),
        })
        .unwrap();
        let source = app.layout().focus();
        app.set_zoomed(true);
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
            assert!(app.sample_ui().cursor_frame() > 0);
        }
        app.apply_pointer_op(WorkspaceOp::CloseTile(source))
            .unwrap();
        app.apply_pointer_op(WorkspaceOp::FocusTile(first)).unwrap();
        app.set_zoomed(true);
        let cursor = app.sample_ui().cursor_frame();
        let (current, current_dl) = render_frame(&app);
        ctrl.handle_event(move_to(x + 80.0), &mut app, &current, current_dl.hits());
        assert!(!ctrl.is_dragging());
        ctrl.handle_event(
            button([x + 80.0, y], false),
            &mut app,
            &current,
            current_dl.hits(),
        );
        assert_eq!(app.sample_ui().cursor_frame(), cursor);
        assert!(!ctrl.is_dragging());
    }
}
