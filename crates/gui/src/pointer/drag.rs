//! Pointer drag promotion and continuous 1D/2D/timeline/waveform/patchbay drag stepping.
use super::motion::Motion;
use super::promote::DragStart;
use super::*;

/// Dense pages can show more than one musical step in a logical pixel.
/// Preserve the ordinary click tolerance until motion spans a full step.
fn crossed_time_step(
    target: HitTarget,
    tile: Option<TileId>,
    origin: [f32; 2],
    dx: f32,
    frame: &FrameView,
    hits: &HitMap,
) -> bool {
    let width = match target {
        HitTarget::Arrange(
            ArrangeHit::Placement { .. } | ArrangeHit::PlacementResizeRight { .. },
        ) => tile.and_then(|id| arrange_px_per_step(hits, id, frame)),
        HitTarget::Pattern(
            PatternHit::NoteBar { .. }
            | PatternHit::NoteResizeRight { .. }
            | PatternHit::PianoRollBody,
        ) => pattern_canvas_at(hits, origin, PatternHit::PianoRollBody)
            .zip(find_pattern_view_for_tile(frame, tile))
            .map(|(bounds, view)| crate::decks::pattern::pattern_step_width(bounds, view)),
        _ => None,
    };
    width.is_some_and(|step| step > 0.0 && dx >= step)
}

impl PointerController {
    /// A fresh frame may arrive even while the pointer is stationary. A lost
    /// source ends the gesture before another tile can claim its motion.
    pub(super) fn cancel_stale_drag(
        &mut self,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> bool {
        let valid = match &self.active_drag {
            Some(ActiveDrag::Material(origin, _) | ActiveDrag::Score(origin, _)) => {
                origin.is_current(frame, hits)
            }
            Some(ActiveDrag::PatchCable(cable)) => cable.is_current(frame, hits),
            Some(ActiveDrag::Control(ControlDrag::Param1D {
                kind: Param1DKind::RadialPetal { stamp, .. },
                ..
            })) => stamp.matches_scrub(frame) && hits.overlay_matches(frame),
            Some(
                ActiveDrag::Sample(SampleDrag::CursorScrub { source, .. })
                | ActiveDrag::Sample(SampleDrag::Marker { source, .. })
                | ActiveDrag::Control(ControlDrag::SteppedControl {
                    kind: SteppedControlKind::SampleToolbar { source, .. },
                    ..
                }),
            ) => source.matches_sample(frame) && hits.lens_matches(frame, source.tile()),
            _ => true,
        };
        !valid && self.cancel_active_drag(app)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_left_down(
        &mut self,
        now: Instant,
        x: f32,
        y: f32,
        mods: PointerMods,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        // Cancel any lingering drag session before starting a fresh press.
        self.cancel_active_drag(app);

        let Some(entry) = hits.hit_test(x, y).copied() else {
            return self.idle_result(frame, hover_changed);
        };

        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;

        let press_tile = resolve_tile_at(x, y, entry.target, frame, hits);
        let identity = PressIdentity::capture(press_tile, entry.target, frame, hits);
        // A rapid second press can land on a replacement sheet or on an
        // exposed deck. Consume it before it can move focus or arm a drag.
        let changed = self.last_click.as_ref().is_some_and(|previous| {
            if !previous.nearby(now, [x, y], frame.chrome.ui_scale) {
                return false;
            }
            match (&previous.identity, &identity) {
                (PressIdentity::Overlay(first), PressIdentity::Overlay(next)) => {
                    first.same_keyboard_session(next)
                        && (previous.target != entry.target
                            || !previous.identity.same_target(&identity, entry.target))
                }
                (PressIdentity::Overlay(_), _) => true,
                (PressIdentity::Lens(Some(_)), _) => {
                    previous.target == entry.target && previous.identity != identity
                }
                _ => false,
            }
        });
        if changed || !hits.overlay_matches(frame) || !identity.on_map(hits) {
            self.last_click = None;
            return self.idle_result(frame, true);
        }

        // Focus the clicked deck before dispatching any deck-local controls.
        if !matches!(
            entry.target,
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_)
        ) {
            if let Some(tile) = press_tile {
                if tile != frame.focused {
                    apply_op(app, WorkspaceOp::FocusTile(tile), &mut outcome, &mut redraw);
                }
            }
        }

        let draggable = binding::source_for_hit(entry.target, press_tile, frame).is_some()
            || match entry.target {
                HitTarget::Pattern(PatternHit::PianoRollBody) => {
                    find_pattern_view_for_tile(frame, press_tile)
                        .is_some_and(pattern_view_can_edit_notes)
                }
                _ => is_target_draggable_for_tile(entry.target, press_tile, frame),
            }
            || (mods.shift && is_marquee_selectable_target(entry.target));
        self.active_drag = Some(ActiveDrag::Pending {
            target: entry.target,
            identity,
            bounds: entry.bounds,
            clip: entry.clip,
            origin: [x, y],
            press_mods: mods,
            draggable,
        });

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    pub(super) fn handle_drag_move(
        &mut self,
        x: f32,
        y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = false;

        // Promote a pending draggable press once travel exceeds `DRAG_START_SLOP_PX`.
        if let Some(ActiveDrag::Pending {
            target,
            ref identity,
            bounds,
            clip,
            origin,
            press_mods,
            draggable,
        }) = self.active_drag
        {
            if !draggable {
                return self.idle_result(frame, false);
            }
            let dx = (x - origin[0]).abs();
            let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits);
            let dist = dx.hypot(y - origin[1]);
            if dist < DRAG_START_SLOP_PX * frame.chrome.ui_scale
                && !crossed_time_step(target, tile, origin, dx, frame, hits)
            {
                return self.idle_result(frame, false);
            }
            if !identity.matches(tile, target, frame, hits) {
                self.cancel_active_drag(app);
                return self.idle_result(frame, true);
            }
            // Select the row/entity before starting a stepped or continuous control drag.
            if let HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) = target
            {
                apply_op(
                    app,
                    ControlOp::SelectControlRow(row),
                    &mut outcome,
                    &mut redraw,
                );
            }
            let effective_press_mods = PointerMods {
                alt: press_mods.alt || mods.alt,
                ..press_mods
            };
            let start = DragStart {
                timeline: match identity {
                    PressIdentity::Timeline(origin) => Some(origin),
                    _ => None,
                },
                target,
                bounds,
                clip,
                origin,
                current: [x, y],
                press_mods: effective_press_mods,
                frame,
                hits,
            };
            if let Some(promoted) = start.resolve() {
                self.last_click = None;
                if promoted.uses_undo_drag_session() {
                    apply_op(
                        app,
                        cadence_app::Command::BeginDrag,
                        &mut outcome,
                        &mut redraw,
                    );
                }
                self.drag_highlight_target = (!matches!(
                    promoted,
                    ActiveDrag::MarqueeSelect { .. }
                        | ActiveDrag::PatchCable(_)
                        | ActiveDrag::Score(_, ScoreDrag::RulerScrub { .. })
                        | ActiveDrag::Material(_, MaterialDrag::RulerScrub { .. })
                        | ActiveDrag::Sample(SampleDrag::CursorScrub { .. })
                        | ActiveDrag::Material(_, MaterialDrag::ValueCanvas { .. })
                        | ActiveDrag::Score(_, ScoreDrag::MultiPlacement { .. })
                        | ActiveDrag::Material(_, MaterialDrag::MultiNote { .. })
                        | ActiveDrag::Material(_, MaterialDrag::PaintNote { .. })
                        | ActiveDrag::Workspace(WorkspaceDrag::TileHeaderDock { .. })
                ))
                .then_some(target);
                self.active_drag = Some(promoted);
                redraw = true;
            } else {
                // Target could not resolve a valid drag (e.g. non-parameter control row).
                return self.idle_result(frame, false);
            }
        }

        if self.cancel_stale_drag(app, frame, hits) {
            return self.idle_result(frame, true);
        }

        if let Some(drag) = self.active_drag.as_mut() {
            Motion {
                pos: [x, y],
                mods,
                frame,
                hits,
            }
            .apply(drag, app, &mut outcome, &mut redraw);
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }
}

pub(super) fn resolve_tile_drop_target(
    src: TileId,
    pos: [f32; 2],
    hits: &HitMap,
) -> Option<(TileId, Rect, DropZone)> {
    for entry in hits.entries().iter().rev() {
        if let HitTarget::Chrome(ChromeHit::DeckBody { tile, .. }) = entry.target {
            if tile != src && entry.contains(pos[0], pos[1]) {
                let zone = crate::layout::drop_zone_for_point(entry.bounds, pos[0], pos[1]);
                return Some((tile, entry.bounds, zone));
            }
        }
    }
    None
}
