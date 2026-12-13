use super::*;

fn twins(kind: DeckKind, ui_scale: f32) -> (App, TileId, TileId) {
    let mut app = demo_app();
    app.apply_config(cadence_core::config::UserConfig {
        ui_scale,
        ..app.config().clone()
    })
    .unwrap();
    let left = app.layout().focus();
    app.view(WorkspaceOp::SetTileKind { tile: left, kind })
        .unwrap();
    if !app.layout().is_pinned(left) {
        app.view(WorkspaceOp::ToggleTilePin(left)).unwrap();
    }
    app.view(WorkspaceOp::SplitTile {
        tile: left,
        axis: SplitAxis::Horizontal,
        kind: Some(kind),
    })
    .unwrap();
    let right = app.layout().focus();
    assert_ne!(left, right);
    assert!(app.layout().is_pinned(left));
    assert!(!app.layout().is_pinned(right));
    (app, left, right)
}

fn pan_and_zoom_unfocused(app: &mut App, left: TileId, kind: DeckKind) {
    let mut controller = PointerController::new();
    let viewport = Rect::new(0.0, 0.0, 1260.0, 970.0);
    for mods in [
        PointerMods::default(),
        PointerMods {
            ctrl: true,
            ..Default::default()
        },
        PointerMods {
            alt: true,
            ..Default::default()
        },
    ] {
        crate::layout::apply_pane_metrics(app, viewport);
        let frame = snapshot_frame(app);
        let dl = build_display_list(&frame, viewport.w, viewport.h, 1.0, &Theme::cadence_dark());
        let hits = dl.hits();
        let area = hits
            .find_target(HitTarget::Chrome(ChromeHit::DeckBody { tile: left, kind }))
            .unwrap()
            .bounds;
        let [x, y] = hits
            .entries()
            .iter()
            .find(|entry| {
                matches!(
                    entry.target,
                    HitTarget::Bank(BankHit::MaterialRow(_))
                        | HitTarget::Macros(MacroHit::Dial(_))
                        | HitTarget::Mixer(MixerHit::Fader(_))
                ) && !area.intersect(entry.bounds).is_empty()
            })
            .expect("visible controls in the pinned lens")
            .bounds
            .center();
        controller.apply_synthetic_gesture(
            SyntheticPointerGesture::Wheel {
                x,
                y,
                delta_x: 0.0,
                delta_y: if mods.ctrl || mods.alt { 2.0 } else { -1.0 },
                mods,
            },
            app,
            &cadence_core::runtime::AudioSnapshot::default(),
            &frame,
            hits,
        );
    }
}

#[test]
fn mixer_zoom_and_reset_target_the_hovered_pinned_twin() {
    for scale in [0.85, 1.0, 1.5] {
        let kind = DeckKind::Mixer;
        let (mut app, left, right) = twins(kind, scale);
        app.pointer_mixer(MixerOp::SelectMixerRack(
            cadence_core::mixer::RackRef::Master,
        ))
        .unwrap();
        app.studio(cadence_app::StudioCommand::ZoomViewOut).unwrap();
        let right_zoom = app.editor().workspace().mixer().zoom();
        pan_and_zoom_unfocused(&mut app, left, kind);
        let viewport = Rect::new(0.0, 0.0, 1260.0, 970.0);
        crate::layout::apply_pane_metrics(&mut app, viewport);
        let frame = snapshot_frame(&app);
        let lens = |id| {
            let slot = frame.decks.iter().find(|slot| slot.id == id).unwrap();
            let cadence_app::view::DeckView::Mixer(view) = &slot.view else {
                panic!("Mixer")
            };
            view
        };
        assert_eq!(frame.focused, right);
        assert!(lens(left).zoom.horizontal() > 1.0 && lens(left).zoom.vertical() > 1.0);
        assert_eq!(lens(right).zoom, right_zoom);
        assert_ne!(lens(left).selected_index, lens(right).selected_index);

        let dl = build_display_list(&frame, viewport.w, viewport.h, 1.0, &Theme::cadence_dark());
        let hits = dl.hits();
        let area = hits
            .find_target(HitTarget::Chrome(ChromeHit::DeckBody { tile: left, kind }))
            .unwrap()
            .bounds;
        let visible = hits
            .entries()
            .iter()
            .filter(|hit| !area.intersect(hit.bounds).is_empty());
        let faders: Vec<_> = visible
            .filter(|hit| matches!(hit.target, HitTarget::Mixer(MixerHit::Fader(_))))
            .collect();
        assert!(faders.iter().all(|hit| hit.bounds.h > 32.0));
        let [x, y] = faders[0].bounds.center();
        app.view(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(app.editor().workspace().mixer().zoom(), lens(left).zoom);
        assert_eq!(
            app.editor().workspace().mixer().page_size() + 1,
            faders.len(),
            "scale {scale}"
        );
        app.view(WorkspaceOp::FocusTile(right)).unwrap();
        PointerController::new().apply_synthetic_gesture(
            SyntheticPointerGesture::Move {
                x,
                y,
                mods: Default::default(),
            },
            &mut app,
            &cadence_core::runtime::AudioSnapshot::default(),
            &frame,
            hits,
        );
        let target =
            ViewportTarget::at(&app.editor().workspace().hovered_context().unwrap()).unwrap();
        app.view(ViewportOp::ResetDeckZoom { target }).unwrap();
        assert_eq!(app.layout().focus(), right);
        assert_eq!(app.editor().workspace().mixer().zoom(), right_zoom);
        assert_eq!(mixer_zoom(&app, left), Default::default());
    }
}

#[test]
fn stationary_mixer_gestures_zoom_the_sibling_without_retargeting_mute_or_fit() {
    let (mut app, left, right) = twins(DeckKind::Mixer, 1.0);
    let viewport = Rect::new(0.0, 0.0, 1600.0, 1000.0);
    crate::layout::apply_pane_metrics(&mut app, viewport);
    let scene = |app: &App| {
        let frame = snapshot_frame(app);
        let dl = build_display_list(&frame, viewport.w, viewport.h, 1.0, &Theme::cadence_dark());
        (frame, dl)
    };
    let zoom = mixer_zoom;
    let mut pointer = PointerController::new();
    let mods = PointerMods::default();
    app.studio(cadence_app::StudioCommand::ZoomViewOut).unwrap();
    let right_zoom = zoom(&app, right);
    assert_ne!(right_zoom, Default::default());
    app.view(WorkspaceOp::FocusTile(left)).unwrap();
    let (frame, dl) = scene(&app);
    let [x, y] = dl
        .hits()
        .entries()
        .iter()
        .find(|hit| {
            let [x, y] = hit.bounds.center();
            hit.target == HitTarget::Mixer(MixerHit::Fader(RackRef::Master))
                && resolve_tile_at(x, y, hit.target, &frame, dl.hits()) == Some(left)
        })
        .unwrap()
        .bounds
        .center();
    pointer.handle_event(
        PointerEvent::Move { x, y, mods },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(
        app.editor().workspace().hovered_context().unwrap().tile,
        Some(left)
    );
    app.press_key("Tab").unwrap();
    assert_eq!(app.layout().focus(), right);
    let selected = app.editor().workspace().selection().rack();
    assert_ne!(selected, RackRef::Master);

    for event in [
        PointerEvent::Wheel {
            x,
            y,
            delta_x: 0.0,
            delta_y: 1.0,
            mods: PointerMods { ctrl: true, ..mods },
        },
        PointerEvent::Pinch {
            x,
            y,
            delta: 0.25,
            mods,
        },
    ] {
        let before = zoom(&app, left);
        let (frame, dl) = scene(&app);
        pointer.sync_hover_with_app(&mut app, &frame, dl.hits());
        assert!(app.editor().workspace().hover_suppressed());
        pointer.handle_event(event, &mut app, &frame, dl.hits());
        assert!(zoom(&app, left).horizontal() > before.horizontal());
        assert_eq!(zoom(&app, right), right_zoom);
        assert_eq!(app.layout().focus(), right);
        assert!(app.editor().workspace().hover_suppressed());
        assert!(app.editor().workspace().hovered_context().is_none());
        let muted = app.document().flags().rack_muted(selected);
        app.press_key("w").unwrap();
        assert_ne!(app.document().flags().rack_muted(selected), muted);
        assert!(!app.document().flags().rack_muted(RackRef::Master));
    }

    // Real movement restores hover, but keyboard Fit still belongs to focus.
    let left_zoom = zoom(&app, left);
    let (frame, dl) = scene(&app);
    pointer.handle_event(
        PointerEvent::Move {
            x,
            y: y + 1.0,
            mods,
        },
        &mut app,
        &frame,
        dl.hits(),
    );
    assert_eq!(
        app.editor().workspace().hovered_context().unwrap().tile,
        Some(left)
    );
    app.press_key("f").unwrap();
    assert_eq!(app.layout().focus(), right);
    assert_eq!(zoom(&app, left), left_zoom);
    assert_eq!(zoom(&app, right), Default::default());
}

#[test]
fn macros_scroll_and_zoom_the_hovered_tile_without_changing_the_active_dial() {
    for scale in [0.85, 1.0, 1.5] {
        let (mut app, left, right) = twins(DeckKind::Macros, scale);
        app.pointer_performance(PerformanceOp::SelectMacro { index: 6 })
            .unwrap();
        pan_and_zoom_unfocused(&mut app, left, DeckKind::Macros);
        let frame = snapshot_frame(&app);
        assert_eq!(frame.focused, right);
        let first = find_macros_view_for_tile(&frame, Some(left)).unwrap();
        let second = find_macros_view_for_tile(&frame, Some(right)).unwrap();
        assert_eq!(first.selected_index, 0);
        assert_eq!(second.selected_index, 6);
        assert_eq!(first.strip_scroll, Some(1));
        assert_eq!(second.strip_scroll, None);
        assert!(first.zoom.horizontal() > 1.0 && first.zoom.vertical() > 1.0);
        assert_eq!(second.zoom, Default::default());
        app.view(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(app.editor().workspace().macros().slot(), 0);
    }
}

#[test]
fn bank_filter_and_list_position_belong_to_the_targeted_tile() {
    for scale in [0.85, 1.0, 1.5] {
        let (mut app, left, right) = twins(DeckKind::Bank, scale);
        app.press_keys(["/", "b", "a", "s", "s", "Enter"]).unwrap();
        let name = String::from("bass");
        app.pointer_performance(PerformanceOp::SelectBankMaterial {
            index: 0,
            open: false,
        })
        .unwrap();
        let selected = app.editor().workspace().selection().node();
        pan_and_zoom_unfocused(&mut app, left, DeckKind::Bank);
        let frame = snapshot_frame(&app);
        assert_eq!(frame.focused, right);
        assert_eq!(app.editor().workspace().selection().node(), selected);
        let first = find_bank_view_for_tile(&frame, Some(left)).unwrap();
        let second = find_bank_view_for_tile(&frame, Some(right)).unwrap();
        assert_eq!(first.search_query, None);
        assert_eq!(second.search_query, Some(name.clone()));
        assert!(first.patterns.len() > second.patterns.len());
        assert!(first.material_scroll > 0);
        assert_eq!(second.material_scroll, 0);
        assert!(first.zoom.horizontal() > 1.0 && first.zoom.vertical() > 1.0);
        assert_eq!(second.zoom, Default::default());
        assert!(second
            .patterns
            .iter()
            .any(|row| row.selected && Some(row.id) == selected));
        app.view(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(app.editor().workspace().bank().query().as_str(), "");
        app.view(WorkspaceOp::FocusTile(right)).unwrap();
        assert_eq!(app.editor().workspace().bank().query().as_str(), name);
        assert_eq!(app.editor().workspace().selection().node(), selected);
    }
}

#[test]
fn a_replaced_pane_cannot_redirect_an_old_gesture_to_its_sibling() {
    for deck in [DeckKind::Bank, DeckKind::Macros, DeckKind::Mixer] {
        let (mut app, old, sibling) = twins(deck, 1.0);
        let target = ViewportTarget::tile(old, deck);
        app.view(WorkspaceOp::SetTileKind {
            tile: old,
            kind: DeckKind::Pattern,
        })
        .unwrap();
        app.view(WorkspaceOp::FocusTile(sibling)).unwrap();
        let bank = app.editor().workspace().bank().clone();
        let macros = *app.editor().workspace().macros();
        let mixer = *app.editor().workspace().mixer();
        for op in [
            ViewportOp::ZoomDeckHorizontal {
                target,
                factor: 2.0,
                anchor: None,
            },
            ViewportOp::ZoomDeckVertical {
                target,
                factor: 1.5,
            },
            ViewportOp::ScrollDeck {
                target,
                delta_x: 1.0,
                delta_y: 1.0,
            },
        ] {
            app.view(op).unwrap();
        }
        assert_eq!(app.editor().workspace().bank(), &bank);
        assert_eq!(app.editor().workspace().macros(), &macros);
        assert_eq!(app.editor().workspace().mixer(), &mixer);
    }
}

#[test]
fn pinned_viewports_move_with_their_lens_across_resize_swap_and_song_undo() {
    use cadence_app::layout::{DropZone, TileNode};
    for kind in [DeckKind::Mixer, DeckKind::Bank, DeckKind::Macros] {
        let (mut app, left, right) = twins(kind, 1.0);
        let zoom = |app: &App| match kind {
            DeckKind::Mixer => app.editor().workspace().mixer().zoom(),
            DeckKind::Bank => app.editor().workspace().bank().zoom(),
            DeckKind::Macros => app.editor().workspace().macros().zoom(),
            _ => unreachable!(),
        };
        let original = zoom(&app);
        app.view(WorkspaceOp::FocusTile(left)).unwrap();
        let target = ViewportTarget::tile(left, kind);
        app.view(ViewportOp::ZoomDeckHorizontal {
            target,
            factor: 1.5,
            anchor: None,
        })
        .unwrap();
        app.view(ViewportOp::ZoomDeckVertical {
            target,
            factor: 1.25,
        })
        .unwrap();
        let pinned = zoom(&app);
        assert_ne!(original, pinned);
        app.author(cadence_app::ScoreEdit::SetTempo { bpm: 131.0 })
            .unwrap();
        let TileNode::Split { id, .. } = *app.layout().root() else {
            panic!("split required")
        };
        app.view(WorkspaceOp::ResizeSplit {
            split: id,
            ratio: 0.64,
        })
        .unwrap();
        app.view(WorkspaceOp::DockTile {
            src: left,
            dst: right,
            zone: DropZone::Swap,
        })
        .unwrap();
        crate::layout::apply_pane_metrics(&mut app, Rect::new(0.0, 0.0, 1300.0, 900.0));
        app.author(cadence_app::HistoryStep::Undo).unwrap();
        assert_eq!(app.layout().focus(), right);
        assert!(app.layout().is_pinned(right));
        assert_eq!(zoom(&app), pinned);
        app.view(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(zoom(&app), original);
    }
}

fn mixer_zoom(app: &App, tile: cadence_app::layout::TileId) -> cadence_app::view::ListZoom {
    let Some(cadence_app::view::PaneContent::Mixer { zoom, .. }) = app.pane_content(tile) else {
        panic!("Expected mixer tile")
    };
    zoom
}
