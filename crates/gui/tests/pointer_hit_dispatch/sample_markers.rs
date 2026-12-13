use super::*;
use cadence_app::layout::{SplitAxis, SplitId, TileId};
use cadence_app::pointer::WorkspaceOp;

fn sample_twins(tmp: &TempDirGuard) -> (App, TileId, TileId, SplitId) {
    let mut app = sample_app(tmp);
    if app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let first = app.layout().focus();
    app.view(WorkspaceOp::ToggleTilePin(first)).unwrap();
    app.view(WorkspaceOp::SplitTile {
        tile: first,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Sample),
    })
    .unwrap();
    let second = app.layout().focus();
    let (_, dl) = render_frame(&app);
    let split = dl
        .hits()
        .entries()
        .iter()
        .find_map(|e| match e.target {
            HitTarget::Chrome(ChromeHit::SplitGutter {
                split_id,
                axis: SplitAxis::Horizontal,
            }) => Some(split_id),
            _ => None,
        })
        .unwrap();
    app.view(WorkspaceOp::ResizeSplit { split, ratio: 0.35 })
        .unwrap();
    app.view(WorkspaceOp::FocusTile(first)).unwrap();
    app.view(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::tile(first, DeckKind::Sample),
        factor: 1.5,
        anchor: None,
    })
    .unwrap();
    (app, first, second, split)
}

fn sample(frame: &FrameView, tile: TileId) -> &SampleDeckView {
    frame
        .decks
        .iter()
        .find_map(|slot| match &slot.view {
            DeckView::Sample(smp) if slot.id == tile => Some(smp),
            _ => None,
        })
        .unwrap()
}

fn hit(dl: &DisplayList, tile: TileId, target: SampleHit) -> &HitEntry {
    let hits = dl.hits();
    let body = hits
        .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
            tile,
            kind: DeckKind::Sample,
        }))
        .unwrap();
    hits.entries()
        .iter()
        .rev()
        .find(|entry| {
            let [x, y] = entry.shape.anchor_point();
            entry.target == HitTarget::Sample(target)
                && body.contains(x, y)
                && (target == SampleHit::WaveformCanvas
                    || hits
                        .hit_test(x, y)
                        .is_some_and(|e| e.target == entry.target))
        })
        .unwrap_or_else(|| panic!("No visible {target:?} on {tile:?}"))
}

fn button([x, y]: [f32; 2], down: bool) -> PointerEvent {
    let mods = PointerMods::default();
    let button = PointerButtonKind::Left;
    if down {
        PointerEvent::ButtonDown { x, y, button, mods }
    } else {
        PointerEvent::ButtonUp { x, y, button, mods }
    }
}

fn move_to([x, y]: [f32; 2]) -> PointerEvent {
    PointerEvent::Move {
        x,
        y,
        mods: PointerMods::default(),
    }
}

#[test]
fn crop_loop_and_slice_use_the_initiating_waveform_across_redraws() {
    for marker in [
        SampleHit::CropStart,
        SampleHit::LoopStart,
        SampleHit::SliceFlag(0),
    ] {
        let tmp = TempDirGuard::new("sample-markers");
        let (mut app, first, second, _) = sample_twins(&tmp);
        let before = app.document().project().clone();
        let mut ctrl = PointerController::new();
        let (frame, dl) = render_frame(&app);
        assert_ne!(sample(&frame, first).zoom, sample(&frame, second).zoom);
        let width = hit(&dl, first, SampleHit::WaveformCanvas).bounds.w;
        assert!(width < hit(&dl, second, SampleHit::WaveformCanvas).bounds.w);
        let view = sample(&frame, first);
        let span = (view.view_end_frame - view.view_start_frame) as f64;
        let read = |v: &SampleDeckView| match marker {
            SampleHit::CropStart => v.sample_start,
            SampleHit::LoopStart => v.loop_start,
            SampleHit::SliceFlag(_) => v.slices[0].frame,
            _ => unreachable!(),
        };
        let initial = read(view);
        let [x, y] = hit(&dl, first, marker).shape.anchor_point();
        ctrl.handle_event(button([x, y], true), &mut app, &frame, dl.hits());
        for dx in [12.0, 24.0, 36.0] {
            let (current, current_dl) = render_frame(&app);
            ctrl.handle_event(move_to([x + dx, y]), &mut app, &current, current_dl.hits());
            let (after, _) = render_frame(&app);
            let expected = initial + (span * f64::from(dx) / f64::from(width)).round() as usize;
            assert_eq!(read(sample(&after, first)), expected, "{marker:?} at {dx}");
        }
        let (last, last_dl) = render_frame(&app);
        ctrl.handle_event(
            button([x + 36.0, y], false),
            &mut app,
            &last,
            last_dl.hits(),
        );
        assert!(!app.editor().input().drag().is_active());
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &before);
    }
}

#[test]
fn pending_marker_rejects_a_resized_source_and_active_marker_stops_at_focus_loss() {
    for active in [false, true] {
        let tmp = TempDirGuard::new("sample-interrupt");
        let (mut app, first, second, split) = sample_twins(&tmp);
        let mut ctrl = PointerController::new();
        let (frame, dl) = render_frame(&app);
        let [x, y] = hit(&dl, first, SampleHit::CropStart).shape.anchor_point();
        ctrl.handle_event(button([x, y], true), &mut app, &frame, dl.hits());
        if active {
            ctrl.handle_event(move_to([x + 12.0, y]), &mut app, &frame, dl.hits());
            assert!(app.editor().input().drag().is_active());
            app.view(WorkspaceOp::FocusTile(second)).unwrap();
        } else {
            app.view(WorkspaceOp::ResizeSplit { split, ratio: 0.52 })
                .unwrap();
        }
        let before = app.document().revision();
        let (current, current_dl) = render_frame(&app);
        ctrl.handle_event(
            move_to([x + 30.0, y]),
            &mut app,
            &current,
            current_dl.hits(),
        );
        assert_eq!(app.document().revision(), before);
        assert!(!ctrl.is_dragging());
        assert!(!app.editor().input().drag().is_active());
    }
}

#[test]
fn replaced_slice_list_rejects_retained_and_refreshed_motion() {
    for refresh in [false, true] {
        let tmp = TempDirGuard::new("sample-slice-replacement");
        let mut app = sample_app(&tmp);
        let mut ctrl = PointerController::new();
        let (frame, dl) = render_frame(&app);
        let smp = find_sample_view(&frame);
        let [x, y] = visible_hit_point(&dl, HitTarget::Sample(SampleHit::SliceFlag(1)));
        ctrl.handle_event(button([x, y], true), &mut app, &frame, dl.hits());
        ctrl.handle_event(move_to([x + 12.0, y]), &mut app, &frame, dl.hits());
        assert!(app.editor().input().drag().is_active());
        app.author(cadence_app::SampleSongOp::SetSamplerSlices {
            rack: smp.rack_id,
            zone: smp.zone_id,
            module: smp.module_id,
            slices: vec![SampleSlice::new(6000, None), SampleSlice::new(24000, None)],
        })
        .unwrap();
        let before = app.document().revision();
        let (current, current_dl) = render_frame(&app);
        let (next, hits) = if refresh {
            (&current, current_dl.hits())
        } else {
            (&frame, dl.hits())
        };
        ctrl.handle_event(move_to([x + 35.0, y]), &mut app, next, hits);
        assert_eq!(app.document().revision(), before);
        if refresh {
            assert!(!ctrl.is_dragging());
        }
        ctrl.handle_event(button([x + 35.0, y], false), &mut app, next, hits);
        assert!(!app.editor().input().drag().is_active());
    }
}

#[test]
fn first_visible_slice_edits_its_authored_marker_and_preserves_hidden_cues() {
    let tmp = TempDirGuard::new("sample-crop-markers");
    let mut app = sample_app(&tmp);
    let (before, _) = render_frame(&app);
    let view = find_sample_view(&before);
    let crop = |end| cadence_app::SampleSongOp::SetSamplerRegion {
        rack: view.rack_id,
        zone: view.zone_id,
        module: view.module_id,
        sample_start: Some(8000),
        sample_end: end,
        loop_start: None,
        loop_end: None,
        loop_mode: None,
        loop_xfade_ms: None,
    };
    app.author(crop(None)).unwrap();
    let (frame, dl) = render_frame(&app);
    let visible = find_sample_view(&frame);
    assert_eq!(visible.slices.len(), 1);
    assert_eq!(visible.slices[0].index, 0);
    assert_eq!(visible.slices[0].marker_index, 1);
    let mut ctrl = PointerController::new();
    let marker = HitTarget::Sample(SampleHit::SliceFlag(1));
    click_target(&mut ctrl, &mut app, &frame, &dl, marker);
    assert_eq!(
        app.editor().workspace().sample().cursor_frame(),
        view.slices[1].frame
    );
    drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        marker,
        [30.0, 0.0],
        PointerMods::default(),
        4,
    );
    let (after, _) = render_frame(&app);
    assert!(find_sample_view(&after).slices[0].frame > view.slices[1].frame);
    let zone = app
        .document()
        .project()
        .voice_patch(view.rack_id)
        .unwrap()
        .zone(view.zone_id)
        .unwrap();
    let ModuleKind::Sampler(module) = &zone.module(view.module_id).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(module.slices[0].frame, view.slices[0].frame);

    app.author(crop(Some(12000))).unwrap();
    let (cropped, dl) = render_frame(&app);
    assert!(find_sample_view(&cropped).slices.is_empty());
    assert!(!dl
        .hits()
        .entries()
        .iter()
        .any(|e| matches!(e.target, HitTarget::Sample(SampleHit::SliceFlag(_)))));
}
