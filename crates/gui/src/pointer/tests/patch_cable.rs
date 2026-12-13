use super::*;
use crate::display::DrawCmd;
use cadence_core::mixer::Rack;
use cadence_core::rack::{InPort, RackPatch};

fn patchbays() -> (App, TileId, TileId) {
    let mut project = Project::empty();
    let mut patch = RackPatch::default_synth();
    let mut second = patch.first_zone().clone().with_id(2).unwrap();
    second.set_name("Layer").unwrap();
    patch.add_zone(second).unwrap();
    project.racks.push(Rack::voice(1, "Left", patch.clone()));
    project.racks.push(Rack::voice(2, "Right", patch));
    let mut app = App::new_in_memory(project, "patches.json".into()).unwrap();
    app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(1)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::SetRackTab(RackTab::Patchbay))
        .unwrap();
    let left = app.layout().focus();
    if !app.layout().is_pinned(left) {
        app.view(WorkspaceOp::ToggleTilePin(left)).unwrap();
    }
    app.view(WorkspaceOp::SplitTile {
        tile: left,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Rack),
    })
    .unwrap();
    let right = app.layout().focus();
    app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(2)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::SetRackTab(RackTab::Patchbay))
        .unwrap();
    assert_eq!(app.layout().focus(), right);
    (app, left, right)
}

fn scene(app: &App, width: f32) -> (FrameView, DisplayList) {
    let frame = snapshot_frame(app);
    let dl = build_display_list(&frame, width, 1536.0, 1.0, &Theme::cadence_dark());
    (frame, dl)
}

fn jacks(dl: &DisplayList, tile: TileId) -> ([f32; 2], [f32; 2]) {
    let body = dl
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
            tile,
            kind: DeckKind::Rack,
        }))
        .unwrap();
    let jack = |module_id, is_output, port_index| {
        let target = HitTarget::Rack(RackHit::PatchbayPort {
            module_id,
            is_output,
            port_index,
        });
        dl.hits()
            .entries()
            .iter()
            .find(|entry| {
                let [x, y] = entry.shape.anchor_point();
                entry.target == target && body.contains(x, y) && entry.contains(x, y)
            })
            .expect("jack visible inside the requested tile")
            .shape
            .anchor_point()
    };
    // Amp Env to Filter CV. Both zones of both racks share these local numbers.
    (jack(4, true, None), jack(2, false, Some(1)))
}

fn button([x, y]: [f32; 2], down: bool) -> PointerEvent {
    let button = PointerButtonKind::Left;
    let mods = PointerMods::default();
    if down {
        PointerEvent::ButtonDown { x, y, button, mods }
    } else {
        PointerEvent::ButtonUp { x, y, button, mods }
    }
}

fn motion([x, y]: [f32; 2]) -> PointerEvent {
    PointerEvent::Move {
        x,
        y,
        mods: PointerMods::default(),
    }
}

#[test]
fn patchbay_twins_scope_feedback_and_resolve_the_actual_release() {
    let (mut app, left, right) = patchbays();
    let before = app.document().project().clone();
    let (frame, mut dl) = scene(&app, 2400.);
    let (output, input) = jacks(&dl, left);
    let (_, other) = jacks(&dl, right);
    let mut ctrl = PointerController::new();
    ctrl.handle_event(button(output, true), &mut app, &frame, dl.hits());
    ctrl.handle_event(motion(input), &mut app, &frame, dl.hits());
    assert!(ctrl.is_patching());
    assert_eq!(app.layout().focus(), left);
    let sibling = dl
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
            tile: right,
            kind: DeckKind::Rack,
        }))
        .unwrap()
        .bounds;
    dl.base_float.clear();
    ctrl.draw_pointer_overlays(&mut dl, &Theme::cadence_dark());
    assert!(!dl.base_float.curve_vertices.is_empty());
    for cmd in &dl.base_float.commands {
        let (DrawCmd::Quads(batch) | DrawCmd::Curves(batch) | DrawCmd::Glyphs(batch)) = cmd;
        assert!(
            batch.clip.intersect(sibling).is_empty(),
            "cable feedback crossed the split"
        );
    }
    let miss = ctrl.handle_event(button(other, false), &mut app, &frame, dl.hits());
    assert!(!miss.outcome.changed);
    assert_eq!(app.document().project(), &before);

    ctrl.handle_event(button(output, true), &mut app, &frame, dl.hits());
    ctrl.handle_event(motion(other), &mut app, &frame, dl.hits());
    let (current, resized) = scene(&app, 2100.);
    let (_, resized_input) = jacks(&resized, left);
    assert_ne!(input, resized_input);
    let hit = ctrl.handle_event(
        button(resized_input, false),
        &mut app,
        &current,
        resized.hits(),
    );
    assert!(hit.outcome.changed);
    let cable = app
        .document()
        .project()
        .voice_patch(1)
        .unwrap()
        .first_zone()
        .cables()
        .last()
        .unwrap();
    assert_eq!(
        (cable.from_module, cable.to_module, cable.to_port),
        (4, 2, InPort::Cv)
    );
    assert_eq!(
        app.document().project().voice_patch(2),
        before.voice_patch(2)
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &before);
}

#[test]
fn patchbay_switching_zones_cancels_pending_and_promoted_drags() {
    for promoted in [false, true] {
        let (mut app, _, right) = patchbays();
        let (frame, dl) = scene(&app, 2400.);
        let (output, input) = jacks(&dl, right);
        let mut ctrl = PointerController::new();
        ctrl.handle_event(button(output, true), &mut app, &frame, dl.hits());
        if promoted {
            ctrl.handle_event(motion(input), &mut app, &frame, dl.hits());
            assert!(ctrl.is_patching());
        }
        app.view(cadence_app::ViewOp::ZoneSelect {
            rack: Some(2),
            zone: "Layer".into(),
        })
        .unwrap();
        let (new_frame, new_dl) = scene(&app, 2400.);
        assert_ne!(frame.lens_source(right), new_frame.lens_source(right));
        let revision = app.document().revision();
        ctrl.handle_event(motion(input), &mut app, &new_frame, new_dl.hits());
        assert!(!ctrl.is_dragging());
        ctrl.handle_event(button(input, false), &mut app, &new_frame, new_dl.hits());
        assert_eq!(app.document().revision(), revision);
    }
}

#[test]
fn patchbay_release_cannot_land_on_an_identically_numbered_replacement() {
    let (mut app, _, right) = patchbays();
    let (frame, dl) = scene(&app, 2400.);
    let (output, input) = jacks(&dl, right);
    let mut ctrl = PointerController::new();
    ctrl.handle_event(button(output, true), &mut app, &frame, dl.hits());
    ctrl.handle_event(motion(input), &mut app, &frame, dl.hits());
    assert!(ctrl.is_patching());
    app.author(cadence_app::RackOp::SetRackPatch {
        rack: 2,
        patch: RackPatch::default_synth(),
    })
    .unwrap();
    let before = app.document().project().clone();
    ctrl.handle_event(button(input, false), &mut app, &frame, dl.hits());
    assert_eq!(app.document().project(), &before);
    let current = snapshot_frame(&app);
    ctrl.handle_event(button(output, true), &mut app, &current, dl.hits());
    ctrl.handle_event(motion(input), &mut app, &current, dl.hits());
    assert!(
        !ctrl.is_patching(),
        "an old map cannot authorize a new press"
    );
    ctrl.handle_event(button(input, false), &mut app, &current, dl.hits());
    assert_eq!(app.document().project(), &before);
}

#[test]
fn covering_or_closing_a_patchbay_removes_stationary_cable_feedback() {
    for close in [false, true] {
        let (mut app, _, right) = patchbays();
        let (frame, dl) = scene(&app, 2400.);
        let (output, input) = jacks(&dl, right);
        let mut ctrl = PointerController::new();
        ctrl.handle_event(button(output, true), &mut app, &frame, dl.hits());
        ctrl.handle_event(motion(input), &mut app, &frame, dl.hits());
        assert!(ctrl.is_patching());
        let revision = app.document().revision();
        if close {
            app.view(WorkspaceOp::CloseTile(right)).unwrap();
        } else {
            app.studio(cadence_app::StudioCommand::HELP).unwrap();
        }
        let (current, next) = scene(&app, 2400.);
        assert!(ctrl.sync_hover_with_app(&mut app, &current, next.hits()));
        assert!(!ctrl.is_patching());
        ctrl.handle_event(button(input, false), &mut app, &current, next.hits());
        assert_eq!(app.document().revision(), revision);
    }
}
