//! Left-click, double-click, right-click Marking-Menu ray, and shared entity selection.
use super::*;
mod activate;
mod controls;
mod materials;
mod radial;
mod selection;
mod workspace;
pub(super) use radial::radial_target_for_hit_with_param;
use radial::{radial, radial_target_for_hit};
use selection::is_reanchorable_sibling_hit;
#[derive(Clone, Copy)]
struct Click<'a> {
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    mods: PointerMods,
    is_double_click: bool,
    frame: &'a FrameView,
}

impl PointerController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_left_up(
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
        let Some(drag) = self.active_drag.take() else {
            return self.idle_result(frame, hover_changed);
        };
        self.drag_highlight_target = None;

        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;
        let mut radial_req = None;

        match drag {
            ActiveDrag::Pending {
                target,
                bounds,
                origin,
                ..
            } => {
                // Fire click only when release stays over the pressed target (or within drag slop).
                let dist = (x - origin[0]).hypot(y - origin[1]);
                let release_hit = hits.hit_test(x, y).map(|e| e.target);
                if release_hit == Some(target) || dist <= DRAG_START_SLOP_PX {
                    if matches!(target, HitTarget::Radial(RadialHit::Backdrop)) {
                        // Sibling re-anchoring: single left-click on an uncovered sibling entity
                        // re-anchors the open Capsule Radial directly to that sibling!
                        let underlying = hits
                            .hit_test_all(x, y)
                            .into_iter()
                            .find(|e| {
                                !matches!(e.target, HitTarget::Overlay(_) | HitTarget::Radial(_))
                            })
                            .copied();
                        if let Some(under) =
                            underlying.filter(|u| is_reanchorable_sibling_hit(u.target))
                        {
                            self.focus_and_select_entity(
                                x,
                                y,
                                under.target,
                                under.bounds,
                                frame,
                                hits,
                                app,
                                &mut outcome,
                                &mut redraw,
                            );
                            let under_tile = resolve_tile_at(x, y, under.target, frame, hits);
                            if let Some(rad_target) = radial_target_for_hit(
                                under.target,
                                under.bounds,
                                [x, y],
                                under_tile,
                                frame,
                            ) {
                                apply_op(
                                    app,
                                    OverlayOp::OpenRadial {
                                        target: rad_target,
                                        anchor_x: x,
                                        anchor_y: y,
                                    },
                                    &mut outcome,
                                    &mut redraw,
                                );
                                let req = RadialRequest {
                                    target: under.target,
                                    anchor_x: x,
                                    anchor_y: y,
                                };
                                self.last_radial_request = Some(req);
                                radial_req = Some(req);
                            } else {
                                apply_op(app, OverlayOp::CloseRadial, &mut outcome, &mut redraw);
                                self.last_radial_request = None;
                            }
                        } else {
                            apply_op(app, OverlayOp::CloseRadial, &mut outcome, &mut redraw);
                            self.last_radial_request = None;
                        }
                        redraw = true;
                    } else {
                        let is_double_click = self.consume_or_record_click(
                            now,
                            [x, y],
                            target,
                            frame.chrome.ui_scale,
                        );
                        let tile = resolve_tile_at(x, y, target, frame, hits);
                        Click {
                            target,
                            bounds,
                            pos: [x, y],
                            tile,
                            mods,
                            is_double_click,
                            frame,
                        }
                        .dispatch(app, &mut outcome, &mut redraw);
                    }
                }
            }
            ActiveDrag::PatchCable { from_module, .. } => {
                redraw = true;
                if let Some((to_module, to_port_index, _)) =
                    find_nearest_input_port(from_module, [x, y], hits, frame.chrome.ui_scale)
                {
                    apply_op(
                        app,
                        SoundOp::ConnectRackCable {
                            from_module,
                            to_module,
                            to_port_index,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::ArrangePlacement {
                lane_id,
                placement_id,
                resize: false,
                duplicate_on_drop: true,
                origin_step,
                last_sent,
                ..
            } => {
                redraw = true;
                if last_sent != origin_step {
                    apply_op(
                        app,
                        ScoreOp::DuplicateArrangePlacement {
                            lane_id,
                            placement_id,
                            new_start_step: last_sent,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::PatternNote {
                source,
                cur_step,
                cur_midi,
                origin_step,
                origin_midi,
                duplicate_on_drop: true,
                ..
            } => {
                redraw = true;
                if (cur_step, cur_midi) != (origin_step, origin_midi) {
                    apply_op(
                        app,
                        MaterialOp::DuplicatePatternNote {
                            from: source,
                            to_step: cur_step,
                            to_midi: cur_midi,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::PatternMultiNote {
                applied_delta: (ds, dm),
                duplicate_on_drop: true,
                ..
            } => {
                redraw = true;
                if (ds, dm) != (0, 0) {
                    apply_op(
                        app,
                        MaterialOp::DuplicatePatternMultiNotes {
                            delta_step: ds,
                            delta_midi: dm,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::ArrangeMultiPlacement {
                items,
                last_delta: (dl, ds),
                duplicate_on_drop: true,
                ..
            } => {
                redraw = true;
                if (dl, ds) != (0, 0) {
                    apply_op(
                        app,
                        ScoreOp::DuplicateArrangePlacementsGroup {
                            items,
                            delta_lane: dl,
                            delta_steps: ds,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::TileHeaderDock { src, .. } => {
                redraw = true;
                if let Some((dst, _, zone)) =
                    super::drag::resolve_tile_drop_target(src, [x, y], hits)
                {
                    apply_op(
                        app,
                        WorkspaceOp::DockTile { src, dst, zone },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::BindControl { source, .. } => {
                redraw = true;
                if let Some((address, _, _)) = binding::drop_target(source, [x, y], frame, hits) {
                    apply_op(
                        app,
                        ControlOp::BindControl { source, address },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            other => {
                if other.uses_undo_drag_session() {
                    app.end_pointer_drag();
                }
                redraw = true;
            }
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: radial_req,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn focus_and_select_entity(
        &mut self,
        x: f32,
        y: f32,
        effective_target: HitTarget,
        effective_bounds: Rect,
        frame: &FrameView,
        hits: &HitMap,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        match effective_target {
            HitTarget::Chrome(
                ChromeHit::DeckBody { tile, .. }
                | ChromeHit::TileHeader(tile)
                | ChromeHit::TileLensButton(tile)
                | ChromeHit::TilePinButton(tile)
                | ChromeHit::TileZoomButton(tile)
                | ChromeHit::TileSplitButton(tile)
                | ChromeHit::TileCloseButton(tile),
            ) => {
                if tile != frame.focused {
                    apply_op(app, WorkspaceOp::FocusTile(tile), outcome, redraw);
                }
            }
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_) => {}
            _ => {
                if let Some(tile) = resolve_tile_at(x, y, effective_target, frame, hits) {
                    if tile != frame.focused {
                        apply_op(app, WorkspaceOp::FocusTile(tile), outcome, redraw);
                    }
                }
            }
        }
        Click {
            target: effective_target,
            bounds: effective_bounds,
            pos: [x, y],
            tile: resolve_tile_at(x, y, effective_target, frame, hits),
            mods: PointerMods::default(),
            is_double_click: false,
            frame,
        }
        .select_for_radial(app, outcome, redraw);
    }

    pub(super) fn handle_right_down(
        &mut self,
        x: f32,
        y: f32,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        self.cancel_active_drag(app);
        let Some(entry) = hits.hit_test(x, y).copied() else {
            return self.idle_result(frame, false);
        };

        let mut outcome = Outcome::default();
        let mut redraw = true;

        // Right-Click on a bindable Sculpt slider capsule opens and parks its `Macro / MIDI / Curve` Bind sub-ring!
        if let HitTarget::Radial(RadialHit::Petal(index)) = entry.target {
            if radial(frame)
                .and_then(|r| r.petals.get(index))
                .is_some_and(|p| p.bindable)
            {
                apply_op(
                    app,
                    OverlayOp::OpenRadialPetalBind { index },
                    &mut outcome,
                    &mut redraw,
                );
                return PointerResult {
                    outcome,
                    redraw,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: self.hovered.map(|h| h.target),
                };
            }
        }

        // Right-Click anywhere inside an open sub-ring pops one level up without closing or re-opening!
        if matches!(entry.target, HitTarget::Radial(_))
            && radial(frame).is_some_and(|r| r.can_go_back)
        {
            apply_op(app, OverlayOp::PopRadial, &mut outcome, &mut redraw);
            return PointerResult {
                outcome,
                redraw,
                cursor: self.current_cursor(frame),
                radial: None,
                hovered: self.hovered.map(|h| h.target),
            };
        }

        let (effective_target, effective_bounds) = match entry.target {
            HitTarget::Overlay(OverlayHit::Backdrop) => {
                apply_op(app, OverlayOp::DismissOverlay, &mut outcome, &mut redraw);
                self.last_radial_request = None;
                return PointerResult {
                    outcome,
                    redraw,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: self.hovered.map(|h| h.target),
                };
            }
            HitTarget::Radial(RadialHit::Backdrop) => {
                // Re-anchor cleanly if right-clicking a deck target underneath the backdrop;
                // otherwise close the open root radial.
                let underlying = hits
                    .hit_test_all(x, y)
                    .into_iter()
                    .find(|e| !matches!(e.target, HitTarget::Overlay(_) | HitTarget::Radial(_)))
                    .copied();
                if let Some(under) = underlying {
                    (under.target, under.bounds)
                } else {
                    apply_op(app, OverlayOp::CloseRadial, &mut outcome, &mut redraw);
                    self.last_radial_request = None;
                    return PointerResult {
                        outcome,
                        redraw,
                        cursor: self.current_cursor(frame),
                        radial: None,
                        hovered: self.hovered.map(|h| h.target),
                    };
                }
            }
            HitTarget::Radial(_) => {
                apply_op(app, OverlayOp::CloseRadial, &mut outcome, &mut redraw);
                self.last_radial_request = None;
                return PointerResult {
                    outcome,
                    redraw,
                    cursor: self.current_cursor(frame),
                    radial: None,
                    hovered: self.hovered.map(|h| h.target),
                };
            }
            other => (other, entry.bounds),
        };

        self.focus_and_select_entity(
            x,
            y,
            effective_target,
            effective_bounds,
            frame,
            hits,
            app,
            &mut outcome,
            &mut redraw,
        );

        let effective_tile = resolve_tile_at(x, y, effective_target, frame, hits);
        let Some(rad_target) = radial_target_for_hit(
            effective_target,
            effective_bounds,
            [x, y],
            effective_tile,
            frame,
        ) else {
            if matches!(frame.overlay, Some(OverlayView::Radial(_))) {
                apply_op(app, OverlayOp::CloseRadial, &mut outcome, &mut redraw);
            }
            self.last_radial_request = None;
            return PointerResult {
                outcome,
                redraw,
                cursor: self.current_cursor(frame),
                radial: None,
                hovered: self.hovered.map(|h| h.target),
            };
        };

        apply_op(
            app,
            OverlayOp::OpenRadial {
                target: rad_target,
                anchor_x: x,
                anchor_y: y,
            },
            &mut outcome,
            &mut redraw,
        );

        // Arm dwell-free `0ms` Marking-Menu ray from `[x, y]` immediately on Right-Down!
        self.right_ray = Some(RadialRayGesture::Aiming {
            trigger: RayTrigger::RightButton,
            center: [x, y],
            current: [x, y],
            aimed_petal: None,
            left_center: false,
        });

        let req = RadialRequest {
            target: effective_target,
            anchor_x: x,
            anchor_y: y,
        };
        self.last_radial_request = Some(req);

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: Some(req),
            hovered: self.hovered.map(|h| h.target),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_stationary_target_pie(
        &mut self,
        x: f32,
        y: f32,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) -> Option<RadialRequest> {
        let entry = hits.hit_test(x, y).copied()?;
        if matches!(entry.target, HitTarget::Overlay(_) | HitTarget::Radial(_)) {
            apply_op(app, OverlayOp::DismissOverlay, outcome, redraw);
            self.last_radial_request = None;
            return None;
        }
        self.focus_and_select_entity(
            x,
            y,
            entry.target,
            entry.bounds,
            frame,
            hits,
            app,
            outcome,
            redraw,
        );
        let tile = resolve_tile_at(x, y, entry.target, frame, hits);
        let rad_target = radial_target_for_hit(entry.target, entry.bounds, [x, y], tile, frame)?;
        apply_op(
            app,
            OverlayOp::OpenRadial {
                target: rad_target,
                anchor_x: x,
                anchor_y: y,
            },
            outcome,
            redraw,
        );
        let req = RadialRequest {
            target: entry.target,
            anchor_x: x,
            anchor_y: y,
        };
        self.last_radial_request = Some(req);
        Some(req)
    }

    /// Bloom a Left-Hand Key-Hold Cursor Pie (`Q`, `G`, `T`, `Z`, `V`) immediately (`0ms`) at
    /// `cursor_pos` (falling back to `fallback_pos`) and arm the Marking-Menu ray so cursor flick
    /// + `KeyEventKind::Release` fires the highlighted sector in **0 clicks** (while `< 18px` tap
    ///   parks the pie open for clicking or `[tag]` taps).
    pub fn begin_key_pie(
        &mut self,
        pie_char: char,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
        fallback_pos: [f32; 2],
    ) -> PointerResult {
        self.begin_key_pie_at(Instant::now(), pie_char, app, frame, hits, fallback_pos)
    }

    pub fn begin_key_pie_at(
        &mut self,
        _now: Instant,
        pie_char: char,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
        fallback_pos: [f32; 2],
    ) -> PointerResult {
        self.cancel_active_drag(app);
        let lower = pie_char.to_ascii_lowercase();
        let [x, y] = self.cursor_pos.unwrap_or(fallback_pos);
        let mut outcome = Outcome::default();
        let mut redraw = true;
        let mut radial_req = None;

        let cross_deck_suppressed = frame.interaction.hover_suppressed;
        if lower == 'q' {
            if let Some(entry) = self
                .cursor_pos
                .and_then(|[cx, cy]| hits.hit_test(cx, cy).copied())
                .filter(|e| !matches!(e.target, HitTarget::Overlay(_) | HitTarget::Radial(_)))
                .filter(|e| {
                    !cross_deck_suppressed
                        || resolve_tile_at(x, y, e.target, frame, hits) == Some(frame.focused)
                })
            {
                self.focus_and_select_entity(
                    x,
                    y,
                    entry.target,
                    entry.bounds,
                    frame,
                    hits,
                    app,
                    &mut outcome,
                    &mut redraw,
                );
                let tile = resolve_tile_at(x, y, entry.target, frame, hits);
                let rad_target =
                    radial_target_for_hit(entry.target, entry.bounds, [x, y], tile, frame)
                        .unwrap_or(frame.interaction.focus);
                apply_op(
                    app,
                    OverlayOp::OpenRadial {
                        target: rad_target,
                        anchor_x: x,
                        anchor_y: y,
                    },
                    &mut outcome,
                    &mut redraw,
                );
                let req = RadialRequest {
                    target: entry.target,
                    anchor_x: x,
                    anchor_y: y,
                };
                self.last_radial_request = Some(req);
                radial_req = Some(req);
            } else {
                let target = frame.interaction.focus;
                apply_op(
                    app,
                    OverlayOp::OpenRadial {
                        target,
                        anchor_x: x,
                        anchor_y: y,
                    },
                    &mut outcome,
                    &mut redraw,
                );
            }
        } else {
            let leader = match lower {
                'g' => cadence_app::RadialLeader::Go,
                't' => cadence_app::RadialLeader::Transport,
                'z' => cadence_app::RadialLeader::Window,
                'v' => {
                    // For `V` (Deck Lens Pie), hover-focus the deck under the cursor first unless
                    // cross-deck hover was explicitly suppressed by `1..5`, `Tab`, or `G` Go Pie.
                    if !cross_deck_suppressed {
                        if let Some([cx, cy]) = self.cursor_pos {
                            if let Some(entry) = hits.hit_test(cx, cy).copied() {
                                if let Some(tile) =
                                    resolve_tile_at(cx, cy, entry.target, frame, hits)
                                {
                                    if tile != frame.focused {
                                        apply_op(
                                            app,
                                            WorkspaceOp::FocusTile(tile),
                                            &mut outcome,
                                            &mut redraw,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    cadence_app::RadialLeader::Lens
                }
                _ => return self.idle_result(frame, false),
            };
            apply_op(
                app,
                OverlayOp::OpenRadial {
                    target: RadialTarget::Leader(leader),
                    anchor_x: x,
                    anchor_y: y,
                },
                &mut outcome,
                &mut redraw,
            );
        }

        self.right_ray = Some(RadialRayGesture::Aiming {
            trigger: RayTrigger::PieKey(lower),
            center: [x, y],
            current: [x, y],
            aimed_petal: None,
            left_center: false,
        });

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: radial_req,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    /// Complete a Key-Hold Cursor Pie ray on `KeyEventKind::Release`:
    /// cursor travel `>= 18px` activates the aimed Action/SubRing sector (or parks open on Sculpt),
    /// returning inside `< 18px` after leaving center cancels (or pops a sub-ring), and a stationary
    /// `< 18px` tap parks the pie open for clicking or `[tag]` taps.
    pub fn finish_key_pie(
        &mut self,
        pie_char: char,
        app: &mut App,
        frame: &FrameView,
    ) -> PointerResult {
        let lower = pie_char.to_ascii_lowercase();
        if self.active_pie_key() != Some(lower) {
            return self.idle_result(frame, false);
        }
        let [x, y] = match self.right_ray {
            Some(RadialRayGesture::Aiming { current, .. }) => current,
            None => self.cursor_pos.unwrap_or([0.0, 0.0]),
        };
        self.handle_right_up(x, y, false, app, frame)
    }

    pub(super) fn handle_right_ray_move(
        &mut self,
        x: f32,
        y: f32,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = true;

        if let Some(RadialRayGesture::Aiming {
            trigger,
            center,
            aimed_petal,
            mut left_center,
            ..
        }) = self.right_ray
        {
            let petal_count = radial(frame).map_or(0, |ring| ring.petals.len());
            let dist = (x - center[0]).hypot(y - center[1]);
            let hit_target = hits.hit_test(x, y).map(|e| e.target);
            let on_center_hit = matches!(
                hit_target,
                Some(HitTarget::Radial(
                    RadialHit::CenterBack | RadialHit::CenterCancel
                ))
            );
            if dist >= marking_ray_deadzone(frame.chrome.ui_scale) && !on_center_hit {
                left_center = true;
            }
            let hit_petal = if dist >= marking_ray_deadzone(frame.chrome.ui_scale) && !on_center_hit
            {
                match hit_target {
                    Some(HitTarget::Radial(RadialHit::Petal(idx))) if idx < petal_count => {
                        Some(idx)
                    }
                    _ => radial_sector_for_ray(center, [x, y], petal_count, frame.chrome.ui_scale),
                }
            } else {
                None
            };

            if hit_petal != aimed_petal {
                match hit_petal {
                    Some(idx) => apply_op(
                        app,
                        OverlayOp::HoverRadialPetal { index: idx },
                        &mut outcome,
                        &mut redraw,
                    ),
                    None => apply_op(app, OverlayOp::ClearRadialHover, &mut outcome, &mut redraw),
                }
            }

            self.right_ray = Some(RadialRayGesture::Aiming {
                trigger,
                center,
                current: [x, y],
                aimed_petal: hit_petal,
                left_center,
            });
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    pub(super) fn handle_right_up(
        &mut self,
        x: f32,
        y: f32,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
    ) -> PointerResult {
        let Some(RadialRayGesture::Aiming {
            center,
            aimed_petal,
            left_center,
            ..
        }) = self.right_ray.take()
        else {
            return self.idle_result(frame, hover_changed);
        };

        let mut outcome = Outcome::default();
        let mut redraw = true;

        let dist = (x - center[0]).hypot(y - center[1]);
        let hovered_target = self.hovered.map(|h| h.target);
        let on_center_back = matches!(
            hovered_target,
            Some(HitTarget::Radial(RadialHit::CenterBack))
        );
        let on_center_cancel = matches!(
            hovered_target,
            Some(HitTarget::Radial(RadialHit::CenterCancel))
        );
        let can_go_back = radial(frame).is_some_and(|r| r.can_go_back);

        if dist < marking_ray_deadzone(frame.chrome.ui_scale) || on_center_back || on_center_cancel
        {
            if can_go_back && (left_center || on_center_back) {
                apply_op(app, OverlayOp::PopRadial, &mut outcome, &mut redraw);
            } else if !can_go_back && left_center {
                apply_op(app, OverlayOp::CloseRadial, &mut outcome, &mut redraw);
            }
        } else {
            let petal_count = radial(frame).map_or(0, |ring| ring.petals.len());
            if let Some(idx) = aimed_petal.or_else(|| {
                radial_sector_for_ray(center, [x, y], petal_count, frame.chrome.ui_scale)
            }) {
                let is_sculpt = radial(frame)
                    .and_then(|ring| ring.petals.get(idx))
                    .is_some_and(|p| matches!(p.kind, RadialPetalKindView::Sculpt { .. }));
                if is_sculpt {
                    // Release on a Sculpt parameter petal parks the pie open without mutating value!
                    apply_op(
                        app,
                        OverlayOp::HoverRadialPetal { index: idx },
                        &mut outcome,
                        &mut redraw,
                    );
                } else {
                    // Release on an Action fires & closes; release on a SubRing transitions into it & keeps pie open.
                    apply_op(
                        app,
                        OverlayOp::ActivateRadialPetal { index: idx },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    pub(super) fn consume_or_record_click(
        &mut self,
        now: Instant,
        pos: [f32; 2],
        target: HitTarget,
        scale: f32,
    ) -> bool {
        if let Some((prev_time, prev_pos, prev_target)) = self.last_click {
            let elapsed = now.saturating_duration_since(prev_time);
            let dist = (pos[0] - prev_pos[0]).hypot(pos[1] - prev_pos[1]);
            if prev_target == target
                && elapsed <= DOUBLE_CLICK_MAX_DURATION
                && dist <= DOUBLE_CLICK_MAX_DIST_PX * scale
            {
                // Consume the double-click so a rapid third click starts a fresh sequence.
                self.last_click = None;
                return true;
            }
        }
        self.last_click = Some((now, pos, target));
        false
    }
}

impl Click<'_> {
    pub(super) fn dispatch(self, app: &mut App, outcome: &mut Outcome, redraw: &mut bool) {
        let Self {
            target,
            bounds,
            pos,
            tile,
            mods,
            is_double_click,
            frame,
            ..
        } = self;
        if is_double_click {
            if self.activate(app, outcome, redraw) {
                return;
            }
        } else if mods.alt {
            if self.reset(app, outcome, redraw) {
                return;
            }
        } else if mods.shift && self.extend_selection(app, outcome, redraw) {
            return;
        }
        if let HitTarget::Devices(DevicesHit::Row(row)) = target {
            if !is_double_click {
                apply_op(
                    app,
                    PerformanceOp::SelectDevicesRow {
                        row,
                        activate: true,
                    },
                    outcome,
                    redraw,
                );
            }
            return;
        }

        // Non-rotary control cells (`!is_knob`: stepped discrete switches `◂ Value ▸`, chain pills,
        // and 1-click picker/action pills like `Bus Out`, `Sample`, `Instrument`, `Name`) activate on single Left-Click!
        if let HitTarget::Rack(RackHit::ControlRow(row))
        | HitTarget::Effect(EffectHit::ControlRow(row)) = target
        {
            if let Some(ctrl) = find_control_view_for_tile(target, tile, frame) {
                let is_knob = ctrl.normalized.is_some() && !ctrl.discrete;
                if ctrl.is_chain_item {
                    apply_op(app, ControlOp::SelectControlRow(row), outcome, redraw);
                    apply_op(app, ControlOp::OpenFocusedControl, outcome, redraw);
                    return;
                }
                if !is_knob && !ctrl.disabled {
                    apply_op(app, ControlOp::SelectControlRow(row), outcome, redraw);
                    if ctrl.steppable {
                        let delta: i8 = if pos[0] < bounds.x + bounds.w * 0.35 {
                            -1
                        } else {
                            1
                        };
                        let wrap_addr = (!ctrl.controlled).then_some(ctrl.address).flatten();
                        apply_op(
                            app,
                            ControlOp::ClickControl {
                                row,
                                delta,
                                wrap: wrap_addr,
                            },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(app, ControlOp::OpenFocusedControl, outcome, redraw);
                    }
                    return;
                }
            }
        }

        if self.select(app, outcome, redraw) {
            return;
        }

        match target {
            HitTarget::Chrome(h) => self.chrome(h, app, outcome, redraw),
            HitTarget::Arrange(h) => self.arrange(h, app, outcome, redraw),
            HitTarget::Pattern(h) => self.pattern(h, app, outcome, redraw),
            HitTarget::Rack(h) => self.rack(h, app, outcome, redraw),
            HitTarget::Effect(EffectHit::BypassToggle) => {
                apply_op(app, SoundOp::ToggleFocusedEffectBypass, outcome, redraw);
            }
            HitTarget::Mixer(MixerHit::Mute(rack)) => {
                apply_op(app, MixerOp::ToggleRackMute(rack), outcome, redraw);
            }
            HitTarget::Mixer(MixerHit::Solo(rack)) => {
                apply_op(app, MixerOp::ToggleRackSolo(rack), outcome, redraw);
            }
            HitTarget::Sample(h) => self.sample(h, app, outcome, redraw),
            HitTarget::Bank(h) => match h {
                BankHit::SectionPill(index) => {
                    apply_op(
                        app,
                        PerformanceOp::LaunchBankSection { index },
                        outcome,
                        redraw,
                    );
                }
                BankHit::LaunchSlot { lane_idx, slot_idx } => {
                    apply_op(
                        app,
                        PerformanceOp::LaunchBankSlot { lane_idx, slot_idx },
                        outcome,
                        redraw,
                    );
                }
                BankHit::EmptyCreate { material } => {
                    let action: PointerOp = if material {
                        OverlayOp::OpenRadial {
                            target: RadialTarget::NewMaterial { tile: None },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        }
                        .into()
                    } else {
                        ScoreOp::QuickAddLane.into()
                    };
                    apply_op(app, action, outcome, redraw);
                }
                _ => {}
            },
            HitTarget::Graph(GraphHit::ModeToggle(mode)) => {
                apply_op(app, GraphOp::SetGraphMode(mode), outcome, redraw);
            }
            HitTarget::Macros(MacroHit::AssignHandle(index)) => {
                apply_op(
                    app,
                    PerformanceOp::BeginMacroAssignment(index),
                    outcome,
                    redraw,
                );
            }
            HitTarget::Macros(MacroHit::ScrollStrip { target_first }) => {
                apply_op(
                    app,
                    PerformanceOp::SetMacroStripScroll(target_first),
                    outcome,
                    redraw,
                );
            }
            HitTarget::Devices(DevicesHit::Tab(tab)) => {
                apply_op(app, PerformanceOp::SelectDevicesTab(tab), outcome, redraw);
            }
            HitTarget::Take(TakeHit::ArmToggle) => {
                apply_op(app, PerformanceOp::ToggleTakeArmed, outcome, redraw);
            }
            HitTarget::Orbit(h) => match h {
                OrbitHit::PartPill {
                    lane_id,
                    placement_id,
                    start_step,
                } => {
                    apply_op(
                        app,
                        ScoreOp::SelectOrbitPlacement {
                            lane_id,
                            placement_id,
                            start_step,
                            open: false,
                        },
                        outcome,
                        redraw,
                    );
                }
                OrbitHit::PhaseHandle { .. } => {}
            },
            HitTarget::Overlay(h) => match h {
                OverlayHit::Backdrop => {
                    apply_op(app, OverlayOp::DismissOverlay, outcome, redraw);
                }
                OverlayHit::Tab(tab) => {
                    apply_op(app, OverlayOp::SelectOverlayTab(tab), outcome, redraw);
                }
                OverlayHit::Row(row) => {
                    let single_click_action = overlay_row_is_single_click_action(frame, row);
                    apply_op(
                        app,
                        OverlayOp::SelectOverlayRow {
                            row,
                            activate: is_double_click || single_click_action,
                        },
                        outcome,
                        redraw,
                    );
                }
                OverlayHit::FieldRow(field_index) => {
                    apply_op(
                        app,
                        OverlayOp::SelectOverlayFieldRow { field_index },
                        outcome,
                        redraw,
                    );
                }
                OverlayHit::JamKey(key) => {
                    apply_op(app, PerformanceOp::JamKey(key), outcome, redraw)
                }
                OverlayHit::LaunchPart(slot) => {
                    apply_op(app, PerformanceOp::LaunchPart(slot), outcome, redraw)
                }
                OverlayHit::BrowserAction(action) => {
                    apply_op(app, OverlayOp::BrowserAction(action), outcome, redraw);
                }
                OverlayHit::ActionButton(index) => {
                    apply_op(
                        app,
                        OverlayOp::ActivateOverlayButton { index },
                        outcome,
                        redraw,
                    );
                }
                OverlayHit::Search => {
                    apply_op(app, OverlayOp::FocusOverlaySearch, outcome, redraw);
                }
                OverlayHit::Card => {}
            },
            HitTarget::Radial(h) => match h {
                RadialHit::Backdrop | RadialHit::CenterCancel => {
                    apply_op(app, OverlayOp::CloseRadial, outcome, redraw);
                }
                RadialHit::CenterBack => {
                    apply_op(app, OverlayOp::PopRadial, outcome, redraw);
                }
                RadialHit::Crown => {
                    if matches!(
                        frame.overlay.as_ref(),
                        Some(OverlayView::Radial(r)) if r.can_go_back && r.value_input_text.is_none()
                    ) {
                        apply_op(app, OverlayOp::PopRadial, outcome, redraw);
                    }
                }
                RadialHit::Petal(index) => {
                    let is_sculpt = matches!(
                        frame.overlay.as_ref(),
                        Some(OverlayView::Radial(r))
                            if matches!(
                                r.petals.get(index).map(|p| &p.kind),
                                Some(RadialPetalKindView::Sculpt { .. })
                            )
                    );
                    if is_sculpt {
                        if is_double_click {
                            apply_op(
                                app,
                                OverlayOp::ActivateRadialPetal { index },
                                outcome,
                                redraw,
                            );
                        } else {
                            apply_op(app, OverlayOp::HoverRadialPetal { index }, outcome, redraw);
                        }
                    } else {
                        apply_op(
                            app,
                            OverlayOp::ActivateRadialPetal { index },
                            outcome,
                            redraw,
                        );
                    }
                }
            },
            _ => {}
        }
    }
}
pub(super) fn overlay_row_is_single_click_action(frame: &FrameView, row: usize) -> bool {
    match frame.overlay.as_ref() {
        Some(
            OverlayView::Confirm { .. }
            | OverlayView::Settings(_)
            | OverlayView::SongProperties(_)
            | OverlayView::Palette(_)
            | OverlayView::Picker(_)
            | OverlayView::Authoring(_)
            | OverlayView::EventInspection(_),
        ) => true,
        Some(OverlayView::FileHub(hub)) => {
            matches!(
                hub.active_tab,
                cadence_app::FileHubTab::Save | cadence_app::FileHubTab::Export
            ) || hub.rows.get(row).is_some_and(|r| r.is_action)
        }
        _ => false,
    }
}
