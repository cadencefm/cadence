use super::*;

fn twins(kind: DeckKind, ui_scale: f32) -> (App, TileId, TileId) {
    let mut app = demo_app();
    app.apply_config(cadence_core::config::UserConfig {
        ui_scale,
        ..app.config().clone()
    })
    .unwrap();
    let left = app.layout().focus();
    app.apply_pointer_op(WorkspaceOp::SetTileKind { tile: left, kind })
        .unwrap();
    if !app.layout().is_pinned(left) {
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(left))
            .unwrap();
    }
    app.apply_pointer_op(WorkspaceOp::SplitTile {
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
        app.apply_pointer_op(MixerOp::SelectMixerRack(
            cadence_core::mixer::RackRef::Master,
        ))
        .unwrap();
        app.zoom_view(-1);
        let right_zoom = app.mixer_ui().zoom();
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
        app.apply_pointer_op(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(app.mixer_ui().zoom(), lens(left).zoom);
        assert_eq!(
            app.mixer_ui().page_size() + 1,
            faders.len(),
            "scale {scale}"
        );
        app.apply_pointer_op(WorkspaceOp::FocusTile(right)).unwrap();
        PointerController::new().apply_synthetic_gesture(
            SyntheticPointerGesture::Move {
                x,
                y,
                mods: Default::default(),
            },
            &mut app,
            &frame,
            hits,
        );
        app.apply_pointer_op(ViewportOp::ResetDeckZoom { deck: kind })
            .unwrap();
        assert_eq!(app.layout().focus(), right);
        assert_eq!(app.mixer_ui().zoom(), right_zoom);
        assert_eq!(
            app.mixer_viewport_context(left).unwrap().0,
            Default::default()
        );
    }
}

#[test]
fn macros_scroll_and_zoom_the_hovered_tile_without_changing_the_active_dial() {
    for scale in [0.85, 1.0, 1.5] {
        let (mut app, left, right) = twins(DeckKind::Macros, scale);
        app.apply_pointer_op(PerformanceOp::SelectMacro { index: 6 })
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
        app.apply_pointer_op(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(app.macro_ui().slot(), 0);
    }
}

#[test]
fn bank_filter_and_list_position_belong_to_the_targeted_tile() {
    for scale in [0.85, 1.0, 1.5] {
        let (mut app, left, right) = twins(DeckKind::Bank, scale);
        app.press_keys(["/", "b", "a", "s", "s", "Enter"]).unwrap();
        let name = String::from("bass");
        app.apply_pointer_op(PerformanceOp::SelectBankMaterial {
            index: 0,
            open: false,
        })
        .unwrap();
        let selected = app.selected_node();
        pan_and_zoom_unfocused(&mut app, left, DeckKind::Bank);
        let frame = snapshot_frame(&app);
        assert_eq!(frame.focused, right);
        assert_eq!(app.selected_node(), selected);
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
        app.apply_pointer_op(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(app.query(), "");
        app.apply_pointer_op(WorkspaceOp::FocusTile(right)).unwrap();
        assert_eq!(app.query(), name);
        assert_eq!(app.selected_node(), selected);
    }
}

#[test]
fn a_replaced_pane_cannot_redirect_an_old_gesture_to_its_sibling() {
    use cadence_app::pointer::HoveredContext;
    for deck in [DeckKind::Bank, DeckKind::Macros, DeckKind::Mixer] {
        let (mut app, old, sibling) = twins(deck, 1.0);
        app.apply_pointer_op(WorkspaceOp::SetTileKind {
            tile: old,
            kind: DeckKind::Pattern,
        })
        .unwrap();
        app.apply_pointer_op(WorkspaceOp::FocusTile(sibling))
            .unwrap();
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [24.0, 24.0],
            tile: Some(old),
            deck: Some(deck),
            entity: None,
            param: None,
            radial_target: None,
        }));
        let bank = app.bank_ui().clone();
        let macros = *app.macro_ui();
        let mixer = *app.mixer_ui();
        for op in [
            ViewportOp::ZoomDeckHorizontal {
                deck,
                factor: 2.0,
                anchor: None,
            },
            ViewportOp::ZoomDeckVertical { deck, factor: 1.5 },
            ViewportOp::ScrollDeck {
                deck,
                delta_x: 1.0,
                delta_y: 1.0,
            },
        ] {
            app.apply_pointer_op(op).unwrap();
        }
        assert_eq!(app.bank_ui(), &bank);
        assert_eq!(app.macro_ui(), &macros);
        assert_eq!(app.mixer_ui(), &mixer);
    }
}

#[test]
fn pinned_viewports_move_with_their_lens_across_resize_swap_and_song_undo() {
    use cadence_app::layout::{DropZone, TileNode};
    for kind in [DeckKind::Mixer, DeckKind::Bank, DeckKind::Macros] {
        let (mut app, left, right) = twins(kind, 1.0);
        let zoom = |app: &App| match kind {
            DeckKind::Mixer => app.mixer_ui().zoom(),
            DeckKind::Bank => app.bank_ui().zoom(),
            DeckKind::Macros => app.macro_ui().zoom(),
            _ => unreachable!(),
        };
        let original = zoom(&app);
        app.apply_pointer_op(WorkspaceOp::FocusTile(left)).unwrap();
        app.zoom_deck_horizontal(kind, 1.5);
        app.zoom_deck_vertical(kind, 1.25);
        let pinned = zoom(&app);
        assert_ne!(original, pinned);
        app.apply(Action::SetTempo { bpm: 131.0 }).unwrap();
        let TileNode::Split { id, .. } = *app.layout().root() else {
            panic!("split required")
        };
        app.apply_pointer_op(WorkspaceOp::ResizeSplit {
            split: id,
            ratio: 0.64,
        })
        .unwrap();
        app.apply_pointer_op(WorkspaceOp::DockTile {
            src: left,
            dst: right,
            zone: DropZone::Swap,
        })
        .unwrap();
        crate::layout::apply_pane_metrics(&mut app, Rect::new(0.0, 0.0, 1300.0, 900.0));
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.layout().focus(), right);
        assert!(app.layout().is_pinned(right));
        assert_eq!(zoom(&app), pinned);
        app.apply_pointer_op(WorkspaceOp::FocusTile(left)).unwrap();
        assert_eq!(zoom(&app), original);
    }
}
