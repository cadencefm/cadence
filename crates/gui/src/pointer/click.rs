//! Left-click, double-click, right-click Marking-Menu ray, and shared entity selection.
use super::*;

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
                                app,
                                frame,
                            ) {
                                apply_op(
                                    app,
                                    PointerOp::OpenRadial {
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
                                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
                                self.last_radial_request = None;
                            }
                        } else {
                            apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
                            self.last_radial_request = None;
                        }
                        redraw = true;
                    } else {
                        let is_double_click = self.consume_or_record_click(now, [x, y], target);
                        let tile = resolve_tile_at(x, y, target, frame, hits);
                        dispatch_left_click(
                            target,
                            bounds,
                            [x, y],
                            tile,
                            mods,
                            is_double_click,
                            app,
                            frame,
                            &mut outcome,
                            &mut redraw,
                        );
                    }
                }
            }
            ActiveDrag::PatchCable {
                from_module,
                snap_target,
                ..
            } => {
                redraw = true;
                if let Some((to_module, to_port_index, _)) = snap_target {
                    apply_op(
                        app,
                        PointerOp::ConnectRackCable {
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
                        PointerOp::DuplicateArrangePlacement {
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
                        PointerOp::DuplicatePatternNote {
                            from_step: origin_step,
                            from_midi: origin_midi,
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
                        PointerOp::DuplicatePatternMultiNotes {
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
                        PointerOp::DuplicateArrangePlacementsGroup {
                            items,
                            delta_lane: dl,
                            delta_steps: ds,
                        },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::TileHeaderDock {
                src, drop_target, ..
            } => {
                redraw = true;
                if let Some((dst, _, zone)) = drop_target {
                    apply_op(
                        app,
                        PointerOp::DockTile { src, dst, zone },
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::MacroAssign {
                macro_index,
                drop_target,
                ..
            } => {
                redraw = true;
                if let Some((address, _, _)) = drop_target {
                    apply_op(
                        app,
                        PointerOp::BindMacroToParam {
                            index: macro_index,
                            address,
                        },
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
                    apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                }
            }
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_) => {}
            _ => {
                if let Some(tile) = resolve_tile_at(x, y, effective_target, frame, hits) {
                    if tile != frame.focused {
                        apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                    }
                }
            }
        }
        select_for_radial(
            effective_target,
            effective_bounds,
            [x, y],
            frame,
            app,
            outcome,
            redraw,
        );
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
            if app.radial_petal_is_bindable_sculpt(index) {
                apply_op(
                    app,
                    PointerOp::OpenRadialPetalBind { index },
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
            && app
                .radial()
                .is_some_and(cadence_app::RadialMenuState::can_go_back)
        {
            apply_op(app, PointerOp::PopRadial, &mut outcome, &mut redraw);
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
                apply_op(app, PointerOp::DismissOverlay, &mut outcome, &mut redraw);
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
                    apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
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
                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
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
            app,
            frame,
        ) else {
            if matches!(frame.overlay, Some(OverlayView::Radial(_))) || app.radial().is_some() {
                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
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
            PointerOp::OpenRadial {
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
            apply_op(app, PointerOp::DismissOverlay, outcome, redraw);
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
        let rad_target =
            radial_target_for_hit(entry.target, entry.bounds, [x, y], tile, app, frame)?;
        apply_op(
            app,
            PointerOp::OpenRadial {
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

        let cross_deck_suppressed = app.is_hover_suppressed_until_move();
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
                    radial_target_for_hit(entry.target, entry.bounds, [x, y], tile, app, frame)
                        .unwrap_or_else(|| app.radial_target_from_focus());
                apply_op(
                    app,
                    PointerOp::OpenRadial {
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
                let target = app.radial_target_from_focus();
                apply_op(
                    app,
                    PointerOp::OpenRadial {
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
                                            PointerOp::FocusTile(tile),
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
                PointerOp::OpenRadial {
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
            let petal_count = app
                .radial()
                .and_then(cadence_app::RadialMenuState::active_ring)
                .map_or(0, |ring| ring.petals.len());
            let dist = (x - center[0]).hypot(y - center[1]);
            let hit_target = hits.hit_test(x, y).map(|e| e.target);
            let on_center_hit = matches!(
                hit_target,
                Some(HitTarget::Radial(
                    RadialHit::CenterBack | RadialHit::CenterCancel
                ))
            );
            if dist >= MARKING_RAY_DEADZONE_PX && !on_center_hit {
                left_center = true;
            }
            let hit_petal = if dist >= MARKING_RAY_DEADZONE_PX && !on_center_hit {
                match hit_target {
                    Some(HitTarget::Radial(RadialHit::Petal(idx))) if idx < petal_count => {
                        Some(idx)
                    }
                    _ => radial_sector_for_ray(center, [x, y], petal_count),
                }
            } else {
                None
            };

            if hit_petal != aimed_petal {
                match hit_petal {
                    Some(idx) => apply_op(
                        app,
                        PointerOp::HoverRadialPetal { index: idx },
                        &mut outcome,
                        &mut redraw,
                    ),
                    None => apply_op(app, PointerOp::ClearRadialHover, &mut outcome, &mut redraw),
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
        let can_go_back = app
            .radial()
            .is_some_and(cadence_app::RadialMenuState::can_go_back);

        if dist < MARKING_RAY_DEADZONE_PX || on_center_back || on_center_cancel {
            if can_go_back && (left_center || on_center_back) {
                apply_op(app, PointerOp::PopRadial, &mut outcome, &mut redraw);
            } else if !can_go_back && left_center {
                apply_op(app, PointerOp::CloseRadial, &mut outcome, &mut redraw);
            }
        } else {
            let petal_count = app
                .radial()
                .and_then(cadence_app::RadialMenuState::active_ring)
                .map_or(0, |ring| ring.petals.len());
            if let Some(idx) =
                aimed_petal.or_else(|| radial_sector_for_ray(center, [x, y], petal_count))
            {
                let is_sculpt = app
                    .radial()
                    .and_then(cadence_app::RadialMenuState::active_ring)
                    .and_then(|ring| ring.petals.get(idx))
                    .is_some_and(cadence_app::RadialPetal::is_sculpt);
                if is_sculpt {
                    // Release on a Sculpt parameter petal parks the pie open without mutating value!
                    apply_op(
                        app,
                        PointerOp::HoverRadialPetal { index: idx },
                        &mut outcome,
                        &mut redraw,
                    );
                } else {
                    // Release on an Action fires & closes; release on a SubRing transitions into it & keeps pie open.
                    apply_op(
                        app,
                        PointerOp::ActivateRadialPetal { index: idx },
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
    ) -> bool {
        if let Some((prev_time, prev_pos, prev_target)) = self.last_click {
            let elapsed = now.saturating_duration_since(prev_time);
            let dist = (pos[0] - prev_pos[0]).hypot(pos[1] - prev_pos[1]);
            if prev_target == target
                && elapsed <= DOUBLE_CLICK_MAX_DURATION
                && dist <= DOUBLE_CLICK_MAX_DIST_PX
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

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_left_click(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    mods: PointerMods,
    is_double_click: bool,
    app: &mut App,
    frame: &FrameView,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    // `Alt+Left-Click` resets any hovered/clicked parameter knob, switch, fader, pan, send,
    // dial, cable, 2D handle, sample toolbar field, or orbit phase handle to default/unity!
    if mods.alt
        && !is_double_click
        && dispatch_alt_reset_click(target, bounds, pos, tile, mods, app, frame, outcome, redraw)
    {
        return;
    }

    if is_double_click {
        match target {
            HitTarget::Chrome(ChromeHit::TileHeader(tile)) => {
                apply_op(app, PointerOp::ToggleTileZoom(tile), outcome, redraw);
                return;
            }
            HitTarget::Arrange(
                ArrangeHit::SectionBand { instance_id }
                | ArrangeHit::FormSectionCard { instance_id, .. },
            ) => {
                apply_op(
                    app,
                    PointerOp::OpenArrangeSection { instance_id },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                length_steps,
            }) => {
                apply_op(
                    app,
                    PointerOp::OpenArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step: placement_step_at_x(bounds, pos[0], start_step, length_steps),
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id }) => {
                apply_op(app, PointerOp::OpenArrangeLane { lane_id }, outcome, redraw);
                return;
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame) {
                    Some((start_step, Some((placement_id, _)))) => {
                        apply_op(
                            app,
                            PointerOp::OpenArrangePlacement {
                                lane_id,
                                placement_id,
                                start_step,
                            },
                            outcome,
                            redraw,
                        );
                    }
                    Some((step, None)) => {
                        apply_op(
                            app,
                            PointerOp::CreateAndPlacePatternAt { lane_id, step },
                            outcome,
                            redraw,
                        );
                    }
                    None => {
                        apply_op(app, PointerOp::OpenArrangeLane { lane_id }, outcome, redraw);
                    }
                }
                return;
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput { address },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Pattern(PatternHit::PatchbayNode { tile, node_id }) => {
                apply_op(
                    app,
                    PointerOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: None,
                    },
                    outcome,
                    redraw,
                );
                apply_op(
                    app,
                    PointerOp::SetMaterialRackTab {
                        tile,
                        tab: cadence_app::MaterialRackTab::Panel,
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput {
                        address: ParamRef::Node {
                            node: node_id,
                            param,
                        },
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) => {
                apply_op(
                    app,
                    PointerOp::DeletePatternNote { step, midi },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        apply_op(
                            app,
                            PointerOp::TogglePatternNote { step, midi },
                            outcome,
                            redraw,
                        );
                        return;
                    }
                }
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    if let PatternContentView::Values { unit, range, .. } = &pat.content {
                        let step = pattern_step_at_x(bounds, pos[0], pat);
                        let value = pattern_value_at_y(bounds, pos[1], *unit, *range);
                        apply_op(
                            app,
                            PointerOp::SetValuePoint { index: step, value },
                            outcome,
                            redraw,
                        );
                        return;
                    }
                }
            }
            HitTarget::Rack(RackHit::PatchbayNode { col, row, .. }) => {
                apply_op(
                    app,
                    PointerOp::SelectPatchbayNode {
                        col,
                        row,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let (Some(rack_id), RackLensVisualView::Voice(r)) =
                        (inst.rack_ref.id(), &inst.visual)
                    {
                        apply_op(
                            app,
                            PointerOp::OpenParamValueInput {
                                address: ParamRef::Cable {
                                    rack: rack_id,
                                    zone: r.active_zone_id,
                                    cable: cable_id,
                                },
                            },
                            outcome,
                            redraw,
                        );
                        return;
                    }
                }
            }
            HitTarget::Rack(RackHit::ControlRow(_))
            | HitTarget::Effect(EffectHit::ControlRow(_)) => {
                if find_control_view_for_tile(target, tile, frame)
                    .is_none_or(|c| !c.steppable || (c.normalized.is_some() && !c.discrete))
                {
                    let _ =
                        select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                    apply_op(app, PointerOp::OpenFocusedControl, outcome, redraw);
                    return;
                }
            }
            HitTarget::Rack(RackHit::FilterHandle { module_id }) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let Some(rack_id) = inst.rack_ref.id() {
                        if let Some((zone, module)) = resolve_rack_module_id(
                            inst,
                            module_id,
                            ModuleKindTag::Filter,
                            ModuleParam::Cutoff,
                        ) {
                            apply_op(
                                app,
                                PointerOp::OpenParamValueInput {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param: ModuleParam::Cutoff,
                                    },
                                },
                                outcome,
                                redraw,
                            );
                            return;
                        }
                    }
                }
            }
            HitTarget::Rack(RackHit::EnvPoint { module_id, stage }) => {
                if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                    if let Some(rack_id) = inst.rack_ref.id() {
                        if let Some((zone, module)) = resolve_rack_module_id(
                            inst,
                            module_id,
                            ModuleKindTag::Env,
                            ModuleParam::Attack,
                        ) {
                            let param = match stage {
                                0 | 1 => ModuleParam::Attack,
                                2 => ModuleParam::Decay,
                                _ => ModuleParam::Release,
                            };
                            apply_op(
                                app,
                                PointerOp::OpenParamValueInput {
                                    address: ParamRef::Module {
                                        rack: rack_id,
                                        zone,
                                        module,
                                        param,
                                    },
                                },
                                outcome,
                                redraw,
                            );
                            return;
                        }
                    }
                }
            }
            HitTarget::Effect(
                h @ (EffectHit::FilterCutoffHandle
                | EffectHit::EqBandHandle(_)
                | EffectHit::DynamicsThresholdHandle
                | EffectHit::DriveHandle),
            ) => {
                if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                    let param = match h {
                        EffectHit::FilterCutoffHandle => EffectParam::Cutoff,
                        EffectHit::EqBandHandle(EqBandKind::Hpf) => EffectParam::Hpf,
                        EffectHit::EqBandHandle(EqBandKind::Low) => EffectParam::Low,
                        EffectHit::EqBandHandle(EqBandKind::Mid) => EffectParam::MidFreq,
                        EffectHit::EqBandHandle(EqBandKind::High) => EffectParam::High,
                        EffectHit::DynamicsThresholdHandle => match &fx.visual {
                            EffectVisualView::Limiter { .. } => EffectParam::Ceiling,
                            _ => EffectParam::Threshold,
                        },
                        EffectHit::DriveHandle => EffectParam::Drive,
                        _ => unreachable!(),
                    };
                    apply_op(
                        app,
                        PointerOp::OpenParamValueInput {
                            address: ParamRef::Effect {
                                device: fx.id,
                                param,
                            },
                        },
                        outcome,
                        redraw,
                    );
                    return;
                }
            }
            HitTarget::Mixer(MixerHit::Strip(rack)) => {
                apply_op(app, PointerOp::OpenRack(rack), outcome, redraw);
                return;
            }
            HitTarget::Mixer(MixerHit::Fader(rack)) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput {
                        address: ParamRef::Out {
                            rack,
                            param: OutParam::Gain,
                        },
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenParamValueInput {
                        address: ParamRef::Out {
                            rack,
                            param: OutParam::Pan,
                        },
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Insert(idx),
            }) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRackEffect { rack, slot: idx },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Mixer(MixerHit::DetailRow { .. }) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                apply_op(app, PointerOp::OpenFocusedControl, outcome, redraw);
                return;
            }
            HitTarget::Macros(MacroHit::Dial(_) | MacroHit::BindingRow { .. }) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                apply_op(app, PointerOp::ActivateMacroFocused, outcome, redraw);
                return;
            }
            HitTarget::Take(TakeHit::BarCard(_)) => {
                let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
                apply_op(app, PointerOp::KeepTakeSelection, outcome, redraw);
                return;
            }
            HitTarget::Bank(BankHit::SectionPill(index)) => {
                apply_op(
                    app,
                    PointerOp::OpenBankSectionDetail { index },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Bank(BankHit::MaterialRow(index)) => {
                apply_op(
                    app,
                    PointerOp::SelectBankMaterial { index, open: true },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                apply_op(
                    app,
                    PointerOp::OpenSampleToolbarValueInput { field_idx },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Orbit(OrbitHit::PartPill {
                lane_id,
                placement_id,
                start_step,
            }) => {
                apply_op(
                    app,
                    PointerOp::SelectOrbitPlacement {
                        lane_id,
                        placement_id,
                        start_step,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Graph(GraphHit::SignalNode { col, row }) => {
                apply_op(
                    app,
                    PointerOp::SelectGraphNode {
                        col,
                        row,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Graph(GraphHit::CompNode { col, row }) => {
                apply_op(
                    app,
                    PointerOp::SelectCompositionNode {
                        col,
                        row,
                        open: true,
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            _ => {}
        }
    }

    if mods.shift && !is_double_click && !mods.alt {
        match target {
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) => {
                apply_op(
                    app,
                    PointerOp::ExtendPatternNoteSelection { step, midi },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        apply_op(
                            app,
                            PointerOp::ExtendPatternNoteSelection { step, midi },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(
                            app,
                            PointerOp::ExtendPatternStepSelection { step },
                            outcome,
                            redraw,
                        );
                    }
                    return;
                }
            }
            HitTarget::Pattern(
                PatternHit::RhythmPad { step } | PatternHit::ValuePoint { index: step },
            ) => {
                apply_op(
                    app,
                    PointerOp::ExtendPatternStepSelection { step },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    apply_op(
                        app,
                        PointerOp::ExtendPatternStepSelection { step },
                        outcome,
                        redraw,
                    );
                    return;
                }
            }
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                start_step,
                length_steps,
                ..
            }) => {
                apply_op(
                    app,
                    PointerOp::ExtendArrangeSelection {
                        lane_id,
                        start_step,
                        end_step: start_step.saturating_add(length_steps).saturating_sub(1),
                    },
                    outcome,
                    redraw,
                );
                return;
            }
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
                if let Some((step, pl)) =
                    resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame)
                {
                    let (s0, s1) = match pl {
                        Some((pid, pstart)) => {
                            let len = find_arrange_view(frame)
                                .and_then(|a| a.lanes.iter().find(|l| l.id == lane_id))
                                .and_then(|l| l.placements.iter().find(|p| p.id == pid))
                                .map_or(1, |p| p.length_steps);
                            (pstart, pstart.saturating_add(len).saturating_sub(1))
                        }
                        None => (step, step),
                    };
                    apply_op(
                        app,
                        PointerOp::ExtendArrangeSelection {
                            lane_id,
                            start_step: s0,
                            end_step: s1,
                        },
                        outcome,
                        redraw,
                    );
                    return;
                }
            }
            HitTarget::Arrange(ArrangeHit::TimelineBody) => {
                if let Some(arr) = find_arrange_view(frame) {
                    if let Some(lane_id) = arr
                        .selected_lane
                        .or_else(|| arr.lanes.first().map(|l| l.id))
                    {
                        let step = arrange_step_at_x(bounds, pos[0], arr);
                        apply_op(
                            app,
                            PointerOp::ExtendArrangeSelection {
                                lane_id,
                                start_step: step,
                                end_step: step,
                            },
                            outcome,
                            redraw,
                        );
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    if let HitTarget::Devices(DevicesHit::Row(row)) = target {
        if !is_double_click {
            apply_op(
                app,
                PointerOp::SelectDevicesRow {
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
        if let Some(ctrl) = find_control_view(target, frame) {
            let is_knob = ctrl.normalized.is_some() && !ctrl.discrete;
            if ctrl.is_chain_item {
                apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
                apply_op(app, PointerOp::OpenFocusedControl, outcome, redraw);
                return;
            }
            if !is_knob && !ctrl.disabled {
                apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
                if ctrl.steppable {
                    let delta: i8 = if pos[0] < bounds.x + bounds.w * 0.35 {
                        -1
                    } else {
                        1
                    };
                    let wrap_addr = (!ctrl.controlled).then_some(ctrl.address).flatten();
                    let before_norm = wrap_addr.and_then(|a| app.read_param_normalized(a));
                    apply_op(
                        app,
                        PointerOp::NudgeControlRow { row, delta },
                        outcome,
                        redraw,
                    );
                    if let (Some(address), Some(prev)) = (wrap_addr, before_norm) {
                        let at_wall = (delta > 0 && prev >= 0.999) || (delta < 0 && prev <= 0.001);
                        if at_wall
                            && app
                                .read_param_normalized(address)
                                .is_some_and(|after| (after - prev).abs() <= 1e-6)
                        {
                            apply_op(
                                app,
                                PointerOp::SetParamNormalized {
                                    address,
                                    norm: if delta > 0 { 0.0 } else { 1.0 },
                                },
                                outcome,
                                redraw,
                            );
                        }
                    }
                } else {
                    apply_op(app, PointerOp::OpenFocusedControl, outcome, redraw);
                }
                return;
            }
        }
    }

    if select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw) {
        return;
    }

    match target {
        HitTarget::Chrome(h) => match h {
            ChromeHit::PlayToggle | ChromeHit::AuditionBadge => {
                apply_op(app, PointerOp::TogglePlay, outcome, redraw);
            }
            ChromeHit::ModeToggle => {
                let on_editable_pattern = find_pattern_view(frame)
                    .is_some_and(pattern_view_can_edit_notes)
                    && app.focused_deck_kind() == Some(DeckKind::Pattern);
                if frame.chrome.mode_kind == cadence_app::view::UiModeKind::Compose
                    || on_editable_pattern
                {
                    apply_op(
                        app,
                        PointerOp::TogglePhraseBloom { tile: None },
                        outcome,
                        redraw,
                    );
                } else {
                    app.open_leader_radial(cadence_app::RadialLeader::Go);
                    *redraw = true;
                }
            }
            ChromeHit::ClipClear => {
                apply_op(app, PointerOp::ClearClips, outcome, redraw);
            }
            ChromeHit::FollowToggle => {
                apply_op(app, PointerOp::CycleFollow, outcome, redraw);
            }
            ChromeHit::SongPropsOpen => {
                app.open_song_properties_view(cadence_app::SongPropRow::Tempo, false);
                *redraw = true;
            }
            ChromeHit::FileHubOpen => {
                app.open_file_hub(cadence_app::FileHubTab::Quick);
                *redraw = true;
            }
            ChromeHit::PaletteOpen => {
                app.open_palette_view("");
                *redraw = true;
            }
            ChromeHit::HelpOpen => {
                app.open_help_view(None, 0);
                *redraw = true;
            }
            ChromeHit::PresetPill(preset) => {
                apply_op(
                    app,
                    PointerOp::ApplyWorkspacePreset(preset),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::AddTile => {
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::AddTile,
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::MacroBadge => {
                apply_op(app, PointerOp::OpenDeck(DeckKind::Macros), outcome, redraw);
            }
            ChromeHit::RecordBadge(kind) => {
                apply_op(app, PointerOp::OpenDeck(kind), outcome, redraw);
            }
            ChromeHit::TrailCrumb(i) => {
                apply_op(app, PointerOp::ActivateTrailCrumb(i), outcome, redraw);
            }
            ChromeHit::SplitGutter { .. } => {}
            ChromeHit::TileLensButton(tile) => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::TileLens { tile },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TilePinButton(tile) => {
                apply_op(app, PointerOp::ToggleTilePin(tile), outcome, redraw);
            }
            ChromeHit::TileZoomButton(tile) => {
                apply_op(app, PointerOp::ToggleTileZoom(tile), outcome, redraw);
            }
            ChromeHit::TileSplitButton(tile) => {
                apply_op(
                    app,
                    PointerOp::SplitTile {
                        tile,
                        axis: SplitAxis::Horizontal,
                        kind: None,
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TileCloseButton(tile) => {
                apply_op(app, PointerOp::CloseTile(tile), outcome, redraw);
            }
            ChromeHit::TileHeader(tile) | ChromeHit::DeckBody { tile, .. } => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
            }
        },
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Ruler | ArrangeHit::TimelineBody => {
                if let Some(arrange) = find_arrange_view(frame) {
                    let step = arrange_step_at_x(bounds, pos[0], arrange);
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
            }
            ArrangeHit::LaneMute { lane_id } => {
                apply_op(app, PointerOp::ToggleLaneMute { lane_id }, outcome, redraw);
            }
            ArrangeHit::LaneSolo { lane_id } => {
                apply_op(app, PointerOp::ToggleLaneSolo { lane_id }, outcome, redraw);
            }
            ArrangeHit::EmptyCreate => {
                apply_op(
                    app,
                    PointerOp::OpenCreateMenu {
                        bank_material: false,
                    },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::AddLaneButton => {
                apply_op(app, PointerOp::QuickAddLane, outcome, redraw);
            }
            ArrangeHit::FormToggle(tile) => {
                apply_op(app, PointerOp::ToggleTileForm(tile), outcome, redraw);
            }
            ArrangeHit::AddSectionButton => {
                apply_op(app, PointerOp::QuickAddSection, outcome, redraw);
            }
            ArrangeHit::CompareToggle => {
                apply_op(app, PointerOp::ToggleScoreCompare, outcome, redraw);
            }
            ArrangeHit::InlineTab(focus) => {
                apply_op(app, PointerOp::SetScoreInlineFocus(focus), outcome, redraw);
            }
            ArrangeHit::InlinePlacementPhase { placement_id } => {
                apply_op(
                    app,
                    PointerOp::CyclePlacementPhase { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementOwn { placement_id } => {
                apply_op(
                    app,
                    PointerOp::TogglePlacementOwn { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementReplace { placement_id } => {
                apply_op(
                    app,
                    PointerOp::OpenPlacementReplacePicker { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementLocal { placement_id } => {
                apply_op(
                    app,
                    PointerOp::OpenPlacementLocalSteps { placement_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlinePlacementOpenRack {
                lane_id,
                placement_id,
                start_step,
            } => {
                apply_op(
                    app,
                    PointerOp::OpenArrangePlacement {
                        lane_id,
                        placement_id,
                        start_step,
                    },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionLoop { section_id } => {
                apply_op(app, PointerOp::LoopSection { section_id }, outcome, redraw);
            }
            ArrangeHit::InlineSectionDup { section_id } => {
                apply_op(
                    app,
                    PointerOp::DuplicateSection { section_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineSectionEdit { section_id } => {
                apply_op(app, PointerOp::EditSection { section_id }, outcome, redraw);
            }
            ArrangeHit::InlineOpenOrbit { instance_id } => {
                apply_op(
                    app,
                    PointerOp::OpenOrbitLens { instance_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineLaneOpenRack { lane_id } => {
                apply_op(app, PointerOp::OpenLaneRack { lane_id }, outcome, redraw);
            }
            ArrangeHit::InlineLaneReplaceRack { lane_id } => {
                apply_op(
                    app,
                    PointerOp::OpenLaneReplaceRack { lane_id },
                    outcome,
                    redraw,
                );
            }
            ArrangeHit::InlineLaneTranspose { lane_id, delta } => {
                apply_op(
                    app,
                    PointerOp::NudgeLaneTranspose { lane_id, delta },
                    outcome,
                    redraw,
                );
            }
            _ => {}
        },
        HitTarget::Pattern(h) => match h {
            PatternHit::NoteBar { step, voice, .. } => {
                apply_op(
                    app,
                    PointerOp::SelectPatternNote { step, voice },
                    outcome,
                    redraw,
                );
            }
            PatternHit::PianoRollBody => {
                if let Some(pat) = find_pattern_view_for_tile(frame, tile) {
                    let step = pattern_step_at_x(bounds, pos[0], pat);
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                    if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll)
                    {
                        apply_op(
                            app,
                            PointerOp::ClickPatternNoteCell {
                                step,
                                midi,
                                voice: None,
                            },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                    }
                }
            }
            PatternHit::RhythmPad { step } => {
                apply_op(app, PointerOp::ToggleRhythmStep { step }, outcome, redraw);
            }
            PatternHit::SourceChip { node_id } => {
                apply_op(app, PointerOp::OpenSourceNode { node_id }, outcome, redraw);
            }
            PatternHit::MaterialTab { tile, tab } => {
                apply_op(
                    app,
                    PointerOp::SetMaterialRackTab { tile, tab },
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageChip { tile, node_id }
            | PatternHit::SideInput { tile, node_id }
            | PatternHit::MonitorHeader { tile, node_id }
            | PatternHit::PatchbayNode { tile, node_id } => {
                apply_op(
                    app,
                    PointerOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: None,
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageBypass { node_id } => {
                apply_op(
                    app,
                    PointerOp::ToggleTransformBypass { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::StageMonitorPin { tile, node_id }
            | PatternHit::MonitorUnpin { tile, node_id } => {
                apply_op(
                    app,
                    PointerOp::ToggleMaterialStageMonitorPin { tile, node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::AddStage { tile, anchor_node } => {
                apply_op(
                    app,
                    PointerOp::OpenMaterialAddStagePicker { tile, anchor_node },
                    outcome,
                    redraw,
                );
            }
            PatternHit::SideInputSwap {
                tile,
                target_node,
                side_index,
            }
            | PatternHit::PatchbaySidePort {
                tile,
                target_node,
                side_index,
            } => {
                apply_op(
                    app,
                    PointerOp::OpenMaterialSideInputPicker {
                        tile,
                        target_node,
                        side_index,
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::EditScope { tile, scope } => {
                apply_op(
                    app,
                    PointerOp::SetMaterialEditScope { tile, scope },
                    outcome,
                    redraw,
                );
            }
            PatternHit::ForkCopy { tile, node_id } => {
                apply_op(
                    app,
                    PointerOp::ForkMaterialNode { tile, node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::ClearScopeOverride {
                tile,
                authored_node,
            } => {
                apply_op(
                    app,
                    PointerOp::ClearMaterialScopeOverride {
                        tile,
                        authored_node,
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::UsesBadge { node_id } => {
                apply_op(
                    app,
                    PointerOp::OpenMaterialUsesPicker { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TraceToggle { tile } => {
                apply_op(
                    app,
                    PointerOp::ToggleMaterialTrace { tile },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TraceStep {
                tile,
                node_id,
                step,
            } => {
                apply_op(
                    app,
                    PointerOp::SelectMaterialStage {
                        tile,
                        node_id,
                        step: Some(step),
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::NewMaterialButton { tile } => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::NewMaterial { tile: Some(tile) },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::BranchButton { tile, node_id } => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::BranchPattern {
                            tile: Some(tile),
                            node_id,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformBypass { node_id } => {
                apply_op(
                    app,
                    PointerOp::ToggleTransformBypass { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformModeCycle { node_id } => {
                apply_op(
                    app,
                    PointerOp::CycleTransformMode { node_id },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TransformDial { .. } => {}
            PatternHit::ComposeToggle => {
                apply_op(
                    app,
                    PointerOp::TogglePhraseBloom { tile: None },
                    outcome,
                    redraw,
                );
            }
            PatternHit::GhostsToggle => {
                apply_op(app, PointerOp::TogglePatternGhosts, outcome, redraw);
            }
            PatternHit::ComposePetal(index) => {
                apply_op(
                    app,
                    PointerOp::ActivatePatternComposePetal { index },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TupletOption(divisor) => {
                apply_op(
                    app,
                    PointerOp::SelectPatternTupletOption { divisor },
                    outcome,
                    redraw,
                );
            }
            PatternHit::TupletBackdrop => {}
            _ => {}
        },
        HitTarget::Rack(RackHit::Tab(tab)) => {
            apply_op(app, PointerOp::SelectRackTab(tab), outcome, redraw);
        }
        HitTarget::Rack(RackHit::ToggleKitGrid) => {
            apply_op(app, PointerOp::ToggleRackKitGrid, outcome, redraw);
        }
        HitTarget::Rack(RackHit::KitZoneCard(idx)) => {
            apply_op(app, PointerOp::SelectRackKitZone(idx), outcome, redraw);
        }
        HitTarget::Rack(RackHit::ChainOverview) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Overview,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::ChainOut) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Out,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::ChainEffect(device_id)) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Effect(device_id),
                    },
                    outcome,
                    redraw,
                );
            } else {
                apply_op(app, PointerOp::OpenEffectDevice(device_id), outcome, redraw);
            }
        }
        HitTarget::Rack(RackHit::ChainEffectBypass(device_id)) => {
            apply_op(
                app,
                PointerOp::ToggleEffectBypass { device_id },
                outcome,
                redraw,
            );
        }
        HitTarget::Rack(RackHit::AddChainEffect) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::AddRackEffect {
                            rack: inst.rack_ref,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::ModulatorPill(mod_id)) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::FocusRackChain {
                        rack: inst.rack_ref,
                        focus: cadence_app::RackChainFocus::Modulator(mod_id),
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::ModulatorBypass(modulator)) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::ToggleRackModulatorBypass {
                        rack: inst.rack_ref,
                        modulator,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::ModulatorTriggerLane(modulator)) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::CycleRackModulatorTriggerLane {
                        rack: inst.rack_ref,
                        modulator,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::AddModulator) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::AddRackModulator {
                            rack: inst.rack_ref,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::AddModLink(modulator)) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::AddRackModLink {
                            rack: inst.rack_ref,
                            modulator,
                        },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::RemoveModLink(link)) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                apply_op(
                    app,
                    PointerOp::RemoveRackModLink {
                        rack: inst.rack_ref,
                        link,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::ParamDial(address)) => {
            // Discrete parameters (e.g. LFO Shape / Sync) step cleanly on single click.
            if address.is_discrete() {
                let delta: i8 = if pos[0] < bounds.x + bounds.w * 0.35 {
                    -1
                } else {
                    1
                };
                let cur = app.read_param_normalized(address).unwrap_or(0.0);
                let next = app.param_native_nudge_normalized(address, cur, i32::from(delta), false);
                let final_norm = if (next - cur).abs() <= 1e-6 {
                    if delta > 0 {
                        0.0
                    } else {
                        1.0
                    }
                } else {
                    next
                };
                apply_op(
                    app,
                    PointerOp::SetParamNormalized {
                        address,
                        norm: final_norm,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        HitTarget::Rack(RackHit::OpenSampleDeck { module_id }) => {
            apply_op(
                app,
                PointerOp::OpenRackSampleDeck { module_id },
                outcome,
                redraw,
            );
        }
        HitTarget::Rack(RackHit::ScrollQuickStrip { target_first }) => {
            apply_op(
                app,
                PointerOp::SetRackStripScroll(target_first),
                outcome,
                redraw,
            );
        }
        HitTarget::Effect(EffectHit::BypassToggle) => {
            apply_op(app, PointerOp::ToggleFocusedEffectBypass, outcome, redraw);
        }
        HitTarget::Mixer(MixerHit::Mute(rack)) => {
            apply_op(app, PointerOp::ToggleRackMute(rack), outcome, redraw);
        }
        HitTarget::Mixer(MixerHit::Solo(rack)) => {
            apply_op(app, PointerOp::ToggleRackSolo(rack), outcome, redraw);
        }
        HitTarget::Sample(h) => match h {
            SampleHit::WaveformCanvas => {
                if let Some(smp) = find_sample_view(frame) {
                    let f = sample_frame_at_x(bounds, pos[0], smp, false);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::MinimapCanvas => {
                if let Some(smp) = find_sample_view(frame) {
                    let f = sample_frame_at_x(bounds, pos[0], smp, true);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::ToolbarField(idx) => {
                apply_op(app, PointerOp::SelectSampleToolbar(idx), outcome, redraw);
            }
            SampleHit::ToggleLoop => {
                apply_op(app, PointerOp::CycleSampleLoopMode, outcome, redraw);
            }
            SampleHit::ToggleSnapZero => {
                apply_op(app, PointerOp::ToggleSampleSnapZero, outcome, redraw);
            }
            SampleHit::RiffSyncButton => {
                apply_op(app, PointerOp::WriteSampleRiffMetadata, outcome, redraw);
            }
            SampleHit::WavEditButton => {
                if let Some(smp) = find_sample_view(frame) {
                    let center = bounds.center();
                    apply_op(
                        app,
                        PointerOp::OpenRadial {
                            target: RadialTarget::Sample {
                                rack_id: smp.rack_id,
                                zone_id: smp.zone_id,
                                module_id: smp.module_id,
                                slice_index: None,
                            },
                            anchor_x: center[0],
                            anchor_y: center[1],
                        },
                        outcome,
                        redraw,
                    );
                }
            }
            SampleHit::SliceActionButton => {
                apply_op(app, PointerOp::SampleSliceOrKitAction, outcome, redraw);
            }
            SampleHit::Browse => {
                apply_op(app, PointerOp::BrowseSamples, outcome, redraw);
            }
            _ => {}
        },
        HitTarget::Bank(h) => match h {
            BankHit::SectionPill(index) => {
                apply_op(app, PointerOp::LaunchBankSection { index }, outcome, redraw);
            }
            BankHit::LaunchSlot { lane_idx, slot_idx } => {
                apply_op(
                    app,
                    PointerOp::LaunchBankSlot { lane_idx, slot_idx },
                    outcome,
                    redraw,
                );
            }
            BankHit::EmptyCreate { material } => {
                apply_op(
                    app,
                    PointerOp::OpenCreateMenu {
                        bank_material: material,
                    },
                    outcome,
                    redraw,
                );
            }
            _ => {}
        },
        HitTarget::Graph(GraphHit::ModeToggle(mode)) => {
            apply_op(app, PointerOp::SetGraphMode(mode), outcome, redraw);
        }
        HitTarget::Macros(MacroHit::AssignHandle(index)) => {
            apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
            app.set_status(format!(
                "Drag ⊕ onto any dial or fader to assign M{}",
                usize::from(index) + 1
            ));
            *redraw = true;
        }
        HitTarget::Macros(MacroHit::ScrollStrip { target_first }) => {
            apply_op(
                app,
                PointerOp::SetMacroStripScroll(target_first),
                outcome,
                redraw,
            );
        }
        HitTarget::Devices(DevicesHit::Tab(tab)) => {
            apply_op(app, PointerOp::SelectDevicesTab(tab), outcome, redraw);
        }
        HitTarget::Take(TakeHit::ArmToggle) => {
            apply_op(app, PointerOp::ToggleTakeArmed, outcome, redraw);
        }
        HitTarget::Orbit(h) => match h {
            OrbitHit::PartPill {
                lane_id,
                placement_id,
                start_step,
            } => {
                apply_op(
                    app,
                    PointerOp::SelectOrbitPlacement {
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
                apply_op(app, PointerOp::DismissOverlay, outcome, redraw);
            }
            OverlayHit::Tab(tab) => {
                apply_op(app, PointerOp::SelectOverlayTab(tab), outcome, redraw);
            }
            OverlayHit::Row(row) => {
                let single_click_action = overlay_row_is_single_click_action(frame, row);
                apply_op(
                    app,
                    PointerOp::SelectOverlayRow {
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
                    PointerOp::SelectOverlayFieldRow { field_index },
                    outcome,
                    redraw,
                );
            }
            OverlayHit::ActionButton(index) => {
                apply_op(
                    app,
                    PointerOp::ActivateOverlayButton { index },
                    outcome,
                    redraw,
                );
            }
            OverlayHit::Search => {
                apply_op(app, PointerOp::FocusOverlaySearch, outcome, redraw);
            }
            OverlayHit::Card => {}
        },
        HitTarget::Radial(h) => match h {
            RadialHit::Backdrop | RadialHit::CenterCancel => {
                apply_op(app, PointerOp::CloseRadial, outcome, redraw);
            }
            RadialHit::CenterBack => {
                apply_op(app, PointerOp::PopRadial, outcome, redraw);
            }
            RadialHit::Crown => {
                if matches!(
                    frame.overlay.as_ref(),
                    Some(OverlayView::Radial(r)) if r.can_go_back && r.value_input_text.is_none()
                ) {
                    apply_op(app, PointerOp::PopRadial, outcome, redraw);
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
                            PointerOp::ActivateRadialPetal { index },
                            outcome,
                            redraw,
                        );
                    } else {
                        apply_op(app, PointerOp::HoverRadialPetal { index }, outcome, redraw);
                    }
                } else {
                    apply_op(
                        app,
                        PointerOp::ActivateRadialPetal { index },
                        outcome,
                        redraw,
                    );
                }
            }
        },
        _ => {}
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

pub(super) fn is_reanchorable_sibling_hit(target: HitTarget) -> bool {
    matches!(
        target,
        HitTarget::Arrange(
            ArrangeHit::Placement { .. }
                | ArrangeHit::PlacementResizeRight { .. }
                | ArrangeHit::LaneHeader { .. }
                | ArrangeHit::LaneTimelineRow { .. }
                | ArrangeHit::LaneMute { .. }
                | ArrangeHit::LaneSolo { .. }
                | ArrangeHit::SectionBand { .. }
                | ArrangeHit::FormSectionCard { .. }
        ) | HitTarget::Pattern(
            PatternHit::NoteBar { .. }
                | PatternHit::NoteResizeRight { .. }
                | PatternHit::VelocityStem { .. }
                | PatternHit::RhythmPad { .. }
                | PatternHit::ValuePoint { .. }
                | PatternHit::SourceChip { .. }
                | PatternHit::StageChip { .. }
                | PatternHit::SideInput { .. }
                | PatternHit::MonitorHeader { .. }
                | PatternHit::PatchbayNode { .. }
                | PatternHit::TransformDial { .. }
                | PatternHit::ComposeToggle
                | PatternHit::GhostsToggle
                | PatternHit::ComposePetal(_)
                | PatternHit::TupletOption(_)
                | PatternHit::TupletBackdrop
        ) | HitTarget::Rack(
            RackHit::ModulePill(_)
                | RackHit::ZonePill(_)
                | RackHit::ZoneBlock { .. }
                | RackHit::PatchbayNode { .. }
                | RackHit::PatchbayPort { .. }
                | RackHit::PatchbayCable { .. }
                | RackHit::ControlRow(_)
                | RackHit::ParamDial(_)
        ) | HitTarget::Effect(EffectHit::ControlRow(_))
            | HitTarget::Mixer(
                MixerHit::Strip(_)
                    | MixerHit::Fader(_)
                    | MixerHit::Pan(_)
                    | MixerHit::Mute(_)
                    | MixerHit::Solo(_)
                    | MixerHit::DetailRow { .. }
            )
            | HitTarget::Sample(SampleHit::SliceFlag(_))
            | HitTarget::Bank(
                BankHit::LaunchSlot { .. } | BankHit::MaterialRow(_) | BankHit::SectionPill(_)
            )
            | HitTarget::Graph(
                GraphHit::SignalNode { .. } | GraphHit::SignalCable(_) | GraphHit::CompNode { .. }
            )
            | HitTarget::Macros(MacroHit::Dial(_) | MacroHit::BindingRow { .. })
            | HitTarget::Devices(DevicesHit::Row(_))
            | HitTarget::Orbit(OrbitHit::PartPill { .. })
            | HitTarget::Take(TakeHit::BarCard(_))
    )
}

/// Shared non-destructive entity-selection helper composed by both single `Left-Click`
/// (`dispatch_left_click`) and `Right-Click` / radial sibling re-anchoring (`select_for_radial`).
#[allow(clippy::too_many_arguments)]
pub(super) fn select_hit_entity(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    mods: PointerMods,
    frame: &FrameView,
    app: &mut App,
    outcome: &mut Outcome,
    redraw: &mut bool,
) -> bool {
    match target {
        HitTarget::Arrange(ArrangeHit::SectionBand { instance_id }) => {
            apply_op(
                app,
                PointerOp::SelectArrangeSection { instance_id },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Arrange(ArrangeHit::FormSectionCard { section_id, .. }) => {
            apply_op(
                app,
                PointerOp::SelectFormSection { section_id },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id }) => {
            apply_op(
                app,
                PointerOp::SelectArrangeLane { lane_id },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) => {
            match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame) {
                Some((step, Some((placement_id, start_step)))) => {
                    apply_op(
                        app,
                        PointerOp::SelectArrangePlacement {
                            lane_id,
                            placement_id,
                            start_step,
                        },
                        outcome,
                        redraw,
                    );
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
                Some((step, None)) => {
                    apply_op(
                        app,
                        PointerOp::SelectArrangeLane { lane_id },
                        outcome,
                        redraw,
                    );
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
                None => {
                    apply_op(
                        app,
                        PointerOp::SelectArrangeLane { lane_id },
                        outcome,
                        redraw,
                    );
                }
            }
            true
        }
        HitTarget::Arrange(
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                length_steps,
            }
            | ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                length_steps,
            },
        ) => {
            let start_step = if matches!(
                target,
                HitTarget::Arrange(ArrangeHit::PlacementResizeRight { .. })
            ) {
                start_step.saturating_add(length_steps.saturating_sub(1))
            } else {
                placement_step_at_x(bounds, pos[0], start_step, length_steps)
            };
            apply_op(
                app,
                PointerOp::SelectArrangePlacement {
                    lane_id,
                    placement_id,
                    start_step,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Pattern(PatternHit::NoteBar { step, voice, midi }) => {
            apply_op(
                app,
                PointerOp::ClickPatternNoteCell {
                    step,
                    midi,
                    voice: Some(voice),
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Pattern(
            PatternHit::NoteResizeRight { step, .. }
            | PatternHit::VelocityStem { step, .. }
            | PatternHit::ValuePoint { index: step },
        ) => {
            apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
            true
        }
        HitTarget::Pattern(PatternHit::PianoRollBody) => {
            if let Some(pat) = find_pattern_view(frame) {
                let step = pattern_step_at_x(bounds, pos[0], pat);
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, None);
                if let Some(midi) = pattern_midi_at_y(bounds, pos[1], pat, v_zoom, pitch_scroll) {
                    apply_op(
                        app,
                        PointerOp::ClickPatternNoteCell {
                            step,
                            midi,
                            voice: None,
                        },
                        outcome,
                        redraw,
                    );
                } else {
                    apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                }
            }
            true
        }
        HitTarget::Pattern(PatternHit::StepRuler | PatternHit::ValueCanvas) => {
            if let Some(pat) = find_pattern_view(frame) {
                let step = pattern_step_at_x(bounds, pos[0], pat);
                apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
            }
            true
        }
        HitTarget::Rack(RackHit::ModulePill(slot)) => {
            apply_op(app, PointerOp::SelectRackModule(slot), outcome, redraw);
            true
        }
        HitTarget::Rack(RackHit::ModuleBypass(module_id)) => {
            apply_op(
                app,
                PointerOp::ToggleRackModuleBypass { module_id },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Rack(RackHit::ZonePill(idx)) => {
            apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
            true
        }
        HitTarget::Rack(RackHit::ZoneMute(zone_index)) => {
            apply_op(
                app,
                PointerOp::ToggleRackZoneMuted { zone_index },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Rack(RackHit::ZoneSolo(zone_index)) => {
            apply_op(
                app,
                PointerOp::ToggleRackZoneSolo { zone_index },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Rack(RackHit::ZoneBlock { zone_id }) => {
            if let Some(inst) = find_rack_view(frame) {
                if let RackLensVisualView::Voice(rack) = &inst.visual {
                    if let Some(idx) = rack.zones.iter().position(|z| z.id == zone_id) {
                        apply_op(app, PointerOp::SelectRackZone(idx), outcome, redraw);
                    }
                }
            }
            true
        }
        HitTarget::Rack(RackHit::PatchbayNode { col, row, .. }) => {
            apply_op(
                app,
                PointerOp::SelectPatchbayNode {
                    col,
                    row,
                    open: false,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Rack(RackHit::PatchbayPort { module_id, .. }) => {
            if let Some(inst) = find_rack_view(frame) {
                if let RackLensVisualView::Voice(rack) = &inst.visual {
                    if let Some(node) = rack
                        .patchbay
                        .nodes
                        .iter()
                        .find(|n| n.module_id == module_id)
                    {
                        apply_op(
                            app,
                            PointerOp::SelectPatchbayNode {
                                col: node.col,
                                row: node.row,
                                open: false,
                            },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
            true
        }
        HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
            apply_op(app, PointerOp::SelectRackCable(cable_id), outcome, redraw);
            true
        }
        HitTarget::Rack(RackHit::ControlRow(row))
        | HitTarget::Effect(EffectHit::ControlRow(row)) => {
            apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
            true
        }
        HitTarget::Mixer(MixerHit::Strip(rack)) => {
            apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
            true
        }
        HitTarget::Mixer(MixerHit::Fader(rack)) => {
            apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
            apply_op(
                app,
                PointerOp::SelectMixerSlot(MixerSlot::Fader),
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Mixer(MixerHit::Pan(rack)) => {
            apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
            apply_op(
                app,
                PointerOp::SelectMixerSlot(MixerSlot::Pan),
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Mixer(MixerHit::DetailRow { rack, slot }) => {
            apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
            apply_op(app, PointerOp::SelectMixerSlot(slot), outcome, redraw);
            true
        }
        HitTarget::Sample(SampleHit::SliceFlag(index)) => {
            apply_op(app, PointerOp::SelectSampleSlice { index }, outcome, redraw);
            true
        }
        HitTarget::Bank(BankHit::MaterialRow(index)) => {
            apply_op(
                app,
                PointerOp::SelectBankMaterial { index, open: false },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Graph(GraphHit::SignalNode { col, row }) => {
            apply_op(
                app,
                PointerOp::SelectGraphNode {
                    col,
                    row,
                    open: false,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Graph(GraphHit::SignalCable(index)) => {
            apply_op(app, PointerOp::SelectSignalCable { index }, outcome, redraw);
            true
        }
        HitTarget::Graph(GraphHit::CompNode { col, row }) => {
            apply_op(
                app,
                PointerOp::SelectCompositionNode {
                    col,
                    row,
                    open: false,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Macros(MacroHit::Dial(index)) => {
            apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
            true
        }
        HitTarget::Macros(MacroHit::BindingRow {
            macro_index,
            binding_index,
        }) => {
            apply_op(
                app,
                PointerOp::SelectMacroBinding {
                    index: macro_index,
                    binding: binding_index,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Devices(DevicesHit::Row(row)) => {
            apply_op(
                app,
                PointerOp::SelectDevicesRow {
                    row,
                    activate: false,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Take(TakeHit::BarCard(bar_index)) => {
            apply_op(
                app,
                PointerOp::SelectTakeBar {
                    bar_index,
                    extend_mark: mods.shift,
                },
                outcome,
                redraw,
            );
            true
        }
        _ => false,
    }
}

pub(super) fn select_for_radial(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    frame: &FrameView,
    app: &mut App,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    if select_hit_entity(
        target,
        bounds,
        pos,
        PointerMods::default(),
        frame,
        app,
        outcome,
        redraw,
    ) {
        return;
    }
    match target {
        HitTarget::Arrange(ArrangeHit::LaneMute { lane_id } | ArrangeHit::LaneSolo { lane_id }) => {
            apply_op(
                app,
                PointerOp::SelectArrangeLane { lane_id },
                outcome,
                redraw,
            );
        }
        HitTarget::Pattern(PatternHit::NoteBar { step, .. } | PatternHit::RhythmPad { step }) => {
            apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
        }
        HitTarget::Mixer(MixerHit::Mute(rack) | MixerHit::Solo(rack)) => {
            apply_op(app, PointerOp::SelectMixerRack(rack), outcome, redraw);
        }
        _ => {}
    }
}

pub(super) fn radial_target_for_hit(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    app: &App,
    frame: &FrameView,
) -> Option<RadialTarget> {
    let param = primary_param_for_hit_for_tile(target, tile, app, frame);
    radial_target_for_hit_with_param(target, bounds, pos, tile, param, app, frame)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn radial_target_for_hit_with_param(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    explicit_param: Option<ParamRef>,
    app: &App,
    frame: &FrameView,
) -> Option<RadialTarget> {
    match target {
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            }
            | ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                ..
            } => Some(RadialTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            ArrangeHit::LaneTimelineRow { lane_id } => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame) {
                    Some((_, Some((placement_id, start_step)))) => {
                        Some(RadialTarget::ArrangePlacement {
                            lane_id,
                            placement_id,
                            start_step,
                        })
                    }
                    _ => Some(RadialTarget::ArrangeLane { lane_id }),
                }
            }
            ArrangeHit::LaneHeader { lane_id }
            | ArrangeHit::LaneMute { lane_id }
            | ArrangeHit::LaneSolo { lane_id } => Some(RadialTarget::ArrangeLane { lane_id }),
            ArrangeHit::SectionBand { instance_id }
            | ArrangeHit::FormSectionCard { instance_id, .. } => {
                Some(RadialTarget::ArrangeSection { instance_id })
            }
            ArrangeHit::Ruler
            | ArrangeHit::TimelineBody
            | ArrangeHit::EmptyCreate
            | ArrangeHit::AddLaneButton
            | ArrangeHit::FormToggle(_)
            | ArrangeHit::AddSectionButton
            | ArrangeHit::CompareToggle
            | ArrangeHit::InlineTab(_)
            | ArrangeHit::InlinePlacementPhase { .. }
            | ArrangeHit::InlinePlacementOwn { .. }
            | ArrangeHit::InlinePlacementReplace { .. }
            | ArrangeHit::InlinePlacementLocal { .. }
            | ArrangeHit::InlinePlacementOpenRack { .. }
            | ArrangeHit::InlineSectionLoop { .. }
            | ArrangeHit::InlineSectionDup { .. }
            | ArrangeHit::InlineSectionEdit { .. }
            | ArrangeHit::InlineOpenOrbit { .. }
            | ArrangeHit::InlineLaneOpenRack { .. }
            | ArrangeHit::InlineLaneReplaceRack { .. }
            | ArrangeHit::InlineLaneTranspose { .. } => Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Arrange,
            }),
        },
        HitTarget::Pattern(h) => {
            let node_id = find_pattern_view_for_tile(frame, tile)
                .and_then(|p| p.node_id)
                .or(app.selected_node());
            match h {
                PatternHit::SourceChip { node_id }
                | PatternHit::StageChip { node_id, .. }
                | PatternHit::SideInput { node_id, .. }
                | PatternHit::MonitorHeader { node_id, .. }
                | PatternHit::PatchbayNode { node_id, .. }
                | PatternHit::TraceStep { node_id, .. } => {
                    Some(RadialTarget::MaterialNode { node_id })
                }
                PatternHit::NewMaterialButton { tile } => {
                    Some(RadialTarget::NewMaterial { tile: Some(tile) })
                }
                PatternHit::BranchButton { tile, node_id }
                | PatternHit::AddStage {
                    tile,
                    anchor_node: node_id,
                } => Some(RadialTarget::BranchPattern {
                    tile: Some(tile),
                    node_id,
                }),
                PatternHit::TransformDial { node_id, param } => Some(RadialTarget::FocusedParam {
                    address: ParamRef::Node {
                        node: node_id,
                        param,
                    },
                }),
                PatternHit::NoteBar { step, .. }
                | PatternHit::NoteResizeRight { step, .. }
                | PatternHit::VelocityStem { step, .. }
                | PatternHit::RhythmPad { step }
                | PatternHit::ValuePoint { index: step } => node_id
                    .map(|id| RadialTarget::PatternStep { node_id: id, step })
                    .or(Some(RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    })),
                PatternHit::StepRuler
                | PatternHit::PianoRollBody
                | PatternHit::ValueCanvas
                | PatternHit::MaterialTab { .. }
                | PatternHit::StageBypass { .. }
                | PatternHit::StageMonitorPin { .. }
                | PatternHit::SideInputSwap { .. }
                | PatternHit::EditScope { .. }
                | PatternHit::ForkCopy { .. }
                | PatternHit::ClearScopeOverride { .. }
                | PatternHit::UsesBadge { .. }
                | PatternHit::TraceToggle { .. }
                | PatternHit::MonitorUnpin { .. }
                | PatternHit::PatchbaySidePort { .. }
                | PatternHit::TransformBypass { .. }
                | PatternHit::TransformModeCycle { .. }
                | PatternHit::ComposeToggle
                | PatternHit::GhostsToggle
                | PatternHit::ComposePetal(_)
                | PatternHit::TupletOption(_)
                | PatternHit::TupletBackdrop => node_id
                    .map(|id| RadialTarget::PatternStep {
                        node_id: id,
                        step: app.cursor(),
                    })
                    .or(Some(RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    })),
            }
        }
        HitTarget::Rack(h) => {
            let inst = find_rack_view_for_tile(frame, tile);
            let rack = inst.and_then(|i| {
                let rack_id = i.rack_ref.id()?;
                match &i.visual {
                    RackLensVisualView::Voice(r) => Some((rack_id, r.as_ref())),
                    _ => None,
                }
            });
            match h {
                RackHit::PatchbayCable { cable_id } => {
                    rack.map(|(rack_id, r)| RadialTarget::RackCable {
                        rack_id,
                        zone_id: r.active_zone_id,
                        cable_id,
                    })
                }
                RackHit::PatchbayNode { module_id, .. }
                | RackHit::PatchbayPort { module_id, .. }
                | RackHit::OpenSampleDeck { module_id }
                | RackHit::ModuleBypass(module_id) => {
                    rack.map(|(rack_id, r)| RadialTarget::RackModule {
                        rack_id,
                        zone_id: r.active_zone_id,
                        module_id,
                    })
                }
                RackHit::ModulePill(slot) => rack.and_then(|(rack_id, r)| {
                    r.modules
                        .get(slot)
                        .and_then(|m| m.module_id)
                        .map(|module_id| RadialTarget::RackModule {
                            rack_id,
                            zone_id: r.active_zone_id,
                            module_id,
                        })
                        .or(Some(RadialTarget::RackZone {
                            rack_id,
                            zone_id: r.active_zone_id,
                        }))
                }),
                RackHit::ZonePill(idx)
                | RackHit::KitZoneCard(idx)
                | RackHit::ZoneMute(idx)
                | RackHit::ZoneSolo(idx) => rack.and_then(|(rack_id, r)| {
                    r.zones.get(idx).map(|z| RadialTarget::RackZone {
                        rack_id,
                        zone_id: z.id,
                    })
                }),
                RackHit::ChainEffect(device_id) | RackHit::ChainEffectBypass(device_id) => app
                    .effect(device_id)
                    .map(|(rack, _)| RadialTarget::Effect { rack, device_id }),
                RackHit::AddChainEffect => {
                    inst.map(|i| RadialTarget::AddRackEffect { rack: i.rack_ref })
                }
                RackHit::ModulatorPill(modulator)
                | RackHit::ModulatorBypass(modulator)
                | RackHit::ModulatorTriggerLane(modulator) => {
                    inst.map(|i| RadialTarget::RackModulator {
                        rack: i.rack_ref,
                        modulator,
                    })
                }
                RackHit::AddModulator => {
                    inst.map(|i| RadialTarget::AddRackModulator { rack: i.rack_ref })
                }
                RackHit::AddModLink(modulator) => inst.map(|i| RadialTarget::AddRackModLink {
                    rack: i.rack_ref,
                    modulator,
                }),
                RackHit::ParamDial(address) => Some(RadialTarget::FocusedParam { address }),
                RackHit::ZoneBlock { zone_id } => {
                    rack.map(|(rack_id, _)| RadialTarget::RackZone { rack_id, zone_id })
                }
                RackHit::ControlRow(_)
                | RackHit::FilterHandle { .. }
                | RackHit::EnvPoint { .. } => {
                    if let Some(address) = explicit_param {
                        Some(RadialTarget::FocusedParam { address })
                    } else {
                        Some(app.radial_target_from_focus())
                    }
                }
                RackHit::ChainOverview
                | RackHit::ChainOut
                | RackHit::RemoveModLink(_)
                | RackHit::Tab(_)
                | RackHit::ToggleKitGrid
                | RackHit::ScrollQuickStrip { .. } => Some(app.radial_target_from_focus()),
            }
            .or(Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Rack,
            }))
        }
        HitTarget::Effect(EffectHit::ControlRow(_)) => {
            if let Some(address) = explicit_param {
                Some(RadialTarget::FocusedParam { address })
            } else {
                find_effect_view_for_tile(frame, tile)
                    .and_then(|fx| {
                        app.effect(fx.id).map(|(rack, _)| RadialTarget::Effect {
                            rack,
                            device_id: fx.id,
                        })
                    })
                    .or_else(|| Some(app.radial_target_from_focus()))
            }
        }
        HitTarget::Effect(_) => find_effect_view_for_tile(frame, tile)
            .and_then(|fx| {
                app.effect(fx.id).map(|(rack, _)| RadialTarget::Effect {
                    rack,
                    device_id: fx.id,
                })
            })
            .or_else(|| Some(app.radial_target_from_focus())),
        HitTarget::Mixer(h) => match h {
            MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Insert(idx),
            } => {
                if let Some(device_id) = app.rack_effect_id(rack, idx) {
                    Some(RadialTarget::Effect { rack, device_id })
                } else {
                    Some(RadialTarget::MixerRack { rack })
                }
            }
            MixerHit::Fader(rack) => Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                },
            }),
            MixerHit::Pan(rack) => Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                },
            }),
            MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Send(send_idx),
            } => resolve_mixer_send_param_for_tile(rack, send_idx, tile, app, frame)
                .map(|(address, _)| RadialTarget::FocusedParam { address })
                .or(Some(RadialTarget::MixerRack { rack })),
            MixerHit::Strip(rack)
            | MixerHit::Mute(rack)
            | MixerHit::Solo(rack)
            | MixerHit::DetailRow { rack, .. } => Some(RadialTarget::MixerRack { rack }),
        },
        HitTarget::Sample(h) => {
            let slice_index = match h {
                SampleHit::SliceFlag(idx) => Some(idx),
                _ => None,
            };
            find_sample_view_for_tile(frame, tile)
                .map(|s| RadialTarget::Sample {
                    rack_id: s.rack_id,
                    zone_id: s.zone_id,
                    module_id: s.module_id,
                    slice_index,
                })
                .or(Some(RadialTarget::DeckGeneric {
                    deck: DeckKind::Sample,
                }))
        }
        HitTarget::Bank(h) => match h {
            BankHit::LaunchSlot { lane_idx, slot_idx } => Some(RadialTarget::Bank {
                lane_idx,
                slot_idx: Some(slot_idx),
            }),
            BankHit::MaterialRow(index) => app
                .radial_target_for_bank_material(index)
                .or_else(|| {
                    app.selected_node()
                        .map(|node_id| RadialTarget::MaterialNode { node_id })
                })
                .or(Some(RadialTarget::Bank {
                    lane_idx: app.view_state().bank_lane_idx,
                    slot_idx: None,
                })),
            BankHit::SectionPill(index) => {
                app.radial_target_for_bank_section(index)
                    .or(Some(RadialTarget::Bank {
                        lane_idx: app.view_state().bank_lane_idx,
                        slot_idx: None,
                    }))
            }
            BankHit::SectionsPane
            | BankHit::LaunchPane
            | BankHit::EmptyCreate { material: false } => Some(RadialTarget::Bank {
                lane_idx: app.view_state().bank_lane_idx,
                slot_idx: Some(app.view_state().bank_launch_idx),
            }),
            BankHit::MaterialPane | BankHit::EmptyCreate { material: true } => app
                .selected_node()
                .map(|node_id| RadialTarget::MaterialNode { node_id })
                .or(Some(RadialTarget::DeckGeneric {
                    deck: DeckKind::Bank,
                })),
        },
        HitTarget::Graph(h) => match h {
            GraphHit::SignalNode { col, row } => Some(RadialTarget::GraphNode {
                is_composition: false,
                col,
                row,
            }),
            GraphHit::CompNode { col, row } => Some(RadialTarget::GraphNode {
                is_composition: true,
                col,
                row,
            }),
            GraphHit::SignalCable(_) | GraphHit::Canvas | GraphHit::ModeToggle(_) => {
                Some(app.radial_target_from_focus())
            }
        },
        HitTarget::Macros(h) => match h {
            MacroHit::Dial(index)
            | MacroHit::AssignHandle(index)
            | MacroHit::BindingRow {
                macro_index: index, ..
            } => Some(RadialTarget::MacroSlot { index }),
            MacroHit::ScrollStrip { .. } => Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Macros,
            }),
        },
        HitTarget::Devices(_) => Some(RadialTarget::DeckGeneric {
            deck: DeckKind::Midi,
        }),
        HitTarget::Take(_) => Some(RadialTarget::DeckGeneric {
            deck: DeckKind::Take,
        }),
        HitTarget::Orbit(OrbitHit::PartPill {
            lane_id,
            placement_id,
            start_step,
        }) => Some(RadialTarget::ArrangePlacement {
            lane_id,
            placement_id,
            start_step,
        }),
        HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. }) => app
            .block(placement_id)
            .map(|b| RadialTarget::ArrangePlacement {
                lane_id: b.lane,
                placement_id,
                start_step: b.start_step().max(0) as u32,
            }),
        HitTarget::Chrome(ChromeHit::DeckBody { tile, kind }) => {
            Some(radial_target_for_deck_tile(kind, Some(tile), app, frame))
        }
        HitTarget::Chrome(ChromeHit::TileHeader(tile)) => frame
            .decks
            .iter()
            .find(|p| p.id == tile)
            .map(|p| radial_target_for_deck_tile(p.kind, Some(tile), app, frame)),
        HitTarget::Chrome(ChromeHit::TileLensButton(tile)) => Some(RadialTarget::TileLens { tile }),
        HitTarget::Chrome(_) | HitTarget::Overlay(_) | HitTarget::Radial(_) => None,
    }
}

/// Resolve the contextual [`RadialTarget`] for a hovered deck body or tile header without
/// falling back to a sibling focused tile's entity (e.g. pressing `Q` while hovering an
/// unfocused derived `Pattern` tile opens that `Pattern`'s radial rather than `Arrange`'s).
fn radial_target_for_deck_tile(
    kind: DeckKind,
    tile: Option<TileId>,
    app: &App,
    frame: &FrameView,
) -> RadialTarget {
    match kind {
        DeckKind::Pattern => find_pattern_view_for_tile(frame, tile)
            .and_then(|p| p.node_id)
            .or(app.selected_node())
            .map(|node_id| RadialTarget::PatternStep {
                node_id,
                step: app.cursor(),
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Pattern,
            }),
        DeckKind::Rack => find_rack_view_for_tile(frame, tile)
            .and_then(|inst| match &inst.visual {
                RackLensVisualView::Voice(r) => {
                    let rack_id = inst.rack_ref.id()?;
                    let mod_id = r
                        .modules
                        .iter()
                        .find(|m| m.active)
                        .and_then(|m| m.module_id);
                    Some(match mod_id {
                        Some(module_id) => RadialTarget::RackModule {
                            rack_id,
                            zone_id: r.active_zone_id,
                            module_id,
                        },
                        None => RadialTarget::RackZone {
                            rack_id,
                            zone_id: r.active_zone_id,
                        },
                    })
                }
                RackLensVisualView::Bus(_) => Some(RadialTarget::MixerRack {
                    rack: inst.rack_ref,
                }),
                RackLensVisualView::Missing => None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Rack,
            }),
        DeckKind::Effect => find_effect_view_for_tile(frame, tile)
            .and_then(|fx| {
                app.effect(fx.id).map(|(rack, _)| RadialTarget::Effect {
                    rack,
                    device_id: fx.id,
                })
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Effect,
            }),
        DeckKind::Mixer => frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Mixer(m) => m.racks.get(m.selected_index).map(|c| c.rack),
                _ => None,
            })
            .map(|rack| RadialTarget::MixerRack { rack })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Mixer,
            }),
        DeckKind::Sample => find_sample_view(frame)
            .map(|smp| RadialTarget::Sample {
                rack_id: smp.rack_id,
                zone_id: smp.zone_id,
                module_id: smp.module_id,
                slice_index: None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Sample,
            }),
        DeckKind::Bank => frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(b) => Some(RadialTarget::Bank {
                    lane_idx: b.selected_lane_idx,
                    slot_idx: None,
                }),
                _ => None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Bank,
            }),
        DeckKind::Macros => frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Macros(m) => Some(RadialTarget::MacroSlot {
                    index: m.selected_index.min(7) as u8,
                }),
                _ => None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Macros,
            }),
        DeckKind::Output | DeckKind::Take | DeckKind::Midi => {
            RadialTarget::DeckGeneric { deck: kind }
        }
        DeckKind::Arrange | DeckKind::Graph | DeckKind::Orbit => {
            if app.focused_deck_kind() == Some(kind) {
                app.radial_target_from_focus()
            } else {
                RadialTarget::DeckGeneric { deck: kind }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_alt_reset_click(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    mods: PointerMods,
    app: &mut App,
    frame: &FrameView,
    outcome: &mut Outcome,
    redraw: &mut bool,
) -> bool {
    match target {
        HitTarget::Rack(RackHit::ControlRow(row))
        | HitTarget::Effect(EffectHit::ControlRow(row)) => {
            apply_op(app, PointerOp::SelectControlRow(row), outcome, redraw);
            if let Some(address) =
                find_control_view_for_tile(target, tile, frame).and_then(|c| c.address)
            {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
            } else {
                apply_op(app, PointerOp::ResetFocusedControl, outcome, redraw);
            }
            true
        }
        HitTarget::Mixer(MixerHit::Fader(_) | MixerHit::Pan(_)) => {
            let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
            if let Some(address) = primary_param_for_hit_for_tile(target, tile, app, frame) {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
            }
            true
        }
        HitTarget::Mixer(MixerHit::DetailRow {
            rack,
            slot: MixerSlot::Send(send_idx),
        }) => {
            let _ = select_hit_entity(target, bounds, pos, mods, frame, app, outcome, redraw);
            if let Some((address, _)) =
                resolve_mixer_send_param_for_tile(rack, send_idx, tile, app, frame)
            {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
            }
            true
        }
        HitTarget::Macros(MacroHit::Dial(index)) => {
            apply_op(app, PointerOp::SelectMacro { index }, outcome, redraw);
            apply_op(
                app,
                PointerOp::ResetParam {
                    address: ParamRef::Macro { index },
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Rack(RackHit::PatchbayCable { cable_id }) => {
            apply_op(app, PointerOp::SelectRackCable(cable_id), outcome, redraw);
            if let Some(address) = primary_param_for_hit_for_tile(target, tile, app, frame) {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
            }
            true
        }
        HitTarget::Rack(RackHit::FilterHandle { module_id }) => {
            if let Some(inst) = find_rack_view_for_tile(frame, tile) {
                if let Some(rack_id) = inst.rack_ref.id() {
                    if let Some((zone, module)) = resolve_rack_module_id(
                        inst,
                        module_id,
                        ModuleKindTag::Filter,
                        ModuleParam::Cutoff,
                    ) {
                        apply_op(
                            app,
                            PointerOp::ResetParam {
                                address: ParamRef::Module {
                                    rack: rack_id,
                                    zone,
                                    module,
                                    param: ModuleParam::Cutoff,
                                },
                            },
                            outcome,
                            redraw,
                        );
                        apply_op(
                            app,
                            PointerOp::ResetParam {
                                address: ParamRef::Module {
                                    rack: rack_id,
                                    zone,
                                    module,
                                    param: ModuleParam::Resonance,
                                },
                            },
                            outcome,
                            redraw,
                        );
                        return true;
                    }
                }
            }
            false
        }
        HitTarget::Rack(RackHit::EnvPoint { .. }) => {
            if let Some(address) = primary_param_for_hit_for_tile(target, tile, app, frame) {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                return true;
            }
            false
        }
        HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
            if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                for param in [EffectParam::Cutoff, EffectParam::Resonance] {
                    apply_op(
                        app,
                        PointerOp::ResetParam {
                            address: ParamRef::Effect {
                                device: fx.id,
                                param,
                            },
                        },
                        outcome,
                        redraw,
                    );
                }
                return true;
            }
            false
        }
        HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)) => {
            if let Some(fx) = find_effect_view_for_tile(frame, tile) {
                for param in [EffectParam::MidFreq, EffectParam::Mid] {
                    apply_op(
                        app,
                        PointerOp::ResetParam {
                            address: ParamRef::Effect {
                                device: fx.id,
                                param,
                            },
                        },
                        outcome,
                        redraw,
                    );
                }
                return true;
            }
            false
        }
        HitTarget::Effect(
            EffectHit::EqBandHandle(_)
            | EffectHit::DynamicsThresholdHandle
            | EffectHit::DriveHandle,
        ) => {
            if let Some(address) = primary_param_for_hit(target, app, frame) {
                apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
                return true;
            }
            false
        }
        HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
            apply_op(
                app,
                PointerOp::ResetSampleToolbar { field_idx },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. }) => {
            apply_op(
                app,
                PointerOp::SetPlacementOffset {
                    placement_id,
                    offset_steps: 0,
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Rack(RackHit::ParamDial(address)) => {
            apply_op(app, PointerOp::ResetParam { address }, outcome, redraw);
            true
        }
        HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
            apply_op(
                app,
                PointerOp::ResetParam {
                    address: ParamRef::Node {
                        node: node_id,
                        param,
                    },
                },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) => {
            apply_op(
                app,
                PointerOp::DeletePatternNote { step, midi },
                outcome,
                redraw,
            );
            true
        }
        HitTarget::Overlay(OverlayHit::Row(row)) => {
            let can_reset = matches!(
                frame.overlay.as_ref(),
                Some(OverlayView::SongProperties(_) | OverlayView::Settings(_))
            );
            if can_reset {
                apply_op(app, PointerOp::ResetOverlayRow { row }, outcome, redraw);
                true
            } else {
                false
            }
        }
        HitTarget::Radial(RadialHit::Petal(index)) => {
            let is_sculpt = matches!(
                frame.overlay.as_ref(),
                Some(OverlayView::Radial(r))
                    if matches!(
                        r.petals.get(index).map(|p| &p.kind),
                        Some(RadialPetalKindView::Sculpt { .. })
                    )
            );
            if is_sculpt {
                apply_op(app, PointerOp::ResetRadialPetal { index }, outcome, redraw);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}
