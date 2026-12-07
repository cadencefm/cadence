//! Comprehensive headless `DisplayList` + `HitMap` + `PointerController` integration suite
//! covering Starfield click / Shift-focus / double-click Lens dive, wire & ribbon hover,
//! empty-sky drag pan, cursor-anchored scroll wheel & trackpad pinch zoom, right-click
//! context radials, `>= 38 px` Marking-Menu Flick across composable sub-rings, magnetic
//! `+18 px` port drag-to-patch wire authoring, compact tethered Lens radials, and continuous
//! 2D / 1D Lens dragging with single-entry Undo coalescing.

mod common;

use cadence_app::view::prelude::{
    ClusterEndpoint, WorkspaceMode, LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE,
    LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_FADER, LENS_HANDLE_FILTER_MODE,
    LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_PARAM_ROW,
};
use cadence_app::view::{
    AudioTelemetry, LensBodyView, PhraseBloomLensView, SoundstageMacroLensView, WorkspaceView,
};
use cadence_app::{
    Action, App, ConfirmAction, ConfirmButton, MemoryHostIo, PetalRole, RadialEffect,
};
use cadence_core::graph::demo::canonical_open_graph_project;
use cadence_core::graph::{NodeBody, Project};
use cadence_core::rack::VcoModule;
use cadence_gui::canvas::lenses::geometry::{
    DspStageLayout, PhraseBloomLayout, LENS_HANDLE_CURVE_POINT_PILL, LENS_HANDLE_NOTE_GATE,
    LENS_HANDLE_PHRASE_COMPOSE, LENS_HANDLE_PHRASE_GHOSTS, LENS_HANDLE_SAMPLER_LOOP_MODE,
    LENS_HANDLE_SCULPT, LENS_HANDLE_TUPLET_BACKDROP, LENS_HANDLE_TUPLET_OPTION, LENS_HEADER_H_PX,
};
use cadence_gui::canvas::starfield::StarfieldTransform;
use cadence_gui::display::{DisplayList, Rect};
use cadence_gui::hit::{HitShape, HitTarget};
use cadence_gui::pointer::{
    MAGNETIC_PORT_SNAP_RADIUS_PX, MARKING_FLICK_THRESHOLD_PX, POINTER_CAM_ZOOM_MAX,
    POINTER_CAM_ZOOM_MIN,
};
use cadence_gui::theme::Theme;
use cadence_gui::{
    populate_display_list_with_pointer, PointerButtonKind, PointerController, PointerMods,
    SyntheticPointerGesture,
};
use common::{active_lens_body_rect, active_lens_stage_rect, find_node, synth_stereo_sample};
use std::sync::Arc;
use std::time::{Duration, Instant};

const VP_W: f32 = 1440.0;
const VP_H: f32 = 900.0;

fn build_studio_app() -> (App, AudioTelemetry) {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let app = App::from_project(canonical_open_graph_project(), io);
    let telemetry = AudioTelemetry {
        sample_rate: 48_000,
        ..AudioTelemetry::default()
    };
    (app, telemetry)
}

fn refresh_frame(
    app: &App,
    telemetry: &AudioTelemetry,
    dl: &mut DisplayList,
    ptr: &PointerController,
) -> WorkspaceView {
    let view = app.workspace_view(telemetry);
    let theme = Theme::from_id(view.theme);
    populate_display_list_with_pointer(dl, &view, VP_W, VP_H, 1.0, &theme, None, Some(ptr));
    view
}

fn find_unobstructed_target_point(dl: &DisplayList, target: HitTarget) -> [f32; 2] {
    for reg in dl.hits.regions() {
        if reg.target == target {
            let pt = reg.shape.anchor_point();
            if dl.hits.hit_test(pt[0], pt[1]) == Some(target) {
                return pt;
            }
            if let HitShape::Rect(r) = reg.shape {
                for (fx, fy) in [(0.3, 0.5), (0.7, 0.5), (0.5, 0.3), (0.5, 0.7)] {
                    let probe = [r.x + r.w * fx, r.y + r.h * fy];
                    if dl.hits.hit_test(probe[0], probe[1]) == Some(target) {
                        return probe;
                    }
                }
            }
        }
    }
    panic!("expected unobstructed hit region for {target:?}");
}

fn find_open_sky_point(dl: &DisplayList) -> [f32; 2] {
    for y in (120..800).step_by(35) {
        for x in (100..1340).step_by(45) {
            let fx = x as f32;
            let fy = y as f32;
            if dl.hits.hit_test(fx, fy) == Some(HitTarget::EmptySky) {
                return [fx, fy];
            }
        }
    }
    panic!("expected unobstructed EmptySky point on 1440x900 Starfield");
}

#[test]
fn starfield_node_click_shift_focus_dblclick_dive_hover_and_back_forward() {
    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    let boot_hero = app.nav().center_id;
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);

    // 1. Hover tracking over a Bezier wire and Arrangement Ribbon stage.
    let wire_pt = dl
        .hits
        .regions()
        .iter()
        .find_map(|r| match (r.target, r.shape) {
            (HitTarget::Wire(wid), HitShape::QuadBezier { p0, p1, p2, .. }) => {
                let mid = [
                    0.25 * p0[0] + 0.5 * p1[0] + 0.25 * p2[0],
                    0.25 * p0[1] + 0.5 * p1[1] + 0.25 * p2[1],
                ];
                (dl.hits.hit_test(mid[0], mid[1]) == Some(HitTarget::Wire(wid))).then_some(mid)
            }
            _ => None,
        })
        .expect("unobstructed Bezier wire midpoint");
    let hover_wire = ptr.on_cursor_moved(
        wire_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(hover_wire.effect, "hover_wire");
    assert!(app.starfield().hovered_wire.is_some());

    let ribbon_pt = dl
        .hits
        .regions()
        .iter()
        .find_map(|r| match r.target {
            HitTarget::RibbonStage(idx) => {
                let pt = r.shape.anchor_point();
                (dl.hits.hit_test(pt[0], pt[1]) == Some(HitTarget::RibbonStage(idx)))
                    .then_some((idx, pt))
            }
            _ => None,
        })
        .expect("visible RibbonStage hit region");
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let hover_rib = ptr.on_cursor_moved(
        ribbon_pt.1,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(hover_rib.effect, "hover_ribbon");
    assert_eq!(app.starfield().hovered_ribbon_span, Some(ribbon_pt.0));
    assert!(app.starfield().hovered_wire.is_none());

    // 2. Shift+Click on a peer Starfield node focuses without recentering `center_id`.
    let (peer_id, peer_pt) = dl
        .hits
        .regions()
        .iter()
        .find_map(|r| match r.target {
            HitTarget::Node(id) if id != boot_hero => {
                let pt = r.shape.anchor_point();
                (dl.hits.hit_test(pt[0], pt[1]) == Some(HitTarget::Node(id))).then_some((id, pt))
            }
            _ => None,
        })
        .expect("visible peer node");
    let shift_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: peer_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods {
                shift: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(shift_res.handled);
    assert_eq!(shift_res.effect, "shift_focus_node");
    assert_eq!(app.starfield().focus_id, ClusterEndpoint::Node(peer_id));
    assert_eq!(
        app.nav().center_id,
        boot_hero,
        "Shift+Click must preserve Hero center_id"
    );

    // 3. Plain Click promotes `peer_id` to Hero (`center_id`).
    let click_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: peer_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(click_res.handled);
    assert_eq!(click_res.effect, "click_node");
    assert_eq!(app.nav().center_id, peer_id);

    // 4. Two physical left-clicks within <= 320 ms & <= 6 px on Poly Filter dive into BodeEq Lens!
    let poly_filter = find_node(&app, "Poly Filter");
    app.commit_center(poly_filter);
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let filter_pt = find_unobstructed_target_point(&dl, HitTarget::Node(poly_filter));
    let t0 = Instant::now();
    ptr.on_cursor_moved(
        filter_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        false,
        t0 + Duration::from_millis(25),
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);

    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let second_click = [filter_pt[0] + 2.0, filter_pt[1] - 1.5];
    ptr.on_cursor_moved(
        second_click,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    let dive_res = ptr.on_mouse_button(
        PointerButtonKind::Left,
        true,
        t0 + Duration::from_millis(140),
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        false,
        t0 + Duration::from_millis(160),
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(dive_res.effect, "dblclick_node");
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    assert_eq!(app.starfield().lens_stack.len(), 1);

    // 5. Mouse Back & Forward buttons pop and restore `lens_stack` history!
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let back_res = ptr.on_mouse_button(
        PointerButtonKind::Back,
        true,
        t0 + Duration::from_millis(300),
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(back_res.effect, "pop_lens");
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);

    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let fwd_res = ptr.on_mouse_button(
        PointerButtonKind::Forward,
        true,
        t0 + Duration::from_millis(400),
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(fwd_res.effect, "forward_lens");
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    assert_eq!(app.starfield().lens_stack.len(), 1);
}

#[test]
fn empty_sky_drag_pan_and_cursor_anchored_wheel_and_pinch_zoom() {
    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    let view0 = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let xform0 = StarfieldTransform::compute(dl.viewport, &view0.starfield);
    let sky_pt = find_open_sky_point(&dl);
    let undo_before = app.undo_depth();

    // 1. Left-drag on EmptySky pans camera smoothly in inverse-zoom world units without Undo noise.
    let pan_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: sky_pt,
            to: [sky_pt[0] + 120.0, sky_pt[1] - 75.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(pan_res.effect, "map_pan");
    assert_eq!(app.undo_depth(), undo_before);
    let view1 = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let xform1 = StarfieldTransform::compute(dl.viewport, &view1.starfield);
    assert!(((xform1.pan_x - xform0.pan_x) - (-120.0 / xform0.zoom)).abs() < 1.5);
    assert!(((xform1.pan_y - xform0.pan_y) - (75.0 / xform0.zoom)).abs() < 1.5);

    // 2. Middle-drag also pans EmptySky.
    let sky_pt2 = find_open_sky_point(&dl);
    let mid_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: sky_pt2,
            to: [sky_pt2[0] - 60.0, sky_pt2[1] + 40.0],
            button: PointerButtonKind::Middle,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(mid_res.effect, "map_pan");

    // 3. Cursor-anchored wheel zoom & trackpad pinch keep the world point under cursor stationary!
    let anchor_cursor = [410.0_f32, 285.0_f32];
    let view_pre_zoom = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let xform_pre = StarfieldTransform::compute(dl.viewport, &view_pre_zoom.starfield);
    let screen_to_world = |xf: &StarfieldTransform, p: [f32; 2]| -> [f32; 2] {
        let cx = xf.canvas_rect.x + xf.canvas_rect.w * 0.5;
        let cy = xf.canvas_rect.y + xf.canvas_rect.h * 0.5;
        [
            xf.pan_x + (p[0] - cx) / xf.zoom,
            xf.pan_y + (p[1] - cy) / xf.zoom,
        ]
    };
    let world_under_cursor_before = screen_to_world(&xform_pre, anchor_cursor);

    ptr.on_cursor_moved(
        anchor_cursor,
        PointerMods::default(),
        &mut app,
        &view_pre_zoom,
        &dl.hits,
        dl.viewport,
    );
    let wheel_res = ptr.on_mouse_wheel(
        0.0,
        3.0,
        PointerMods::default(),
        &mut app,
        &view_pre_zoom,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(wheel_res.effect, "map_zoom");

    let view_mid_zoom = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let xform_mid = StarfieldTransform::compute(dl.viewport, &view_mid_zoom.starfield);
    let world_after_wheel = screen_to_world(&xform_mid, anchor_cursor);
    assert!(
        (world_after_wheel[0] - world_under_cursor_before[0]).abs() < 1e-2
            && (world_after_wheel[1] - world_under_cursor_before[1]).abs() < 1e-2,
        "wheel zoom must keep world point stationary: before={world_under_cursor_before:?}, after={world_after_wheel:?}"
    );

    let pinch_res = ptr.on_pinch_gesture(-0.25, &mut app, &view_mid_zoom, &dl.hits, dl.viewport);
    assert_eq!(pinch_res.effect, "map_zoom");
    let view_post_pinch = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let xform_post = StarfieldTransform::compute(dl.viewport, &view_post_pinch.starfield);
    let world_after_pinch = screen_to_world(&xform_post, anchor_cursor);
    assert!(
        (world_after_pinch[0] - world_under_cursor_before[0]).abs() < 1e-2
            && (world_after_pinch[1] - world_under_cursor_before[1]).abs() < 1e-2,
        "pinch zoom must keep world point stationary: before={world_under_cursor_before:?}, after={world_after_pinch:?}"
    );

    // 4. Zoom bounds clamp strictly inside `[0.35x, 2.20x]`.
    for _ in 0..16 {
        let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        ptr.on_mouse_wheel(
            0.0,
            6.0,
            PointerMods::default(),
            &mut app,
            &vw,
            &dl.hits,
            dl.viewport,
        );
    }
    assert!((POINTER_CAM_ZOOM_MAX - 2.20).abs() < 1e-4);
    assert!((app.starfield().cam_zoom - POINTER_CAM_ZOOM_MAX).abs() < 1e-4);

    for _ in 0..20 {
        let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        ptr.on_mouse_wheel(
            0.0,
            -6.0,
            PointerMods::default(),
            &mut app,
            &vw,
            &dl.hits,
            dl.viewport,
        );
    }
    assert!((app.starfield().cam_zoom - POINTER_CAM_ZOOM_MIN).abs() < 1e-4);
}

#[test]
fn right_click_context_radial_and_compound_subring_marking_menu_flick() {
    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    // 1. Quick right-click (`< 38 px`) on Poly Filter opens radial and leaves it open!
    let poly_filter = find_node(&app, "Poly Filter");
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let filter_pt = find_unobstructed_target_point(&dl, HitTarget::Node(poly_filter));
    let t0 = Instant::now();

    ptr.on_cursor_moved(
        filter_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    let down_res = ptr.on_mouse_button(
        PointerButtonKind::Right,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(down_res.effect, "open_context_radial");
    assert!(app.radial().is_some());

    // Drag 16 px (`> 6 px` overlay threshold, `< 38 px` flick activation): verify live ring & ray overlay!
    let view_open = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    ptr.on_cursor_moved(
        [filter_pt[0] + 16.0, filter_pt[1]],
        PointerMods::default(),
        &mut app,
        &view_open,
        &dl.hits,
        dl.viewport,
    );
    assert!(ptr.has_visual_overlay());
    let mut dl_without_ptr = DisplayList::new(VP_W, VP_H, 1.0);
    populate_display_list_with_pointer(
        &mut dl_without_ptr,
        &view_open,
        VP_W,
        VP_H,
        1.0,
        &Theme::from_id(view_open.theme),
        None,
        None,
    );
    let view_with_ray = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    assert!(
        dl.overlay.curve_vertices.len() > dl_without_ptr.overlay.curve_vertices.len(),
        "active right-hold drag > 6 px must emit dashed 38 px threshold ring + ray on Overlay"
    );

    // Release inside `< 38 px` keeps radial open!
    ptr.on_mouse_button(
        PointerButtonKind::Right,
        false,
        t0 + Duration::from_millis(50),
        None,
        PointerMods::default(),
        &mut app,
        &view_with_ray,
        &dl.hits,
        dl.viewport,
    );
    assert!(
        app.radial().is_some(),
        "releasing right-click inside 38 px must keep context radial open"
    );

    // Dismiss radial via ModalBackdrop click.
    let backdrop_pt = [20.0, 20.0];
    let close_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: backdrop_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(close_res.handled);
    assert!(app.radial().is_none());

    // 2. Compound two-stroke `>= 38 px` Marking-Menu Flick across a composable Sub-Ring!
    // Dive into `Drums Bus`, right-hold on its Bus Core / Fader (`Bus Mix` radial) -> stroke 1
    // (`>= 38 px`) into `[Sends ▸]` / `[Inserts ▸]` SubRing -> resets flick_origin -> stroke 2
    // (`>= 38 px`) into a child Return/Insert petal -> release commits & closes in one hold!
    let drums_bus = find_node(&app, "Drums Bus");
    let _ = app.pointer_click_node(drums_bus, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    let view_bus = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let bus_handle_pt = dl
        .hits
        .find_region(HitTarget::LensHandle {
            kind: LENS_HANDLE_BUS_CORE,
            index: 0,
        })
        .or_else(|| {
            dl.hits.find_region(HitTarget::LensHandle {
                kind: LENS_HANDLE_FADER,
                index: 0,
            })
        })
        .expect("Drums Bus core or fader handle")
        .shape
        .anchor_point();

    ptr.on_cursor_moved(
        bus_handle_pt,
        PointerMods::default(),
        &mut app,
        &view_bus,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Right,
        true,
        t0 + Duration::from_millis(200),
        None,
        PointerMods::default(),
        &mut app,
        &view_bus,
        &dl.hits,
        dl.viewport,
    );
    let view_root_ring = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let root_halo = view_root_ring
        .radial
        .as_ref()
        .expect("Drums Bus context radial open");
    let root_title = root_halo.title.clone();

    let subring_petal_idx = app
        .radial()
        .expect("active radial session")
        .petals
        .iter()
        .position(|p| {
            p.label.contains("Inserts")
                || matches!(p.role, PetalRole::Action(RadialEffect::PushSubRing(_)))
        })
        .expect("Drums Bus radial has composable Sends/Inserts SubRing petal");
    let petal_arc_angle = |dl_ref: &DisplayList, idx: usize| -> f32 {
        dl_ref
            .hits
            .regions()
            .iter()
            .find_map(|r| match (r.target, r.shape) {
                (
                    HitTarget::RadialPetal(i),
                    HitShape::AnnulusArc {
                        start_rad,
                        sweep_rad,
                        ..
                    },
                ) if i == idx => Some(start_rad + sweep_rad * 0.5),
                _ => None,
            })
            .expect("AnnulusArc sector for RadialPetal")
    };
    let subring_angle = petal_arc_angle(&dl, subring_petal_idx);

    // Stroke 1: cross `>= 38 px` (`48 px`) along `subring_angle` -> enters sub-ring & resets flick_origin!
    let stroke1_pos = [
        bus_handle_pt[0] + (MARKING_FLICK_THRESHOLD_PX + 10.0) * subring_angle.cos(),
        bus_handle_pt[1] + (MARKING_FLICK_THRESHOLD_PX + 10.0) * subring_angle.sin(),
    ];
    let stroke1_res = ptr.on_cursor_moved(
        stroke1_pos,
        PointerMods::default(),
        &mut app,
        &view_root_ring,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(stroke1_res.effect, "marking_flick_subring");
    let view_sub_ring = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let sub_halo = view_sub_ring
        .radial
        .as_ref()
        .expect("composable sub-ring open after first flick stroke");
    assert_ne!(
        sub_halo.title, root_title,
        "entering SubRing must advance radial ring"
    );

    // Find a leaf Action petal in the newly opened sub-ring!
    let child_action_idx = app
        .radial()
        .expect("active sub-ring session")
        .petals
        .iter()
        .position(|p| {
            matches!(
                p.role,
                PetalRole::Action(ref eff) if !matches!(eff, RadialEffect::PushSubRing(_))
            )
        })
        .expect("sub-ring has leaf Action petal");
    let child_angle = petal_arc_angle(&dl, child_action_idx);

    let nodes_before = app.project().graph.nodes().len();
    let wires_before_flick = app.project().graph.wires().len();
    // Stroke 2: from reset `flick_origin` (`stroke1_pos`), flick `48 px` along `child_angle` and release!
    let stroke2_pos = [
        stroke1_pos[0] + (MARKING_FLICK_THRESHOLD_PX + 10.0) * child_angle.cos(),
        stroke1_pos[1] + (MARKING_FLICK_THRESHOLD_PX + 10.0) * child_angle.sin(),
    ];
    let stroke2_res = ptr.on_cursor_moved(
        stroke2_pos,
        PointerMods::default(),
        &mut app,
        &view_sub_ring,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(stroke2_res.effect, "marking_flick_aim");

    let view_aimed = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let release_res = ptr.on_mouse_button(
        PointerButtonKind::Right,
        false,
        t0 + Duration::from_millis(320),
        None,
        PointerMods::default(),
        &mut app,
        &view_aimed,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(release_res.effect, "marking_flick_execute");
    assert!(
        app.radial().is_none(),
        "compound two-stroke flick must close radial on leaf action commit"
    );
    assert!(
        app.project().graph.nodes().len() > nodes_before
            || app.project().graph.wires().len() > wires_before_flick
            || app.sheet().is_some(),
        "compound flick leaf action on Bus radial must execute its send/insert/sheet command"
    );
}

#[test]
fn port_magnetic_18px_drag_to_patch_connects_nodes_with_live_cord_overlay() {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let mut proj = Project::new("Patch Rig");
    let master_id = proj.graph.master_bus_id().expect("Master bus");
    let vco_id = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .expect("insert Lead VCO");
    let mut app = App::from_project(proj, io);
    app.commit_center(master_id);
    let telemetry = AudioTelemetry::default();

    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);

    let src_port_pt = dl
        .hits
        .port_center(vco_id, true)
        .expect("Lead VCO output port in HitMap");
    let dst_port_pt = dl
        .hits
        .port_center(master_id, false)
        .expect("Master input port in HitMap");

    let wires_before = app.project().graph.wires().len();
    let t0 = Instant::now();

    // Begin left-drag on VCO output port.
    ptr.on_cursor_moved(
        src_port_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    let down_res = ptr.on_mouse_button(
        PointerButtonKind::Left,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(down_res.effect, "patch_cord_preview");

    // Drag to 14.5 px left of `dst_port_pt` — strictly outside the 10 px raw port circle and outside
    // the Master card body, yet inside the `+18.0 px` magnetic snap halo!
    let magnetic_hover = [dst_port_pt[0] - 14.5, dst_port_pt[1]];
    assert!(
        (magnetic_hover[0] - dst_port_pt[0]).abs() <= MAGNETIC_PORT_SNAP_RADIUS_PX,
        "probe is inside +18 px magnetic snap halo"
    );
    let move_res = ptr.on_cursor_moved(
        magnetic_hover,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(move_res.effect, "patch_cord_preview");
    assert_eq!(move_res.target, Some(HitTarget::Node(master_id)));
    assert!(ptr.has_visual_overlay());

    // Verify live Bezier cord + radial_glow snap halo emit onto DisplayList::overlay!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    assert!(
        !dl.overlay.curve_vertices.is_empty() && !dl.overlay.quads.is_empty(),
        "magnetic drag-to-patch must render Bezier cord curves and radial_glow snap halo on Overlay"
    );

    // Release at the +14.5 px magnetically snapped point -> creates signal wire!
    let view_snapped = app.workspace_view(&telemetry);
    let up_res = ptr.on_mouse_button(
        PointerButtonKind::Left,
        false,
        t0 + Duration::from_millis(90),
        None,
        PointerMods::default(),
        &mut app,
        &view_snapped,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(up_res.effect, "connect_ports");
    assert!(up_res.outcome.created_wire.is_some());
    assert_eq!(app.project().graph.wires().len(), wires_before + 1);
}

#[test]
fn lens_2d_and_1d_continuous_drags_coalesce_undo_and_tether_compact_radials() {
    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    // =========================================================================
    // 1. SoundstageMacro::Bus (`Master Out`) 2D Medallion drag + Width wheel + Dive
    // =========================================================================
    let master_id = app.project().graph.master_bus_id().expect("Master bus");
    let _ = app.pointer_click_node(master_id, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let read_first_bus_strip = |vw: &WorkspaceView| -> (f32, f32, f32) {
        let Some(lens) = &vw.lens else {
            panic!("expected Master Out lens");
        };
        let LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus { bus_strips, .. }) =
            &lens.body
        else {
            panic!("expected Bus SoundstageMacro lens");
        };
        let s = &bus_strips[0];
        (s.pan, s.gain_db, s.width)
    };
    let (pan_before, gain_before, width_before) = read_first_bus_strip(&view);
    let orb_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
    );

    let undo_before_orb = app.undo_depth();
    let t0 = Instant::now();
    ptr.on_cursor_moved(
        orb_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    for step in 1..=8 {
        let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        let p = [
            orb_pt[0] + (step as f32) * 11.0,
            orb_pt[1] - (step as f32) * 7.5,
        ];
        ptr.on_cursor_moved(
            p,
            PointerMods::default(),
            &mut app,
            &vw,
            &dl.hits,
            dl.viewport,
        );
    }
    let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        false,
        t0 + Duration::from_millis(120),
        None,
        PointerMods::default(),
        &mut app,
        &vw,
        &dl.hits,
        dl.viewport,
    );

    let view_after_orb = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (pan_after, gain_after, _) = read_first_bus_strip(&view_after_orb);
    assert!(
        (pan_after - pan_before).abs() > 0.05 && (gain_after - gain_before).abs() > 0.4,
        "2D Soundstage medallion drag must update BOTH pan ({pan_before}->{pan_after}) and gain ({gain_before}->{gain_after})"
    );
    assert_eq!(
        app.undo_depth(),
        undo_before_orb + 1,
        "8-frame dual-parameter Soundstage 2D drag must coalesce into strictly 1 Undo entry"
    );

    // Single Undo restores BOTH pan and gain to exact pre-drag values!
    app.apply(Action::Undo).expect("undo 2D Soundstage drag");
    let view_undone = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (pan_restored, gain_restored, _) = read_first_bus_strip(&view_undone);
    assert!((pan_restored - pan_before).abs() < 1e-4);
    assert!((gain_restored - gain_before).abs() < 1e-3);

    // Wheel over Soundstage adjusts stereo Width!
    let wheel_w = ptr.on_mouse_wheel(
        0.0,
        2.0,
        PointerMods::default(),
        &mut app,
        &view_undone,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(wheel_w.effect, "wheel_soundstage_width");
    let view_after_width = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (_, _, width_after) = read_first_bus_strip(&view_after_width);
    assert!((width_after - width_before).abs() > 1e-3);

    // Double-click a feeder inside Master Out dives deeper on `lens_stack`!
    if let Some(feeder_reg) = dl.hits.find_region(HitTarget::LensHandle {
        kind: LENS_HANDLE_BUS_FEEDER,
        index: 0,
    }) {
        let feeder_pt = feeder_reg.shape.anchor_point();
        let dive_feeder = ptr.dispatch_gesture(
            SyntheticPointerGesture::DblClick {
                pos: feeder_pt,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &telemetry,
            &mut dl,
            VP_W,
            VP_H,
            1.0,
        );
        assert!(dive_feeder.handled);
        assert_eq!(app.starfield().lens_stack.len(), 2);
        assert!(app.pop_lens());
    }
    assert!(app.pop_lens());

    // =========================================================================
    // 2. BodeEq (`Poly Filter`) 2D handle drag + Shift 0.2x precision + Compact Radial
    // =========================================================================
    let filter_id = find_node(&app, "Poly Filter");
    let _ = app.pointer_click_node(filter_id, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let read_bode_xy = |vw: &WorkspaceView| -> (f32, f32) {
        let LensBodyView::BodeEq(b) = &vw.lens.as_ref().unwrap().body else {
            panic!("expected BodeEq lens");
        };
        (b.plot.params[1].base_norm, b.plot.params[2].base_norm)
    };
    let (x0, y0) = read_bode_xy(&view);
    let bode_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
    );

    let undo_before_bode = app.undo_depth();
    ptr.on_cursor_moved(
        bode_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    for step in 1..=10 {
        let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        ptr.on_cursor_moved(
            [
                bode_pt[0] + (step as f32) * 10.0,
                bode_pt[1] - (step as f32) * 8.0,
            ],
            PointerMods::default(),
            &mut app,
            &vw,
            &dl.hits,
            dl.viewport,
        );
    }
    let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        false,
        t0 + Duration::from_millis(100),
        None,
        PointerMods::default(),
        &mut app,
        &vw,
        &dl.hits,
        dl.viewport,
    );
    let view_bode_coarse = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (x_coarse, y_coarse) = read_bode_xy(&view_bode_coarse);
    let coarse_dx = (x_coarse - x0).abs();
    let coarse_dy = (y_coarse - y0).abs();
    assert!(coarse_dx > 0.04 && coarse_dy > 0.04);
    assert_eq!(
        app.undo_depth(),
        undo_before_bode + 1,
        "10-frame BodeEq Cutoff+Resonance 2D drag must coalesce into 1 Undo entry"
    );

    // Undo and repeat the exact same pixel drag with `Shift` (`0.2x` fine precision)!
    app.apply(Action::Undo).expect("undo coarse BodeEq drag");
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let bode_pt_fine = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
    );
    let fine_mods = PointerMods {
        shift: true,
        ..PointerMods::default()
    };
    let fine_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: bode_pt_fine,
            to: [bode_pt_fine[0] + 100.0, bode_pt_fine[1] - 80.0],
            button: PointerButtonKind::Left,
            mods: fine_mods,
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(fine_res.effect, "drag_dsp_2d");
    let view_bode_fine = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (x_fine, y_fine) = read_bode_xy(&view_bode_fine);
    assert!(
        (x_fine - x0).abs() > 0.005 && (x_fine - x0).abs() < coarse_dx * 0.45,
        "Shift fine-precision 2D drag must move ~0.2x as far as coarse drag"
    );
    assert!((y_fine - y0).abs() > 0.005 && (y_fine - y0).abs() < coarse_dy * 0.45);

    // Click Filter Mode pill inside BodeEq.
    let mode_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_FILTER_MODE,
            index: 0,
        },
    );
    let mode_click = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: mode_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(mode_click.handled);

    // Compact Tethered Lens Radial: right-click handle inside BodeEq to open element-anchored
    // `RadialAnchor::Drawer` radial and verify 0.0 px collision with the 44 px Lens header bar!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let handle_for_radial = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
    );
    let open_lens_rad = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: handle_for_radial,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(open_lens_rad.handled);
    let view_lens_radial = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    assert!(view_lens_radial.radial.is_some());
    let stage_rect = active_lens_stage_rect(&view_lens_radial, Rect::new(0.0, 0.0, VP_W, VP_H));
    let header_bottom = stage_rect.y + LENS_HEADER_H_PX;
    let petal_capsules: Vec<Rect> = dl
        .hits
        .regions()
        .iter()
        .filter_map(|r| match (r.target, r.shape) {
            (HitTarget::RadialPetal(_), HitShape::Rect(rc)) => Some(rc),
            _ => None,
        })
        .collect();
    assert!(!petal_capsules.is_empty());
    for capsule in petal_capsules {
        assert!(
            capsule.y >= header_bottom - 0.5,
            "compact Lens radial petal capsule top ({:.1}) must never overlap Lens header bottom ({:.1})",
            capsule.y,
            header_bottom
        );
    }
    app.close_modal();
    assert!(app.pop_lens());

    // =========================================================================
    // 3. PhraseBloom (`Notes`) 2D cross-step note move + dblclick insert + Undo coalescing
    // =========================================================================
    let notes_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| matches!(n.body, NodeBody::Notes(_)))
        .map(|(&id, _)| id)
        .expect("Notes node in canonical studio project");
    let _ = app.pointer_click_node(notes_id, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    let view_notes = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let read_note0 = |vw: &WorkspaceView| -> (usize, u32, u8) {
        let LensBodyView::PhraseBloom(PhraseBloomLensView { spans, .. }) =
            &vw.lens.as_ref().unwrap().body
        else {
            panic!("expected PhraseBloom lens");
        };
        (
            spans.len(),
            spans[0].start_tick,
            spans[0]
                .midi_pitches
                .first()
                .or_else(|| spans[0].midi_notes.first())
                .copied()
                .unwrap_or(60),
        )
    };
    let (count_before, tick_before, midi_before) = read_note0(&view_notes);
    let note_reg = dl
        .hits
        .find_region(HitTarget::LensHandle {
            kind: LENS_HANDLE_NOTE_EVENT,
            index: 0,
        })
        .expect("first note event handle in PhraseBloom");
    let HitShape::Rect(note_rect) = note_reg.shape else {
        panic!("expected Rect for PhraseBloom note handle");
    };
    // Grab near note center (away from the right-edge gate resize handle).
    let grab_pt = [
        note_rect.x + (note_rect.w * 0.35).min(note_rect.w - 10.0).max(2.0),
        note_rect.y + note_rect.h * 0.5,
    ];

    let undo_before_note = app.undo_depth();
    ptr.on_cursor_moved(
        grab_pt,
        PointerMods::default(),
        &mut app,
        &view_notes,
        &dl.hits,
        dl.viewport,
    );
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view_notes,
        &dl.hits,
        dl.viewport,
    );
    for step in 1..=8 {
        let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        ptr.on_cursor_moved(
            [
                grab_pt[0] + (step as f32) * 24.0,
                grab_pt[1] - (step as f32) * 6.0,
            ],
            PointerMods::default(),
            &mut app,
            &vw,
            &dl.hits,
            dl.viewport,
        );
    }
    let vw = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    ptr.on_mouse_button(
        PointerButtonKind::Left,
        false,
        t0 + Duration::from_millis(120),
        None,
        PointerMods::default(),
        &mut app,
        &vw,
        &dl.hits,
        dl.viewport,
    );

    let view_notes_moved = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (count_after_drag, tick_after, midi_after) = read_note0(&view_notes_moved);
    assert_eq!(count_after_drag, count_before);
    assert!(
        tick_after != tick_before && midi_after != midi_before,
        "2D PhraseBloom note drag must move across steps ({tick_before}->{tick_after}) and pitch ({midi_before}->{midi_after})"
    );
    assert_eq!(
        app.undo_depth(),
        undo_before_note + 1,
        "cross-step 2D PhraseBloom note drag must coalesce into strictly 1 Undo entry"
    );

    // Double-click an empty spot in the piano roll to insert a new note!
    let empty_roll_pt = 'probe: {
        for y in (260..520).step_by(28) {
            for x in (480..1180).step_by(55) {
                let fx = x as f32;
                let fy = y as f32;
                if dl.hits.hit_test(fx, fy) == Some(HitTarget::LensStage) {
                    break 'probe [fx, fy];
                }
            }
        }
        panic!("expected empty piano-roll cell in PhraseBloom");
    };
    let dbl_roll = ptr.dispatch_gesture(
        SyntheticPointerGesture::DblClick {
            pos: empty_roll_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(dbl_roll.effect, "toggle_phrase_note");
    let view_notes_inserted = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (count_after_insert, _, _) = read_note0(&view_notes_inserted);
    assert_eq!(count_after_insert, count_before + 1);

    // Activate COMPOSE continuation halo inside PhraseBloom via the `[a] Compose` toolbar pill and click a continuation petal!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let compose_pill_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_PHRASE_COMPOSE,
            index: 0,
        },
    );
    let enter_compose = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: compose_pill_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(enter_compose.effect, "toggle_phrase_compose");
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    if let Some(compose_petal_reg) = dl
        .hits
        .regions()
        .iter()
        .find(|r| matches!(r.target, HitTarget::RadialPetal(_)))
    {
        let pt = compose_petal_reg.shape.anchor_point();
        let compose_click = ptr.dispatch_gesture(
            SyntheticPointerGesture::Click {
                pos: pt,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &telemetry,
            &mut dl,
            VP_W,
            VP_H,
            1.0,
        );
        assert!(compose_click.handled);
    }
}

#[test]
fn waveform_slice_marker_drag_wheel_zoom_pan_and_corner_moon_chrome_clicks() {
    use cadence_app::view::WaveformSliceLensView;
    use cadence_core::graph::{InPort, OutPort, WirePayload};
    use cadence_core::rack::SamplerModule;
    use cadence_core::sampler::{SampleLoopMode, SampleSlice};

    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let frames = 48_000usize;
    io.insert_sample(
        "/virtual/studio/chop.wav",
        synth_stereo_sample("/virtual/studio/chop.wav", "chop.wav", frames, 2),
    );

    let mut proj = canonical_open_graph_project();
    let master_id = proj.graph.master_bus_id().unwrap();
    let sampler_id = proj
        .graph
        .insert_node(
            "Chop Sampler",
            NodeBody::Sampler(SamplerModule {
                path: Some("/virtual/studio/chop.wav".into()),
                sample_start: 0,
                sample_end: frames,
                loop_mode: SampleLoopMode::Forward,
                loop_start: 8_000,
                loop_end: 40_000,
                slices: vec![
                    SampleSlice {
                        frame: 0,
                        label: Some("S1".into()),
                    },
                    SampleSlice {
                        frame: 16_000,
                        label: Some("S2".into()),
                    },
                ],
                ..SamplerModule::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sampler_id, OutPort::Out),
            (master_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.hydrate_loaded_samples();
    let telemetry = AudioTelemetry::default();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    // 1. Click a Corner Moon and a Top Chrome control in Map mode.
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let moon_pt = dl
        .hits
        .regions()
        .iter()
        .find_map(|r| match r.target {
            HitTarget::CornerMoon { quadrant, index } => {
                let pt = r.shape.anchor_point();
                (dl.hits.hit_test(pt[0], pt[1]) == Some(HitTarget::CornerMoon { quadrant, index }))
                    .then_some(pt)
            }
            _ => None,
        })
        .expect("visible CornerMoon target");
    let moon_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: moon_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(moon_res.handled);

    if app.modals().is_open() {
        app.close_modal();
    }

    // 2. Dive into Chop Sampler (`WaveformSlice`): wheel zoom, Shift+Wheel pan, and slice marker drag!
    let _ = app.pointer_click_node(sampler_id, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    let view_wave = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let read_wave = |vw: &WorkspaceView| -> (usize, usize, usize) {
        let LensBodyView::WaveformSlice(WaveformSliceLensView {
            view_start,
            view_end,
            slices,
            ..
        }) = &vw.lens.as_ref().unwrap().body
        else {
            panic!("expected WaveformSlice lens");
        };
        (*view_start, *view_end, slices[1].frame)
    };
    let (vs0, ve0, s2_before) = read_wave(&view_wave);
    assert_eq!(ve0 - vs0, frames);

    ptr.on_cursor_moved(
        [720.0, 420.0],
        PointerMods::default(),
        &mut app,
        &view_wave,
        &dl.hits,
        dl.viewport,
    );
    let zoom_in = ptr.on_mouse_wheel(
        0.0,
        2.0,
        PointerMods::default(),
        &mut app,
        &view_wave,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(zoom_in.effect, "wheel_sampler_viewport");
    let view_zoomed = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (vs1, ve1, _) = read_wave(&view_zoomed);
    assert!(
        ve1 - vs1 < ve0 - vs0,
        "wheel in WaveformSlice zooms viewport in"
    );

    let pan_wave = ptr.on_mouse_wheel(
        0.0,
        -2.0,
        PointerMods {
            shift: true,
            ..PointerMods::default()
        },
        &mut app,
        &view_zoomed,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(pan_wave.effect, "wheel_sampler_viewport");

    // Drag slice 1 (`S2`) marker with single-entry Undo coalescing!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    if let Some(slice_reg) = dl.hits.find_region(HitTarget::LensHandle {
        kind: cadence_app::view::prelude::LENS_HANDLE_SLICE,
        index: 1,
    }) {
        let s_pt = slice_reg.shape.anchor_point();
        let undo_before_slice = app.undo_depth();
        let drag_slice = ptr.dispatch_gesture(
            SyntheticPointerGesture::Drag {
                from: s_pt,
                to: [s_pt[0] + 95.0, s_pt[1]],
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &telemetry,
            &mut dl,
            VP_W,
            VP_H,
            1.0,
        );
        assert_eq!(drag_slice.effect, "drag_sampler_marker");
        let view_sliced = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        let (_, _, s2_after) = read_wave(&view_sliced);
        assert_ne!(s2_after, s2_before);
        assert_eq!(app.undo_depth(), undo_before_slice + 1);
    }
}

#[test]
fn four_band_eq_bode_handles_drag_exact_band_parameters_via_pointer_controller() {
    use cadence_core::graph::{InPort, OutPort, ParamId, ParamTarget, WirePayload};
    use cadence_core::mixer::EqPatch;

    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let mut proj = canonical_open_graph_project();
    let master_id = proj.graph.master_bus_id().unwrap();
    let eq_id = proj
        .graph
        .insert_node(
            "Surgical EQ",
            NodeBody::Eq(EqPatch {
                hpf_hz: 60.0,
                low_db: 0.0,
                mid_db: 0.0,
                mid_hz: 1_000.0,
                mid_q: 1.2,
                high_db: 0.0,
            }),
        )
        .expect("insert Surgical EQ");
    proj.graph
        .connect_wire(
            (eq_id, OutPort::Out),
            (master_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("wire Surgical EQ -> Master");

    let mut app = App::from_project(proj, io);
    let telemetry = AudioTelemetry {
        sample_rate: 48_000,
        ..AudioTelemetry::default()
    };
    let _ = app.pointer_click_node(eq_id, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);

    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    let read_all_eq = |app: &App| -> [f32; 6] {
        std::array::from_fn(|i| {
            app.read_param_norm(ParamTarget::node(eq_id, ParamId(i as u16)))
                .expect("EQ param norm")
        })
    };

    // Handle 0 (`HPF`): drag right (+X) and down (+Y jitter) -> strictly increases `HPF Hz` (`0`)!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let h0_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
    );
    let before_h0 = read_all_eq(&app);
    let res_h0 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: h0_pt,
            to: [h0_pt[0] + 110.0, h0_pt[1] + 40.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_h0.effect, "drag_dsp_2d");
    let after_h0 = read_all_eq(&app);
    assert!(
        after_h0[0] > before_h0[0] + 0.03,
        "HPF Hz must increase on +X drag"
    );
    for unchanged in [1, 2, 3, 4, 5] {
        assert!(
            (after_h0[unchanged] - before_h0[unchanged]).abs() < 1e-5,
            "Handle 0 drag must not mutate EQ param {unchanged}"
        );
    }

    // Handle 1 (`Low Shelf`): drag upward (-Y) with +X jitter -> strictly boosts `Low Gain` (`1`)!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let h1_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 1,
        },
    );
    let before_h1 = read_all_eq(&app);
    let res_h1 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: h1_pt,
            to: [h1_pt[0] + 35.0, h1_pt[1] - 90.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_h1.effect, "drag_dsp_2d");
    let after_h1 = read_all_eq(&app);
    assert!(
        after_h1[1] > before_h1[1] + 0.03,
        "Low Gain must boost on upward drag"
    );
    for unchanged in [0, 2, 3, 4, 5] {
        assert!(
            (after_h1[unchanged] - before_h1[unchanged]).abs() < 1e-5,
            "Handle 1 drag must not mutate EQ param {unchanged}"
        );
    }

    // Handle 2 (`Mid Peak`): drag right (+X) and downward (+Y) -> increases `Mid Freq` (`3`) & cuts `Mid Gain` (`2`)!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let h2_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 2,
        },
    );
    let before_h2 = read_all_eq(&app);
    let res_h2 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: h2_pt,
            to: [h2_pt[0] + 95.0, h2_pt[1] + 85.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_h2.effect, "drag_dsp_2d");
    let after_h2 = read_all_eq(&app);
    assert!(
        after_h2[3] > before_h2[3] + 0.03,
        "Mid Freq must increase on +X drag"
    );
    assert!(
        after_h2[2] < before_h2[2] - 0.03,
        "Mid Gain must cut on downward drag"
    );
    for unchanged in [0, 1, 4, 5] {
        assert!(
            (after_h2[unchanged] - before_h2[unchanged]).abs() < 1e-5,
            "Handle 2 drag must not mutate EQ param {unchanged}"
        );
    }

    // Handle 3 (`High Shelf`): drag upward (-Y) with -X jitter -> strictly boosts `High Gain` (`5`)!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let h3_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 3,
        },
    );
    let before_h3 = read_all_eq(&app);
    let res_h3 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: h3_pt,
            to: [h3_pt[0] - 40.0, h3_pt[1] - 95.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_h3.effect, "drag_dsp_2d");
    let after_h3 = read_all_eq(&app);
    assert!(
        after_h3[5] > before_h3[5] + 0.03,
        "High Gain must boost on upward drag"
    );
    for unchanged in [0, 1, 2, 3, 4] {
        assert!(
            (after_h3[unchanged] - before_h3[unchanged]).abs() < 1e-5,
            "Handle 3 drag must not mutate EQ param {unchanged}"
        );
    }
}

#[test]
fn headless_metal_renders_compact_lens_radial_flick_ray_and_magnetic_patch_cord_overlays() {
    use cadence_gui::headless::{save_rgba8_png, HeadlessGpu};
    use std::path::PathBuf;

    let count_changed_pixels = |a: &[u8], b: &[u8]| -> usize {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0.iter())
            .filter(|(pa, pb)| {
                pa[0].abs_diff(pb[0]) > 12
                    || pa[1].abs_diff(pb[1]) > 12
                    || pa[2].abs_diff(pb[2]) > 12
            })
            .count()
    };

    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/pointer_overlay_previews");
    std::fs::create_dir_all(&out_dir).expect("create pointer_overlay_previews dir");

    let mut gpu = HeadlessGpu::new(VP_W as u32, VP_H as u32).expect("init HeadlessGpu");

    // 1. Compact Tethered Lens Radial + live Marking-Menu Flick ray & 38 px threshold ring inside BodeEq.
    {
        let (mut app, telemetry) = build_studio_app();
        let filter_id = find_node(&app, "Poly Filter");
        let _ = app.pointer_click_node(filter_id, false, true);
        let mut dl_base = DisplayList::new(VP_W, VP_H, 1.0);
        let mut dl_flick = DisplayList::new(VP_W, VP_H, 1.0);
        let mut ptr = PointerController::new();
        let view0 = refresh_frame(&app, &telemetry, &mut dl_base, &ptr);
        let handle_pt = find_unobstructed_target_point(
            &dl_base,
            HitTarget::LensHandle {
                kind: LENS_HANDLE_2D_POINT,
                index: 0,
            },
        );

        let t0 = Instant::now();
        ptr.on_cursor_moved(
            handle_pt,
            PointerMods::default(),
            &mut app,
            &view0,
            &dl_base.hits,
            dl_base.viewport,
        );
        ptr.on_mouse_button(
            PointerButtonKind::Right,
            true,
            t0,
            None,
            PointerMods::default(),
            &mut app,
            &view0,
            &dl_base.hits,
            dl_base.viewport,
        );
        let view_rad = refresh_frame(&app, &telemetry, &mut dl_base, &ptr);
        ptr.on_cursor_moved(
            [handle_pt[0] + 54.0, handle_pt[1] - 28.0],
            PointerMods::default(),
            &mut app,
            &view_rad,
            &dl_base.hits,
            dl_base.viewport,
        );

        let theme = Theme::from_id(view_rad.theme);
        populate_display_list_with_pointer(
            &mut dl_base,
            &view_rad,
            VP_W,
            VP_H,
            1.0,
            &theme,
            None,
            None,
        );
        let view_aimed = app.workspace_view(&telemetry);
        populate_display_list_with_pointer(
            &mut dl_flick,
            &view_aimed,
            VP_W,
            VP_H,
            1.0,
            &theme,
            None,
            Some(&ptr),
        );

        let rgba_without_ray = gpu
            .render_display_list_rgba8(&dl_base, &theme)
            .expect("render compact radial without flick ray");
        let rgba_with_ray = gpu
            .render_display_list_rgba8(&dl_flick, &theme)
            .expect("render compact radial with flick ray");
        assert!(
            count_changed_pixels(&rgba_without_ray, &rgba_with_ray) > 400,
            "Marking-Menu Flick threshold ring + glowing emerald ray must visibly render on GPU"
        );
        save_rgba8_png(
            &out_dir.join("01_compact_lens_radial_flick_ray.png"),
            VP_W as u32,
            VP_H as u32,
            &rgba_with_ray,
        )
        .expect("save 01_compact_lens_radial_flick_ray.png");
    }

    // 2. Magnetic +18 px Drag-to-Patch Bezier cord + snap halo on Starfield.
    {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let mut proj = Project::new("Patch Rig");
        let master_id = proj.graph.master_bus_id().expect("Master bus");
        let vco_id = proj
            .graph
            .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
            .expect("insert Lead VCO");
        let mut app = App::from_project(proj, io);
        app.commit_center(master_id);
        let telemetry = AudioTelemetry::default();

        let mut dl_idle = DisplayList::new(VP_W, VP_H, 1.0);
        let mut dl_cord = DisplayList::new(VP_W, VP_H, 1.0);
        let mut ptr = PointerController::new();
        let view = refresh_frame(&app, &telemetry, &mut dl_idle, &ptr);
        let src_pt = dl_idle.hits.port_center(vco_id, true).unwrap();
        let dst_pt = dl_idle.hits.port_center(master_id, false).unwrap();

        let t0 = Instant::now();
        ptr.on_cursor_moved(
            src_pt,
            PointerMods::default(),
            &mut app,
            &view,
            &dl_idle.hits,
            dl_idle.viewport,
        );
        ptr.on_mouse_button(
            PointerButtonKind::Left,
            true,
            t0,
            None,
            PointerMods::default(),
            &mut app,
            &view,
            &dl_idle.hits,
            dl_idle.viewport,
        );
        ptr.on_cursor_moved(
            [dst_pt[0] - 14.0, dst_pt[1]],
            PointerMods::default(),
            &mut app,
            &view,
            &dl_idle.hits,
            dl_idle.viewport,
        );

        let theme = Theme::from_id(view.theme);
        populate_display_list_with_pointer(
            &mut dl_idle,
            &view,
            VP_W,
            VP_H,
            1.0,
            &theme,
            None,
            None,
        );
        populate_display_list_with_pointer(
            &mut dl_cord,
            &view,
            VP_W,
            VP_H,
            1.0,
            &theme,
            None,
            Some(&ptr),
        );

        let rgba_idle = gpu
            .render_display_list_rgba8(&dl_idle, &theme)
            .expect("render idle starfield");
        let rgba_cord = gpu
            .render_display_list_rgba8(&dl_cord, &theme)
            .expect("render magnetic patch cord");
        assert!(
            count_changed_pixels(&rgba_idle, &rgba_cord) > 400,
            "Magnetic Drag-to-Patch Bezier cord + +18 px snap halo must visibly render on GPU"
        );
        save_rgba8_png(
            &out_dir.join("02_magnetic_patch_cord_snap.png"),
            VP_W as u32,
            VP_H as u32,
            &rgba_cord,
        )
        .expect("save 02_magnetic_patch_cord_snap.png");
    }
}

#[test]
fn right_flick_select_then_wheel_on_backdrop_scrubs_selected_petal_and_corner_moon_radial_tethers()
{
    use cadence_core::graph::{ParamId, ParamTarget};

    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    // 1. Right-hold on `Poly Filter` -> flick `>= 38 px` onto `[r] Resonance` -> release ->
    //    move onto `HitTarget::ModalBackdrop` -> spin `MouseWheel` -> scrubs `Resonance`!
    let poly_filter = find_node(&app, "Poly Filter");
    let res_target = ParamTarget::node(poly_filter, ParamId(2));
    let res_before = app
        .read_param_norm(res_target)
        .expect("Poly Filter Resonance");

    let view0 = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let filter_pt = find_unobstructed_target_point(&dl, HitTarget::Node(poly_filter));
    let t0 = Instant::now();

    ptr.on_cursor_moved(
        filter_pt,
        PointerMods::default(),
        &mut app,
        &view0,
        &dl.hits,
        dl.viewport,
    );
    let down_res = ptr.on_mouse_button(
        PointerButtonKind::Right,
        true,
        t0,
        None,
        PointerMods::default(),
        &mut app,
        &view0,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(down_res.effect, "open_context_radial");

    let view_rad = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let res_petal_idx = app
        .radial()
        .expect("Poly Filter radial open")
        .petals
        .iter()
        .position(|p| p.label.contains("Resonance"))
        .expect("Resonance sculpt petal present");
    let res_angle = dl
        .hits
        .regions()
        .iter()
        .find_map(|r| match (r.target, r.shape) {
            (
                HitTarget::RadialPetal(i),
                HitShape::AnnulusArc {
                    start_rad,
                    sweep_rad,
                    ..
                },
            ) if i == res_petal_idx => Some(start_rad + sweep_rad * 0.5),
            _ => None,
        })
        .expect("AnnulusArc for Resonance petal");

    let flick_pos = [
        filter_pt[0] + (MARKING_FLICK_THRESHOLD_PX + 12.0) * res_angle.cos(),
        filter_pt[1] + (MARKING_FLICK_THRESHOLD_PX + 12.0) * res_angle.sin(),
    ];
    let aim_res = ptr.on_cursor_moved(
        flick_pos,
        PointerMods::default(),
        &mut app,
        &view_rad,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(aim_res.effect, "marking_flick_aim");

    let view_aimed = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let up_res = ptr.on_mouse_button(
        PointerButtonKind::Right,
        false,
        t0 + Duration::from_millis(60),
        None,
        PointerMods::default(),
        &mut app,
        &view_aimed,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(up_res.effect, "marking_flick_select");
    assert_eq!(
        app.radial().map(|r| r.selected),
        Some(res_petal_idx),
        "right-flicking Resonance must leave radial open with Resonance selected"
    );

    // Move cursor to the center / backdrop of the open radial (`HitTarget::ModalBackdrop`), NOT over any petal!
    let view_selected = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let backdrop_pt = [filter_pt[0], filter_pt[1]];
    assert_eq!(
        dl.hits.hit_test(backdrop_pt[0], backdrop_pt[1]),
        Some(HitTarget::ModalBackdrop),
        "center of radial ring inside flick_inner_r hits ModalBackdrop"
    );
    ptr.on_cursor_moved(
        backdrop_pt,
        PointerMods::default(),
        &mut app,
        &view_selected,
        &dl.hits,
        dl.viewport,
    );
    let wheel_res = ptr.on_mouse_wheel(
        0.0,
        3.0,
        PointerMods::default(),
        &mut app,
        &view_selected,
        &dl.hits,
        dl.viewport,
    );
    assert!(wheel_res.handled);
    assert!(wheel_res.mutated);
    assert_eq!(wheel_res.effect, "scrub_radial_petal");
    assert_eq!(wheel_res.target, Some(HitTarget::ModalBackdrop));

    let res_after = app
        .read_param_norm(res_target)
        .expect("Poly Filter Resonance");
    assert!(
        (res_after - res_before).abs() > 0.05,
        "wheel on ModalBackdrop after right-flick must scrub selected Resonance petal ({res_before} -> {res_after})"
    );
    app.close_modal();

    // 2. Right-click `TR` Tonnetz Corner Medallion inside `Verse` Lens -> verify tether reticle anchors
    //    directly on the `TR` Corner Medallion (well outside `lens_stage_rect`)!
    let verse_id = find_node(&app, "Verse");
    let _ = app.pointer_click_node(verse_id, false, true);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    let view_verse = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let tr_medallion_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::CornerMoon {
            quadrant: 1,
            index: 0,
        },
    );
    let stage_rect = active_lens_stage_rect(&view_verse, dl.viewport);
    assert!(
        tr_medallion_pt[0] > stage_rect.right() || tr_medallion_pt[1] < stage_rect.y,
        "tucked TR Tonnetz medallion sits outside lens_stage_rect: pt={tr_medallion_pt:?} stage={stage_rect:?}"
    );

    let open_tr = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: tr_medallion_pt,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(open_tr.handled);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    assert!(app.radial().is_some());
    // Verify the radial tether reticle (`r = 13.5 px` radial_glow quad) is emitted dead-center on `tr_medallion_pt`!
    let has_reticle_on_tr_moon = dl.overlay.quads.iter().any(|q| {
        let qcx = q.rect[0] + q.rect[2] * 0.5;
        let qcy = q.rect[1] + q.rect[3] * 0.5;
        (qcx - tr_medallion_pt[0]).hypot(qcy - tr_medallion_pt[1]) < 2.0
    });
    assert!(
        has_reticle_on_tr_moon,
        "TR Corner Moon radial tether reticle must anchor directly on the TR Tonnetz medallion ({tr_medallion_pt:?})"
    );
}

#[test]
fn starfield_keyboard_zoom_ceiling_stays_continuous_with_scroll_wheel_zoom() {
    use cadence_app::keys::{KeyCode, KeyEvent, KeyModifiers};

    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    for _ in 0..16 {
        app.handle_key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::NONE));
    }
    assert!(
        (app.starfield().cam_zoom - POINTER_CAM_ZOOM_MAX).abs() < 1e-4,
        "keyboard `=` zoom ceiling must equal POINTER_CAM_ZOOM_MAX (2.20), got {}",
        app.starfield().cam_zoom
    );

    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let sky_pt = find_open_sky_point(&dl);
    ptr.on_cursor_moved(
        sky_pt,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let wheel = ptr.on_mouse_wheel(
        0.0,
        0.25,
        PointerMods::default(),
        &mut app,
        &view,
        &dl.hits,
        dl.viewport,
    );
    assert_eq!(wheel.effect, "map_zoom");
    assert!(
        (app.starfield().cam_zoom - POINTER_CAM_ZOOM_MAX).abs() < 1e-4,
        "scroll wheel at max keyboard zoom must remain at 2.20 without snapping down, got {}",
        app.starfield().cam_zoom
    );
}

#[test]
fn phrase_bloom_thirty_row_pitch_window_staccato_gate_dot_and_toolbar_prompts() {
    use cadence_app::keys::{KeyCode, KeyEvent, KeyModifiers};
    use cadence_core::graph::{InPort, NoteSpan, NotesSpec, OutPort, PitchSpec, WirePayload};

    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let mut proj = canonical_open_graph_project();
    let verse_id = proj.start_section;

    // Wide-voicing phrase (`C2 = 36` .. `C4 = 60` => `24 + 6 = 30` visible rows) with a staccato lead note
    // (`dur_tick = 120` inside a `960`-tick quarter gap => `gate_ratio < 1.0`), plus a high `C6 = 84` sibling ghost!
    let ghost_src = proj
        .graph
        .insert_node(
            "High Ghost",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::new(0, 480, PitchSpec::Midi(84)).with_velocity(0.8)],
                ..NotesSpec::default()
            }),
        )
        .expect("insert High Ghost notes");
    let wide_notes = proj
        .graph
        .insert_node(
            "Wide Voicing",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::new(0, 120, PitchSpec::Midi(60)).with_velocity(0.9),
                    NoteSpan::new(960, 240, PitchSpec::Midi(36)).with_velocity(0.8),
                ],
                ..NotesSpec::default()
            }),
        )
        .expect("insert Wide Voicing notes");
    for nid in [ghost_src, wide_notes] {
        proj.graph
            .connect_wire(
                (verse_id, OutPort::Activate),
                (nid, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .expect("wire section -> notes");
    }

    let mut app = App::from_project(proj, io);
    let telemetry = AudioTelemetry::default();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    app.commit_center(wide_notes);
    assert!(app.dive_active_lens());
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);

    let lens_body = active_lens_body_rect(&view, dl.viewport);
    let LensBodyView::PhraseBloom(pv) = &view.lens.as_ref().unwrap().body else {
        panic!("expected PhraseBloom lens");
    };
    assert!(pv.ghosts_visible && !pv.ghost_spans.is_empty());
    let layout = PhraseBloomLayout::compute(lens_body, pv);
    assert_eq!(
        layout.num_rows, 30,
        "24-semitone phrase span must expand PhraseBloom to 30 visible pitch rows"
    );

    // 1. Single-click and double-click at `G3` (`MIDI 55`) inside the 30-row grid must land on exact pitch 55!
    let target_midi = 55_u8;
    let target_tick = 1_920_u32;
    let click_pos = [
        layout.tick_to_x(target_tick as f32 + 40.0),
        layout.midi_to_row_y(target_midi) + layout.row_h * 0.5,
    ];
    let move_cur = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: click_pos,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(move_cur.effect, "move_phrase_cursor");
    assert_eq!(app.lens().phrase_cursor_midi, target_midi);
    assert_eq!(app.lens().phrase_cursor_tick, target_tick);

    let dbl = ptr.dispatch_gesture(
        SyntheticPointerGesture::DblClick {
            pos: click_pos,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(dbl.effect, "toggle_phrase_note");
    let view_after_dbl = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let LensBodyView::PhraseBloom(pv_after_dbl) = &view_after_dbl.lens.as_ref().unwrap().body
    else {
        panic!("expected PhraseBloom lens");
    };
    assert!(
        pv_after_dbl
            .spans
            .iter()
            .any(|s| s.start_tick == target_tick && s.midi_pitches.contains(&target_midi)),
        "double-click in 30-row grid must insert note at exact MIDI {target_midi} and tick {target_tick}"
    );

    // 2. Drag the staccato note's white gate-resize dot (`LENS_HANDLE_NOTE_GATE` on `span 0`, `gate_ratio < 1.0`)!
    assert!(pv_after_dbl.spans[0].gate_ratio < 0.75);
    let gate_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_NOTE_GATE,
            index: 0,
        },
    );
    let undo_before_gate = app.undo_depth();
    let gate_drag = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: gate_pt,
            to: [gate_pt[0] + 120.0, gate_pt[1]],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(gate_drag.effect, "drag_phrase_note");
    assert_eq!(app.undo_depth(), undo_before_gate + 1);
    let view_after_gate = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let LensBodyView::PhraseBloom(pv_gate) = &view_after_gate.lens.as_ref().unwrap().body else {
        panic!("expected PhraseBloom lens");
    };
    assert_eq!(pv_gate.spans[0].start_tick, 0);
    assert_eq!(pv_gate.spans[0].midi_pitches, vec![60]);
    assert!(
        pv_gate.spans[0].dur_tick > 120,
        "dragging staccato white gate dot must resize GateRight dur_tick (120 -> {})",
        pv_gate.spans[0].dur_tick
    );

    // 3. Click `[B] Ghosts` pill (including while `compose_mode` is active) and `[e] Sculpt` header pill!
    let _ = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: find_unobstructed_target_point(
                &dl,
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_PHRASE_COMPOSE,
                    index: 0,
                },
            ),
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert!(app.lens().compose_mode);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let toggle_ghosts = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: find_unobstructed_target_point(
                &dl,
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_PHRASE_GHOSTS,
                    index: 0,
                },
            ),
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(toggle_ghosts.effect, "toggle_phrase_ghosts");
    assert!(!app.lens().phrase_ghosts_visible);
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.lens().compose_mode);

    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let sculpt_click = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: find_unobstructed_target_point(
                &dl,
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_SCULPT,
                    index: 0,
                },
            ),
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(sculpt_click.effect, "open_context_radial");
    assert!(app.radial().is_some());
    app.close_modal();

    // 4. Open `/` Tuplet Subdivision Prompt: backdrop prevents click-through, `÷3` splits into triplets, `Esc` cancels!
    app.lens_mut().phrase_cursor_tick = 960;
    app.lens_mut().phrase_cursor_midi = 36;
    app.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    assert!(app.lens().tuplet_split_prompt);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);

    let backdrop_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_TUPLET_BACKDROP,
            index: 0,
        },
    );
    let b_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: backdrop_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(b_res.effect, "tuplet_prompt_backdrop");
    assert_eq!(app.lens().phrase_cursor_tick, 960);
    assert!(app.lens().tuplet_split_prompt);

    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let opt3_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_TUPLET_OPTION,
            index: 3,
        },
    );
    let split3 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: opt3_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(split3.effect, "click_tuplet_option");
    assert!(!app.lens().tuplet_split_prompt);
    let view_split = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let LensBodyView::PhraseBloom(pv_split) = &view_split.lens.as_ref().unwrap().body else {
        panic!("expected PhraseBloom lens");
    };
    assert_eq!(
        pv_split
            .spans
            .iter()
            .filter(|s| s.tuplet_group.is_some_and(|tg| tg.actual == 3))
            .count(),
        3,
        "clicking `÷3` tuplet prompt capsule must split span into 3 triplet events"
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    assert!(app.lens().tuplet_split_prompt);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let esc_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_TUPLET_OPTION,
            index: 0,
        },
    );
    let cancel_res = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: esc_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(cancel_res.effect, "click_tuplet_option");
    assert!(!app.lens().tuplet_split_prompt);
}

#[test]
fn waveform_slice_loop_mode_pill_cycles_modes_without_mutating_loop_start_on_drag() {
    use cadence_app::view::prelude::SampleLoopMode;
    use cadence_core::graph::{InPort, OutPort, WirePayload};
    use cadence_core::rack::SamplerModule;

    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let frames = 48_000usize;
    io.insert_sample(
        "/virtual/studio/loop.wav",
        synth_stereo_sample("/virtual/studio/loop.wav", "loop.wav", frames, 4),
    );
    let mut proj = canonical_open_graph_project();
    let master_id = proj.graph.master_bus_id().unwrap();
    let sampler_id = proj
        .graph
        .insert_node(
            "Loop Sampler",
            NodeBody::Sampler(SamplerModule {
                path: Some("/virtual/studio/loop.wav".into()),
                sample_start: 0,
                sample_end: frames,
                loop_mode: SampleLoopMode::Forward,
                loop_start: 8_000,
                loop_end: 40_000,
                loop_xfade_ms: 12.5,
                ..SamplerModule::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sampler_id, OutPort::Out),
            (master_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.hydrate_loaded_samples();
    let telemetry = AudioTelemetry::default();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    app.commit_center(sampler_id);
    assert!(app.dive_active_lens());

    for expected_mode in [
        SampleLoopMode::PingPong,
        SampleLoopMode::Off,
        SampleLoopMode::Forward,
    ] {
        let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
        let pill_pt = find_unobstructed_target_point(
            &dl,
            HitTarget::LensHandle {
                kind: LENS_HANDLE_SAMPLER_LOOP_MODE,
                index: 0,
            },
        );
        let click = ptr.dispatch_gesture(
            SyntheticPointerGesture::Click {
                pos: pill_pt,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &telemetry,
            &mut dl,
            VP_W,
            VP_H,
            1.0,
        );
        assert_eq!(click.effect, "cycle_sampler_loop_mode");
        let NodeBody::Sampler(sm) = &app.project().graph.node(sampler_id).unwrap().body else {
            panic!("expected Sampler node");
        };
        assert_eq!(sm.loop_mode, expected_mode);
        assert_eq!(sm.loop_start, 8_000);
        assert_eq!(sm.loop_end, 40_000);
        assert!((sm.loop_xfade_ms - 12.5).abs() < 1e-3);
    }

    // Dragging across the toolbar Loop Mode pill must never arm `SamplerMarker` or mutate `loop_start`!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let pill_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_SAMPLER_LOOP_MODE,
            index: 0,
        },
    );
    let _ = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: pill_pt,
            to: [pill_pt[0] + 180.0, pill_pt[1]],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    let NodeBody::Sampler(sm_after) = &app.project().graph.node(sampler_id).unwrap().body else {
        panic!("expected Sampler node");
    };
    assert_eq!(sm_after.loop_start, 8_000);
    assert_eq!(sm_after.loop_end, 40_000);
}

#[test]
fn curve_breakpoint_drag_honors_eight_and_thirty_two_step_lengths_and_selector_pills() {
    use cadence_app::ParamValueInput;
    use cadence_core::graph::{CurvePoint, ParamId, ParamTarget, SegmentShape};

    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    let curve_id = find_node(&app, "Rise Curve");
    app.commit_center(curve_id);
    assert!(app.dive_active_lens());

    // 1. Expand to `32 steps` and drag breakpoint #2 (`index 1`, initially at `16.0st`) to 75% of plot (`24.0st`).
    app.apply(Action::SetParam {
        target: ParamTarget::node(curve_id, ParamId(0)),
        value: ParamValueInput::from("32 steps"),
    })
    .expect("set Curve length_steps = 32");
    let view32 = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let body32 = active_lens_body_rect(&view32, dl.viewport);
    let plot32 = DspStageLayout::compute(body32, false, false).plot;
    let bp1_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 1,
        },
    );
    let drag32 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: bp1_pt,
            to: [plot32.x + plot32.w * 0.75, bp1_pt[1]],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(drag32.effect, "drag_curve_breakpoint");
    let step32 = match &app.project().graph.node(curve_id).unwrap().body {
        NodeBody::Curve(cs) => cs.points[app.lens().selected_breakpoint].step_pos,
        _ => panic!("expected Curve node"),
    };
    assert!(
        (step32 - 24.0).abs() < 0.40,
        "dragging breakpoint to 75% of 32-step plot must land near 24.0st, got {step32}"
    );

    // 2. Shrink to `8 steps`, add a second breakpoint at `8.0st`, and drag breakpoint #1 (`index 0`) to 50% (`4.0st`).
    app.apply(Action::SetParam {
        target: ParamTarget::node(curve_id, ParamId(0)),
        value: ParamValueInput::from("8 steps"),
    })
    .expect("set Curve length_steps = 8");
    app.apply(Action::SetCurvePoint {
        node: curve_id,
        point: CurvePoint {
            step_pos: 8.0,
            value: 0.85,
            shape: SegmentShape::Smooth,
        },
    })
    .expect("insert 8st CurvePoint");
    let view8 = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let body8 = active_lens_body_rect(&view8, dl.viewport);
    let plot8 = DspStageLayout::compute(body8, false, false).plot;
    let bp0_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        },
    );
    let drag8 = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: bp0_pt,
            to: [plot8.x + plot8.w * 0.5, bp0_pt[1]],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(drag8.effect, "drag_curve_breakpoint");
    let step8 = match &app.project().graph.node(curve_id).unwrap().body {
        NodeBody::Curve(cs) => cs.points[app.lens().selected_breakpoint].step_pos,
        _ => panic!("expected Curve node"),
    };
    assert!(
        (step8 - 4.0).abs() < 0.35,
        "dragging breakpoint to 50% of 8-step plot must land near 4.0st, got {step8}"
    );

    // 3. Dragging across a top-bar breakpoint selector pill must select without mutating coordinates!
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let points_before = match &app.project().graph.node(curve_id).unwrap().body {
        NodeBody::Curve(cs) => cs.points.clone(),
        _ => panic!("expected Curve node"),
    };
    let pill1_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_CURVE_POINT_PILL,
            index: 1,
        },
    );
    let pill_drag = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: pill1_pt,
            to: [pill1_pt[0] + 90.0, pill1_pt[1] + 40.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_ne!(pill_drag.effect, "drag_curve_breakpoint");
    assert_eq!(app.lens().selected_breakpoint, 1);
    let points_after = match &app.project().graph.node(curve_id).unwrap().body {
        NodeBody::Curve(cs) => cs.points.clone(),
        _ => panic!("expected Curve node"),
    };
    assert_eq!(
        points_before, points_after,
        "dragging a top-bar Curve selector pill must never mutate 2D breakpoint coordinates"
    );
}

#[test]
fn master_medallion_outer_ring_drag_and_euclidean_param_row_scrub() {
    let (mut app, telemetry) = build_studio_app();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    // 1. Dragging the outer `8 px` meter ring of a `Master Out` medallion (`LENS_HANDLE_BUS_STRIP` circle)
    //    must smoothly move the bus in 2D (`Pan × Gain dB`).
    let master_id = app.project().graph.master_bus_id().unwrap();
    app.commit_center(master_id);
    assert!(app.dive_active_lens());
    let view = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (strip0_pan_before, strip0_gain_before) = match &view.lens.as_ref().unwrap().body {
        LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus { bus_strips, .. }) => {
            (bus_strips[0].pan, bus_strips[0].gain_norm)
        }
        _ => panic!("expected Master Out lens"),
    };

    let core_reg = dl
        .hits
        .find_region(HitTarget::LensHandle {
            kind: LENS_HANDLE_2D_POINT,
            index: 0,
        })
        .expect("medallion inner 2D point");
    let HitShape::Circle {
        center,
        radius: core_r,
    } = core_reg.shape
    else {
        panic!("expected Circle for medallion core");
    };
    let outer_ring_pt = [center[0] + core_r + 4.5, center[1]];
    assert_eq!(
        dl.hits.hit_test(outer_ring_pt[0], outer_ring_pt[1]),
        Some(HitTarget::LensHandle {
            kind: LENS_HANDLE_BUS_STRIP,
            index: 0,
        }),
        "outer 8 px meter ring around Master medallion must hit LENS_HANDLE_BUS_STRIP"
    );
    let ring_drag = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: outer_ring_pt,
            to: [outer_ring_pt[0] + 64.0, outer_ring_pt[1] - 42.0],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(ring_drag.effect, "drag_soundstage_orb");
    let view_after_ring = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let (strip0_pan_after, strip0_gain_after) = match &view_after_ring.lens.as_ref().unwrap().body {
        LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus { bus_strips, .. }) => {
            (bus_strips[0].pan, bus_strips[0].gain_norm)
        }
        _ => panic!("expected Master Out lens"),
    };
    assert!(
        strip0_pan_after > strip0_pan_before + 0.05
            && strip0_gain_after > strip0_gain_before + 0.03,
        "dragging outer meter ring must update both Pan ({strip0_pan_before} -> {strip0_pan_after}) and Gain ({strip0_gain_before} -> {strip0_gain_after})"
    );
    assert!(app.pop_lens());

    // 2. Clicking `PolyrhythmMatrix` parameter rows hits authoritative `EUCLID_SPECS` indices
    //    (`Pulses = 0`, `Velocity = 3`, `Gate = 5`) and dragging `Pulses` scrubs `EuclidSpec.pulses`!
    let euclid_id = find_node(&app, "Euclid Hats");
    app.commit_center(euclid_id);
    assert!(app.dive_active_lens());
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);

    for expected_idx in [0_u32, 5, 3] {
        let row_pt = find_unobstructed_target_point(
            &dl,
            HitTarget::LensHandle {
                kind: LENS_HANDLE_PARAM_ROW,
                index: expected_idx,
            },
        );
        let click = ptr.dispatch_gesture(
            SyntheticPointerGesture::Click {
                pos: row_pt,
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &telemetry,
            &mut dl,
            VP_W,
            VP_H,
            1.0,
        );
        assert_eq!(click.effect, "click_lens_handle");
        assert_eq!(app.lens().selected_param, expected_idx as usize);
    }

    let pulses_before = match &app.project().graph.node(euclid_id).unwrap().body {
        NodeBody::Euclidean(es) => es.pulses,
        _ => panic!("expected Euclidean node"),
    };
    let pulses_row_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::LensHandle {
            kind: LENS_HANDLE_PARAM_ROW,
            index: 0,
        },
    );
    let pulses_scrub = ptr.dispatch_gesture(
        SyntheticPointerGesture::Drag {
            from: pulses_row_pt,
            to: [pulses_row_pt[0] + 48.0, pulses_row_pt[1]],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(pulses_scrub.effect, "drag_param_row");
    assert_eq!(app.lens().selected_param, 0);
    let pulses_after = match &app.project().graph.node(euclid_id).unwrap().body {
        NodeBody::Euclidean(es) => es.pulses,
        _ => panic!("expected Euclidean node"),
    };
    assert!(
        pulses_after > pulses_before,
        "dragging PolyrhythmMatrix Pulses row must scrub EuclidSpec.pulses ({pulses_before} -> {pulses_after})"
    );
}

#[test]
fn pointer_click_dispatches_all_three_confirm_modal_buttons() {
    let io = Arc::new(MemoryHostIo::new("/virtual/confirm"));
    let mut app = App::from_project(canonical_open_graph_project(), io);
    let telemetry = AudioTelemetry::default();
    let mut dl = DisplayList::new(VP_W, VP_H, 1.0);
    let mut ptr = PointerController::new();

    // Mark dirty so Confirm surfaces Cancel, Accept, and Save & Continue [s].
    app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
    assert!(app.dirty());

    // 1. Cancel closes modal without quitting.
    let _ = app.request_destructive(ConfirmAction::Quit);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let cancel_pt =
        find_unobstructed_target_point(&dl, HitTarget::ConfirmAction(ConfirmButton::Cancel));
    let res_cancel = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: cancel_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_cancel.effect, "confirm_cancel");
    assert!(!res_cancel.outcome.quit);
    assert!(app.workspace_view(&telemetry).confirm.is_none());

    // 2. Save & Continue executes directly via O(1) pointer_confirm_button.
    let _ = app.request_destructive(ConfirmAction::Quit);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let save_pt = find_unobstructed_target_point(
        &dl,
        HitTarget::ConfirmAction(ConfirmButton::SaveAndContinue),
    );
    let res_save = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: save_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_save.effect, "confirm_save_and_continue");
    assert!(app.workspace_view(&telemetry).confirm.is_none());

    // 3. Accept executes the pending destructive action.
    app.apply(Action::SetTempo { bpm: 136.0 }).unwrap();
    let _ = app.request_destructive(ConfirmAction::Quit);
    let _ = refresh_frame(&app, &telemetry, &mut dl, &ptr);
    let accept_pt =
        find_unobstructed_target_point(&dl, HitTarget::ConfirmAction(ConfirmButton::Accept));
    let res_accept = ptr.dispatch_gesture(
        SyntheticPointerGesture::Click {
            pos: accept_pt,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &telemetry,
        &mut dl,
        VP_W,
        VP_H,
        1.0,
    );
    assert_eq!(res_accept.effect, "confirm_accept");
    assert!(res_accept.outcome.quit);
}
