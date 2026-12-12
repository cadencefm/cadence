//! Pointer drag promotion and continuous 1D/2D/timeline/waveform/patchbay drag stepping.
use super::motion::step_active_drag;
use super::promote::DragStart;
use super::*;

impl PointerController {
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
        let identity = PressIdentity::capture(press_tile, entry.target, frame);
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
        if changed || !hits.overlay_matches(frame) {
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
            shape: entry.shape,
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
            shape,
            clip,
            origin,
            press_mods,
            draggable,
        }) = self.active_drag
        {
            if !draggable {
                return self.idle_result(frame, false);
            }
            let dist = (x - origin[0]).hypot(y - origin[1]);
            if dist < DRAG_START_SLOP_PX * frame.chrome.ui_scale {
                return self.idle_result(frame, false);
            }
            let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits);
            if !identity.matches(tile, target, frame) {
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
                target,
                bounds,
                shape,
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
                    app.begin_pointer_drag();
                }
                self.drag_highlight_target = (!matches!(
                    promoted,
                    ActiveDrag::MarqueeSelect { .. }
                        | ActiveDrag::PatchCable { .. }
                        | ActiveDrag::ArrangeRulerScrub { .. }
                        | ActiveDrag::PatternRulerScrub { .. }
                        | ActiveDrag::SampleCursorScrub { .. }
                        | ActiveDrag::PatternValueCanvas { .. }
                        | ActiveDrag::ArrangeMultiPlacement { .. }
                        | ActiveDrag::PatternMultiNote { .. }
                        | ActiveDrag::PatternPaintNote { .. }
                        | ActiveDrag::TileHeaderDock { .. }
                ))
                .then_some(target);
                self.active_drag = Some(promoted);
                redraw = true;
            } else {
                // Target could not resolve a valid drag (e.g. non-parameter control row).
                return self.idle_result(frame, false);
            }
        }

        if let Some(ActiveDrag::SampleCursorScrub { source, .. }) = &self.active_drag {
            if frame.lens_source(source.tile()).as_ref() != Some(source) {
                self.cancel_active_drag(app);
                return self.idle_result(frame, true);
            }
        }

        if let Some(drag) = self.active_drag.as_mut() {
            step_active_drag(
                drag,
                [x, y],
                mods,
                app,
                frame,
                hits,
                &mut outcome,
                &mut redraw,
            );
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
