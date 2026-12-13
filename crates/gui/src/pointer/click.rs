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
pub(super) struct Click<'a> {
    pub(super) target: HitTarget,
    pub(super) bounds: Rect,
    pub(super) pos: [f32; 2],
    pub(super) tile: Option<TileId>,
    pub(super) mods: PointerMods,
    pub(super) is_double_click: bool,
    pub(super) frame: &'a FrameView,
}

pub(super) enum ClickStep {
    View(WorkspaceOp),
    Live(cadence_app::LiveOp),
    Studio(cadence_app::StudioCommand),
    Material(MaterialOp),
    Score(ScoreOp),
    Mixer(MixerOp),
    Chain(ChainOp),
    Control(ControlOp),
    Drag(DragOp),
    Lens(LensOp),
    Performance(PerformanceOp),
    Overlay(OverlayOp),
    Sheet(SheetOp),
    Ring(RingOp),
}

fn apply_click_step(
    step: ClickStep,
    frame: &FrameView,
    app: &mut App,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    match step {
        ClickStep::View(op) => {
            record_outcome(app.view(op), outcome, redraw);
        }
        ClickStep::Live(op) => {
            record_outcome(app.live(op), outcome, redraw);
        }
        ClickStep::Studio(cmd) => {
            record_outcome(app.studio(cmd), outcome, redraw);
        }
        ClickStep::Material(op) => {
            record_outcome(app.pointer_material(op), outcome, redraw);
        }
        ClickStep::Score(op) => {
            record_outcome(app.pointer_score(op), outcome, redraw);
        }
        ClickStep::Mixer(op) => {
            record_outcome(app.pointer_mixer(op), outcome, redraw);
        }
        ClickStep::Chain(op) => {
            record_outcome(app.pointer_chain(op), outcome, redraw);
        }
        ClickStep::Control(op) => {
            record_outcome(app.pointer_control(op), outcome, redraw);
        }
        ClickStep::Drag(op) => {
            record_outcome(app.pointer_drag(op), outcome, redraw);
        }
        ClickStep::Lens(op) => {
            record_outcome(app.pointer_lens(op), outcome, redraw);
        }
        ClickStep::Performance(op) => {
            record_outcome(app.pointer_performance(op), outcome, redraw);
        }
        ClickStep::Overlay(op) => {
            record_outcome(app.pointer_overlay(op), outcome, redraw);
        }
        ClickStep::Sheet(op) => act_on_sheet(frame, op, app, outcome, redraw),
        ClickStep::Ring(op) => act_on_ring(frame, op, app, outcome, redraw),
    }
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
        if self.cancel_stale_drag(app, frame, hits) {
            return self.idle_result(frame, true);
        }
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
                identity,
                bounds,
                origin,
                ..
            } => {
                // Fire click only when release stays over the pressed target (or within drag slop).
                let dist = (x - origin[0]).hypot(y - origin[1]);
                let release_hit = hits.hit_test(x, y).map(|e| e.target);
                let tile = resolve_tile_at(x, y, target, frame, hits);
                if !hits.overlay_matches(frame)
                    || !identity.matches(tile, target, frame, hits)
                    || (matches!(identity, PressIdentity::Overlay(_))
                        && release_hit != Some(target))
                {
                    self.last_click = None;
                    return self.idle_result(frame, true);
                }
                if release_hit == Some(target) || dist <= DRAG_START_SLOP_PX * frame.chrome.ui_scale
                {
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
                                record_outcome(
                                    app.pointer_overlay(OverlayOp::OpenRadial {
                                        target: rad_target,
                                        anchor_x: x,
                                        anchor_y: y,
                                    }),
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
                                act_on_ring(frame, RingOp::Close, app, &mut outcome, &mut redraw);
                                self.last_radial_request = None;
                            }
                        } else {
                            act_on_ring(frame, RingOp::Close, app, &mut outcome, &mut redraw);
                            self.last_radial_request = None;
                        }
                        redraw = true;
                    } else {
                        let is_double_click = self.consume_or_record_click(
                            now,
                            [x, y],
                            target,
                            identity,
                            frame.chrome.ui_scale,
                        );
                        let mut emit =
                            |step| apply_click_step(step, frame, app, &mut outcome, &mut redraw);
                        Click {
                            target,
                            bounds,
                            pos: [x, y],
                            tile,
                            mods,
                            is_double_click,
                            frame,
                        }
                        .plan(&mut emit);
                    }
                }
            }
            ActiveDrag::PatchCable(cable) => {
                redraw = true;
                if let Some(op) = cable.finish(frame, hits, [x, y]) {
                    record_outcome(app.pointer_lens(op), &mut outcome, &mut redraw);
                }
            }
            ActiveDrag::Score(
                _,
                ScoreDrag::Placement {
                    lane_id,
                    placement_id,
                    resize: false,
                    duplicate_on_drop: true,
                    origin_step,
                    last_sent,
                    ..
                },
            ) => {
                redraw = true;
                if last_sent != origin_step {
                    record_outcome(
                        app.pointer_score(ScoreOp::DuplicateArrangePlacement {
                            lane_id,
                            placement_id,
                            new_start_step: last_sent,
                        }),
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::Material(
                _,
                MaterialDrag::Note {
                    source,
                    cur_step,
                    cur_midi,
                    origin_step,
                    origin_midi,
                    duplicate_on_drop: true,
                    ..
                },
            ) => {
                redraw = true;
                if (cur_step, cur_midi) != (origin_step, origin_midi) {
                    record_outcome(
                        app.pointer_material(MaterialOp::DuplicatePatternNote {
                            from: source,
                            to_step: cur_step,
                            to_midi: cur_midi,
                        }),
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::Material(
                _,
                MaterialDrag::MultiNote {
                    applied_delta: (ds, dm),
                    duplicate_on_drop: true,
                    ..
                },
            ) => {
                redraw = true;
                if (ds, dm) != (0, 0) {
                    record_outcome(
                        app.pointer_material(MaterialOp::DuplicatePatternMultiNotes {
                            delta_step: ds,
                            delta_midi: dm,
                        }),
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::Score(
                _,
                ScoreDrag::MultiPlacement {
                    items,
                    last_delta: (dl, ds),
                    duplicate_on_drop: true,
                    ..
                },
            ) => {
                redraw = true;
                if (dl, ds) != (0, 0) {
                    record_outcome(
                        app.pointer_score(ScoreOp::DuplicateArrangePlacementsGroup {
                            items,
                            delta_lane: dl,
                            delta_steps: ds,
                        }),
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::Workspace(WorkspaceDrag::TileHeaderDock { src, .. }) => {
                redraw = true;
                if let Some((dst, _, zone)) =
                    super::drag::resolve_tile_drop_target(src, [x, y], hits)
                {
                    record_outcome(
                        app.view(WorkspaceOp::DockTile { src, dst, zone }),
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            ActiveDrag::Workspace(WorkspaceDrag::BindControl { source, .. }) => {
                redraw = true;
                if let Some((address, _, _)) = binding::drop_target(source, [x, y], frame, hits) {
                    record_outcome(
                        app.pointer_control(ControlOp::BindControl { source, address }),
                        &mut outcome,
                        &mut redraw,
                    );
                }
            }
            other => {
                if other.uses_undo_drag_session() {
                    app.end_drag();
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
        // Re-anchoring transfers selection only after the previous ring
        // releases its claim on input to the underlying lens.
        if radial(frame).is_some() {
            act_on_ring(frame, RingOp::Close, app, outcome, redraw);
        }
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
                    record_outcome(app.view(WorkspaceOp::FocusTile(tile)), outcome, redraw);
                }
            }
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_) => {}
            _ => {
                if let Some(tile) = resolve_tile_at(x, y, effective_target, frame, hits) {
                    if tile != frame.focused {
                        record_outcome(app.view(WorkspaceOp::FocusTile(tile)), outcome, redraw);
                    }
                }
            }
        }
        let mut emit = |step| apply_click_step(step, frame, app, outcome, redraw);
        Click {
            target: effective_target,
            bounds: effective_bounds,
            pos: [x, y],
            tile: resolve_tile_at(x, y, effective_target, frame, hits),
            mods: PointerMods::default(),
            is_double_click: false,
            frame,
        }
        .select_for_radial(&mut emit);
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
        if !hits.overlay_matches(frame) {
            return self.idle_result(frame, true);
        }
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
                act_on_ring(
                    frame,
                    RingOp::Bind { index },
                    app,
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
            act_on_ring(frame, RingOp::Back, app, &mut outcome, &mut redraw);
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
                if hits.overlay_matches(frame) {
                    act_on_sheet(frame, SheetOp::Dismiss, app, &mut outcome, &mut redraw);
                }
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
                    act_on_ring(frame, RingOp::Close, app, &mut outcome, &mut redraw);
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
                act_on_ring(frame, RingOp::Close, app, &mut outcome, &mut redraw);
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
                act_on_ring(frame, RingOp::Close, app, &mut outcome, &mut redraw);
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

        self.right_ray = RadialRayGesture::begin(
            app,
            &mut outcome,
            rad_target,
            RayTrigger::RightButton,
            [x, y],
        );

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
            if hits.overlay_matches(frame) {
                act_on_sheet(frame, SheetOp::Dismiss, app, outcome, redraw);
            }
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
        record_outcome(
            app.pointer_overlay(OverlayOp::OpenRadial {
                target: rad_target,
                anchor_x: x,
                anchor_y: y,
            }),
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

    /// Open the bound menu at the pointer and retain its trigger through release.
    pub fn begin_key_pie(
        &mut self,
        pie: cadence_app::PieBinding,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
        fallback_pos: [f32; 2],
    ) -> PointerResult {
        self.cancel_active_drag(app);
        let [x, y] = self.cursor_pos.unwrap_or(fallback_pos);
        let mut outcome = Outcome::default();
        let mut redraw = true;
        let mut radial_req = None;

        let cross_deck_suppressed = frame.interaction.hover_suppressed;
        let target = if let Some(leader) = pie.leader() {
            RadialTarget::Leader(leader)
        } else if let Some(entry) = self
            .cursor_pos
            .and_then(|[cx, cy]| hits.hit_test(cx, cy).copied())
            .filter(|e| !matches!(e.target, HitTarget::Overlay(_) | HitTarget::Radial(_)))
            .filter(|_| !cross_deck_suppressed)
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
            let rad_target = radial_target_for_hit(entry.target, entry.bounds, [x, y], tile, frame)
                .unwrap_or(frame.interaction.focus);
            let req = RadialRequest {
                target: entry.target,
                anchor_x: x,
                anchor_y: y,
            };
            self.last_radial_request = Some(req);
            radial_req = Some(req);
            rad_target
        } else {
            frame.interaction.focus
        };
        self.right_ray = RadialRayGesture::begin(
            app,
            &mut outcome,
            target,
            RayTrigger::PieKey(pie.key()),
            [x, y],
        );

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
            Some(RadialRayGesture { current, .. }) => current,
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

        if let Some(ray) = &mut self.right_ray {
            if !ray.matches(frame) || !hits.overlay_matches(frame) {
                self.right_ray = None;
                return self.idle_result(frame, true);
            }
            let RadialRayGesture {
                center,
                aimed_petal,
                mut left_center,
                ..
            } = *ray;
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
                    Some(idx) => act_on_ring(
                        frame,
                        RingOp::Hover { index: idx },
                        app,
                        &mut outcome,
                        &mut redraw,
                    ),
                    None => act_on_ring(frame, RingOp::ClearHover, app, &mut outcome, &mut redraw),
                }
            }

            ray.current = [x, y];
            ray.aimed_petal = hit_petal;
            ray.left_center = left_center;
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
        let Some(ray) = self.right_ray.take().filter(|ray| ray.matches(frame)) else {
            return self.idle_result(frame, hover_changed);
        };
        let RadialRayGesture {
            center,
            aimed_petal,
            left_center,
            ..
        } = ray;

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
                act_on_ring(frame, RingOp::Back, app, &mut outcome, &mut redraw);
            } else if !can_go_back && left_center {
                act_on_ring(frame, RingOp::Close, app, &mut outcome, &mut redraw);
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
                    act_on_ring(
                        frame,
                        RingOp::Hover { index: idx },
                        app,
                        &mut outcome,
                        &mut redraw,
                    );
                } else {
                    // Release on an Action fires & closes; release on a SubRing transitions into it & keeps pie open.
                    act_on_ring(
                        frame,
                        RingOp::Activate { index: idx },
                        app,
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

    fn consume_or_record_click(
        &mut self,
        now: Instant,
        pos: [f32; 2],
        target: HitTarget,
        identity: PressIdentity,
        scale: f32,
    ) -> bool {
        if matches!(target, HitTarget::Rack(hit) if hit.voice_toggle().is_some()) {
            self.last_click = None;
            return false;
        }
        if self.last_click.take().is_some_and(|prev| {
            prev.target == target
                && prev.identity.same_target(&identity, target)
                && prev.nearby(now, pos, scale)
        }) {
            return true;
        }
        self.last_click = Some(RecentClick {
            time: now,
            pos,
            target,
            identity,
        });
        false
    }
}

impl Click<'_> {
    pub(super) fn plan(self, emit: &mut impl FnMut(ClickStep)) {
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
            if self.activate(emit) {
                return;
            }
        } else if mods.alt {
            if self.reset(emit) {
                return;
            }
        } else if mods.shift && self.extend_selection(emit) {
            return;
        }
        if let HitTarget::Devices(DevicesHit::Row(row)) = target {
            if !is_double_click {
                emit(ClickStep::Performance(PerformanceOp::SelectDevicesRow {
                    row,
                    activate: true,
                }));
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
                if ctrl.is_chain_item || (!is_knob && !ctrl.disabled) {
                    const DECREMENT_FRACTION: f32 = 0.35;
                    let delta = if pos[0] < bounds.x + bounds.w * DECREMENT_FRACTION {
                        -1
                    } else {
                        1
                    };
                    emit(ClickStep::Control(ControlOp::ClickControl { row, delta }));
                    return;
                }
            }
        }

        if self.select(emit) {
            return;
        }

        match target {
            HitTarget::Chrome(h) => self.chrome(h, emit),
            HitTarget::Arrange(h) => self.arrange(h, emit),
            HitTarget::Pattern(h) => self.pattern(h, emit),
            HitTarget::Rack(h) => self.rack(h, emit),
            HitTarget::Effect(EffectHit::BypassToggle) => {
                emit(ClickStep::Chain(ChainOp::ToggleFocusedEffectBypass));
            }
            HitTarget::Mixer(MixerHit::Mute(rack)) => {
                emit(ClickStep::Mixer(MixerOp::ToggleRackMute(rack)));
            }
            HitTarget::Mixer(MixerHit::Solo(rack)) => {
                emit(ClickStep::Mixer(MixerOp::ToggleRackSolo(rack)));
            }
            HitTarget::Sample(h) => self.sample(h, emit),
            HitTarget::Bank(h) => match h {
                BankHit::SectionPill(index) => {
                    emit(ClickStep::Performance(PerformanceOp::LaunchBankSection {
                        index,
                    }));
                }
                BankHit::LaunchSlot { lane_idx, slot_idx } => {
                    emit(ClickStep::Performance(PerformanceOp::LaunchBankSlot {
                        lane_idx,
                        slot_idx,
                    }));
                }
                BankHit::EmptyCreate { material } => {
                    if material {
                        emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                            target: RadialTarget::NewMaterial { tile: None },
                            anchor_x: pos[0],
                            anchor_y: pos[1],
                        }));
                    } else {
                        emit(ClickStep::Score(ScoreOp::QuickAddLane));
                    }
                }
                _ => {}
            },
            HitTarget::Graph(GraphHit::ModeToggle(mode)) => {
                if let Some(source) = tile.and_then(|id| frame.lens_source(id)) {
                    emit(ClickStep::Lens(source.graph(GraphOp::SetGraphMode(mode))));
                }
            }
            HitTarget::Macros(MacroHit::AssignHandle(index)) => {
                emit(ClickStep::Performance(PerformanceOp::BeginMacroAssignment(
                    index,
                )));
            }
            HitTarget::Macros(MacroHit::ScrollStrip { target_first }) => {
                emit(ClickStep::Performance(PerformanceOp::SetMacroStripScroll(
                    target_first,
                )));
            }
            HitTarget::Devices(DevicesHit::Tab(tab)) => {
                emit(ClickStep::Performance(PerformanceOp::SelectDevicesTab(tab)));
            }
            HitTarget::Take(TakeHit::SaveAs) => {
                emit(ClickStep::Performance(PerformanceOp::OpenTakeSave));
            }
            HitTarget::Take(TakeHit::ArmToggle) => {
                emit(ClickStep::Performance(PerformanceOp::ToggleTakeArmed));
            }
            HitTarget::Orbit(h) => match h {
                OrbitHit::PartPill {
                    lane_id,
                    placement_id,
                    start_step,
                } => {
                    emit(ClickStep::Score(ScoreOp::SelectOrbitPlacement {
                        lane_id,
                        placement_id,
                        start_step,
                        open: false,
                    }));
                }
                OrbitHit::PhaseHandle { .. } => {}
            },
            HitTarget::Overlay(h) => {
                let action = match h {
                    OverlayHit::Backdrop => SheetOp::Dismiss,
                    OverlayHit::Tab(tab) => SheetOp::SelectTab(tab),
                    OverlayHit::Row(row) if is_double_click => SheetOp::ActivateRow(row),
                    OverlayHit::Row(row) => SheetOp::ClickRow(row),
                    OverlayHit::FieldRow(field_index) => SheetOp::SelectField(field_index),
                    OverlayHit::JamKey(key) => {
                        emit(ClickStep::Performance(PerformanceOp::JamKey(key)));
                        return;
                    }
                    OverlayHit::LaunchPart(slot) => {
                        emit(ClickStep::Performance(PerformanceOp::LaunchPart(slot)));
                        return;
                    }
                    OverlayHit::BrowserAction(action) => SheetOp::BrowserAction(action),
                    OverlayHit::ActionButton(index) => SheetOp::ActivateButton(index),
                    OverlayHit::Search => SheetOp::FocusSearch,
                    OverlayHit::Card => return,
                };
                emit(ClickStep::Sheet(action));
            }
            HitTarget::Radial(h) => match h {
                RadialHit::Backdrop | RadialHit::CenterCancel => {
                    emit(ClickStep::Ring(RingOp::Close));
                }
                RadialHit::CenterBack => {
                    emit(ClickStep::Ring(RingOp::Back));
                }
                RadialHit::Crown => {
                    if matches!(
                        frame.overlay.as_ref(),
                        Some(OverlayView::Radial(r)) if r.can_go_back && r.value_input_text.is_none()
                    ) {
                        emit(ClickStep::Ring(RingOp::Back));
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
                            emit(ClickStep::Ring(RingOp::Activate { index }));
                        } else {
                            emit(ClickStep::Ring(RingOp::Hover { index }));
                        }
                    } else {
                        emit(ClickStep::Ring(RingOp::Activate { index }));
                    }
                }
            },
            _ => {}
        }
    }
}
pub(super) fn act_on_ring(
    frame: &FrameView,
    action: RingOp,
    app: &mut App,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    act_on_sheet(frame, SheetOp::Ring(action), app, outcome, redraw);
}

fn act_on_sheet(
    frame: &FrameView,
    action: SheetOp,
    app: &mut App,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    if let Some(stamp) = &frame.overlay_stamp {
        record_outcome(app.pointer_overlay(stamp.respond(action)), outcome, redraw);
    }
}
