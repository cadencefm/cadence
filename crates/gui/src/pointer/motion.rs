//! Continuous updates for the gesture captured on pointer press.
use super::drag::resolve_tile_drop_target;
use super::marquee::{resolve_arrange_row_at_y, step_marquee_drag};
use super::*;
use cadence_app::view::{NoteGate, Velocity};
#[allow(clippy::too_many_arguments)]
pub(super) fn step_active_drag(
    drag: &mut ActiveDrag,
    pos: [f32; 2],
    mods: PointerMods,
    app: &mut App,
    frame: &FrameView,
    hits: &HitMap,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    let scale = mods.precision_scale();
    match drag {
        ActiveDrag::SteppedControl {
            kind,
            last_pos,
            accum_px,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            *accum_px += (dx + dy) * scale;
            let step_px = STEPPED_CONTROL_PX_PER_STEP * frame.chrome.ui_scale;
            let steps = (*accum_px / step_px).trunc();
            if steps.abs() >= 1.0 {
                *accum_px -= steps * step_px;
                let dir: i8 = if steps > 0.0 { 1 } else { -1 };
                let count = (steps.abs() as usize).min(12);
                for _ in 0..count {
                    let op = match *kind {
                        SteppedControlKind::ControlRow(row) => {
                            DragOp::NudgeControlRow { row, delta: dir }
                        }
                        SteppedControlKind::SampleToolbar(field_idx) => {
                            DragOp::NudgeSampleToolbar {
                                field_idx,
                                delta: dir,
                            }
                        }
                    };
                    apply_op(app, op, outcome, redraw);
                }
            }
        }
        ActiveDrag::Param1D {
            kind,
            axis,
            span_px,
            last_pos,
            norm,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            let travel = match axis {
                DragAxis::Horizontal => dx,
                DragAxis::Vertical => dy,
                DragAxis::Dial => dy + dx * DIAL_HORIZ_WEIGHT,
            };
            if travel.abs() < MOTION_EPSILON {
                return;
            }
            let next = (*norm + (travel * scale) / (*span_px).max(1.0)).clamp(0.0, 1.0);
            if (next - *norm).abs() < VALUE_EPSILON {
                return;
            }
            *norm = next;
            let op = match *kind {
                Param1DKind::Fader(rack) => DragOp::SetRackFader { rack, norm: next },
                Param1DKind::Pan(rack) => DragOp::SetRackPan { rack, norm: next },
                Param1DKind::Macro(index) => DragOp::SetMacroValue { index, value: next },
                Param1DKind::Param(address) => DragOp::SetParamNormalized {
                    address,
                    norm: next,
                },
                Param1DKind::RadialPetal(index) => DragOp::ScrubRadialPetal { index, norm: next },
            };
            apply_op(app, op, outcome, redraw);
        }
        ActiveDrag::Param2D {
            addr_x,
            addr_y,
            span_x_px,
            span_y_px,
            last_pos,
            norm_x,
            norm_y,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dx.abs() < MOTION_EPSILON && dy.abs() < MOTION_EPSILON {
                return;
            }
            let next_x = (*norm_x + (dx * scale) / (*span_x_px).max(1.0)).clamp(0.0, 1.0);
            let next_y = (*norm_y + (dy * scale) / (*span_y_px).max(1.0)).clamp(0.0, 1.0);
            if (next_x - *norm_x).abs() < VALUE_EPSILON && (next_y - *norm_y).abs() < VALUE_EPSILON
            {
                return;
            }
            *norm_x = next_x;
            *norm_y = next_y;
            apply_op(
                app,
                DragOp::SetParamPairNormalized {
                    a: (*addr_x, next_x),
                    b: (*addr_y, next_y),
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::ArrangeRulerScrub { bounds, last_step } => {
            if let Some(arrange) = find_arrange_view(frame) {
                let step = arrange_step_at_x(*bounds, pos[0], arrange);
                if *last_step != Some(step) {
                    *last_step = Some(step);
                    apply_op(app, ScoreOp::SeekArrangeStep { step }, outcome, redraw);
                }
            }
        }
        ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize,
            duplicate_on_drop,
            px_per_step,
            last_pos,
            accum_steps,
            last_sent,
            ..
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < MOTION_EPSILON {
                return;
            }
            *accum_steps += f64::from(dx * scale / (*px_per_step).max(1.0));
            let next = if *resize {
                accum_steps.round().max(4.0) as u32
            } else if *duplicate_on_drop {
                // Snap Alt+Drag placement duplication cleanly to bar boundaries (or beats when
                // Shift is held) via `project.bar_map()` so duplicated clips match their bar readout.
                let raw = accum_steps.max(0.0);
                let bar_map = &frame.interaction.bar_map;
                let span = bar_map.bar_at_step(raw.round() as u64);
                let bar_start = span.start_step as f64;
                let bar_len = f64::from(span.length_steps.max(1));
                if mods.shift {
                    let sp_beat = span.meter.steps_per_beat().max(1) as f64;
                    let rel = (raw - bar_start).max(0.0);
                    let snapped = bar_start + (rel / sp_beat).round() * sp_beat;
                    snapped.round().max(0.0) as u32
                } else if raw >= bar_start + bar_len * 0.5 {
                    (span.start_step + u64::from(span.length_steps)) as u32
                } else {
                    span.start_step as u32
                }
            } else {
                accum_steps.round().max(0.0) as u32
            };
            if next != *last_sent {
                *last_sent = next;
                if *duplicate_on_drop && !*resize {
                    *redraw = true;
                    return;
                }
                let op = if *resize {
                    DragOp::ResizeArrangePlacement {
                        lane_id: *lane_id,
                        placement_id: *placement_id,
                        new_length_steps: next,
                    }
                } else {
                    DragOp::MoveArrangePlacement {
                        lane_id: *lane_id,
                        placement_id: *placement_id,
                        new_start_step: next,
                    }
                };
                apply_op(app, op, outcome, redraw);
            }
        }
        ActiveDrag::PatternNote {
            tile,
            source,
            grab_step,
            origin_step,
            cur_step,
            cur_midi,
            duplicate_on_drop,
            body_bounds,
            ..
        } => {
            if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                // A long gate or late onset can put the grab in a later cell.
                let step = pattern_unclamped_step_at_x(*body_bounds, pos[0], pat);
                let to_step = origin_step
                    .saturating_add_signed(step.saturating_sub(*grab_step))
                    .min(pat.period.saturating_sub(1));
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, *tile);
                let to_midi = pattern_midi_at_y(*body_bounds, pos[1], pat, v_zoom, pitch_scroll)
                    .unwrap_or(*cur_midi);
                if (to_step, to_midi) != (*cur_step, *cur_midi) {
                    if !*duplicate_on_drop {
                        apply_op(
                            app,
                            DragOp::MovePatternNote {
                                from: *source,
                                to_step,
                                to_midi,
                            },
                            outcome,
                            redraw,
                        );
                    }
                    // A blocked move keeps its origin, so dragging beyond an occupied
                    // step never transfers the stationary voice to the next cell.
                    if *duplicate_on_drop || outcome.changed {
                        if !*duplicate_on_drop {
                            *source = PatternNoteSource::Dragged {
                                step: to_step,
                                midi: to_midi,
                            };
                        }
                        *cur_step = to_step;
                        *cur_midi = to_midi;
                        *redraw = true;
                    }
                }
            }
        }
        ActiveDrag::PatternRulerScrub {
            tile,
            bounds,
            last_step,
        } => {
            if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                let step = pattern_step_at_x(*bounds, pos[0], pat);
                if *last_step != Some(step) {
                    *last_step = Some(step);
                    apply_op(app, MaterialOp::SelectPatternStep { step }, outcome, redraw);
                }
            }
        }
        ActiveDrag::PatternNoteGate {
            step,
            voice,
            px_per_step,
            last_pos,
            raw_gate,
            last_emitted_gate,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < MOTION_EPSILON {
                return;
            }
            *raw_gate = NoteGate::clamped(*raw_gate + (dx * scale) / *px_per_step).as_f32();
            let next = if mods.alt || mods.shift {
                *raw_gate
            } else {
                cadence_app::snap_note_gate(*raw_gate)
            };
            if (next - *last_emitted_gate).abs() < MOTION_EPSILON {
                return;
            }
            *last_emitted_gate = next;
            apply_op(
                app,
                DragOp::SetPatternNoteGate {
                    step: *step,
                    voice: *voice,
                    gate: next,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternVelocity {
            step,
            voice,
            span_px,
            last_pos,
            velocity,
        } => {
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dy.abs() < MOTION_EPSILON {
                return;
            }
            let next = Velocity::clamped(*velocity + (dy * scale) / (*span_px).max(1.0)).as_f32();
            if (next - *velocity).abs() < MOTION_EPSILON {
                return;
            }
            *velocity = next;
            apply_op(
                app,
                DragOp::SetPatternNoteVelocity {
                    step: *step,
                    voice: *voice,
                    velocity: next,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternValuePoint {
            index,
            unit,
            range,
            span_px,
            last_pos,
            value,
        } => {
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dy.abs() < MOTION_EPSILON {
                return;
            }
            let span_val = match unit {
                ValueUnit::Normalized => 1.0,
                ValueUnit::Degrees => (range.1 - range.0).max(1.0),
            };
            let delta = (dy * scale / (*span_px).max(1.0)) * span_val;
            let next = match unit {
                ValueUnit::Normalized => (*value + delta).clamp(0.0, 1.0),
                ValueUnit::Degrees => (*value + delta).clamp(range.0, range.1),
            };
            if (next - *value).abs() < VALUE_EPSILON {
                return;
            }
            *value = next;
            let quantized = match unit {
                ValueUnit::Normalized => next,
                ValueUnit::Degrees => next.round(),
            };
            apply_op(
                app,
                DragOp::SetValuePoint {
                    index: *index,
                    value: quantized,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternValueCanvas {
            tile,
            bounds,
            last_painted,
        } => {
            if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                if let PatternContentView::Values { unit, range, .. } = &pat.content {
                    let step = pattern_step_at_x(*bounds, pos[0], pat);
                    let value = pattern_value_at_y(*bounds, pos[1], *unit, *range);
                    let key = (step, value.to_bits());
                    if *last_painted != Some(key) {
                        *last_painted = Some(key);
                        apply_op(
                            app,
                            DragOp::SetValuePoint { index: step, value },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
        }
        ActiveDrag::SampleCursorScrub {
            source,
            bounds,
            full_range,
            last_frame,
        } => {
            if let Some(smp) = find_sample_view_for_tile(frame, Some(source.tile())) {
                let f = sample_frame_at_x(*bounds, pos[0], smp, *full_range);
                if *last_frame != Some(f) {
                    *last_frame = Some(f);
                    apply_op(
                        app,
                        source
                            .clone()
                            .sample(SampleOp::SetSampleCursor { frame: f }),
                        outcome,
                        redraw,
                    );
                }
            }
        }
        ActiveDrag::SampleMarker {
            kind,
            frames_per_px,
            total_frames,
            last_pos,
            accum_frame,
            last_sent,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < MOTION_EPSILON {
                return;
            }
            *accum_frame = (*accum_frame + f64::from(dx * scale) * *frames_per_px)
                .clamp(0.0, *total_frames as f64);
            let next = accum_frame.round() as usize;
            if next == *last_sent {
                return;
            }
            *last_sent = next;
            let op = match *kind {
                SampleMarkerKind::CropStart => DragOp::SetSampleCrop {
                    start: Some(next),
                    end: None,
                },
                SampleMarkerKind::CropEnd => DragOp::SetSampleCrop {
                    start: None,
                    end: Some(next),
                },
                SampleMarkerKind::LoopStart => DragOp::SetSampleLoop {
                    start: Some(next),
                    end: None,
                },
                SampleMarkerKind::LoopEnd => DragOp::SetSampleLoop {
                    start: None,
                    end: Some(next),
                },
                SampleMarkerKind::Slice(index) => DragOp::MoveSampleSlice { index, frame: next },
            };
            apply_op(app, op, outcome, redraw);
        }
        ActiveDrag::PatchCable {
            from_module,
            current_pos,
            snap_target,
            ..
        } => {
            *current_pos = pos;
            *snap_target = find_nearest_input_port(*from_module, pos, hits, frame.chrome.ui_scale);
            *redraw = true;
        }
        ActiveDrag::OrbitPhase {
            placement_id,
            cycle_steps,
            center,
            last_sent,
        } => {
            let dx = pos[0] - center[0];
            let dy = pos[1] - center[1];
            if dx.hypot(dy) < 4.0 {
                return;
            }
            let angle_norm = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2)
                .rem_euclid(std::f32::consts::TAU)
                / std::f32::consts::TAU;
            let cyc = (*cycle_steps).max(1) as i32;
            let raw = (angle_norm * cyc as f32).round() as i32;
            let mut offset_steps = raw.rem_euclid(cyc);
            if offset_steps > cyc / 2 {
                offset_steps -= cyc;
            }
            if *last_sent != Some(offset_steps) {
                *last_sent = Some(offset_steps);
                apply_op(
                    app,
                    DragOp::SetPlacementOffset {
                        placement_id: *placement_id,
                        offset_steps,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        ActiveDrag::MarqueeSelect {
            kind,
            canvas_bounds,
            origin,
            current,
            last_box,
        } => {
            *current = pos;
            *redraw = true;
            step_marquee_drag(
                *kind,
                *canvas_bounds,
                *origin,
                pos,
                last_box,
                app,
                frame,
                hits,
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternMultiNote {
            tile,
            origin_step,
            origin_midi,
            bounds_step: (min_s, max_s),
            bounds_midi: (min_m, max_m),
            period,
            applied_delta,
            duplicate_on_drop,
            body_bounds,
            ..
        } => {
            if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                let raw_step = pattern_unclamped_step_at_x(*body_bounds, pos[0], pat);
                let cur_eff_midi = (i16::from(*origin_midi) + applied_delta.1).clamp(0, 127) as u8;
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, *tile);
                let to_midi = pattern_midi_at_y(*body_bounds, pos[1], pat, v_zoom, pitch_scroll)
                    .unwrap_or(cur_eff_midi);
                let raw_ds = raw_step.saturating_sub(*origin_step);
                let min_ds = -(*min_s as isize);
                let max_ds = (*period).saturating_sub(1) as isize - *max_s as isize;
                let target_ds = raw_ds.clamp(min_ds, max_ds.max(min_ds));

                let raw_dm = i16::from(to_midi) - i16::from(*origin_midi);
                let min_dm = -i16::from(*min_m);
                let max_dm = 127_i16 - i16::from(*max_m);
                let target_dm = raw_dm.clamp(min_dm, max_dm.max(min_dm));

                if (target_ds, target_dm) != *applied_delta {
                    let inc_ds = target_ds - applied_delta.0;
                    let inc_dm = target_dm - applied_delta.1;
                    if !*duplicate_on_drop {
                        apply_op(
                            app,
                            DragOp::MovePatternMultiNotes {
                                delta_step: inc_ds,
                                delta_midi: inc_dm,
                            },
                            outcome,
                            redraw,
                        );
                    }
                    if *duplicate_on_drop || outcome.changed {
                        *applied_delta = (target_ds, target_dm);
                        *redraw = true;
                    }
                }
            }
        }
        ActiveDrag::ArrangeMultiPlacement {
            items,
            origin_row_idx,
            origin_primary_lane_idx,
            cur_row_y,
            px_per_step,
            last_pos,
            accum_steps,
            last_delta,
            duplicate_on_drop,
            ..
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            *accum_steps += f64::from(dx * scale / (*px_per_step).max(1.0));
            let next_ds = if *duplicate_on_drop {
                let ts = frame
                    .interaction
                    .bar_map
                    .bar_at_step(find_arrange_view(frame).map_or(0, |a| u64::from(a.cursor_step)))
                    .meter;
                let snap = if mods.shift {
                    ts.steps_per_beat().max(1) as f64
                } else {
                    ts.steps_per_bar().max(1) as f64
                };
                ((*accum_steps / snap).round() * snap) as i64
            } else {
                accum_steps.round() as i64
            };
            let cur_row = resolve_arrange_row_at_y(pos[1], frame, hits).unwrap_or(*origin_row_idx);
            let next_row_y = find_arrange_view(frame)
                .and_then(|arr| arr.lanes.get(cur_row))
                .and_then(|r| {
                    hits.find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
                        lane_id: r.id,
                    }))
                })
                .map(|e| e.bounds.y);
            let next_dl = if cur_row == *origin_row_idx {
                0
            } else {
                find_arrange_view(frame)
                    .and_then(|arr| arr.lanes.get(cur_row))
                    .and_then(|r| frame.interaction.lanes.iter().position(|&id| id == r.id))
                    .map_or(cur_row as isize - *origin_row_idx as isize, |target_idx| {
                        target_idx as isize - *origin_primary_lane_idx as isize
                    })
            };
            if (next_dl, next_ds) != *last_delta || next_row_y != *cur_row_y {
                let delta_changed = (next_dl, next_ds) != *last_delta;
                *last_delta = (next_dl, next_ds);
                *cur_row_y = next_row_y;
                if *duplicate_on_drop {
                    *redraw = true;
                } else if delta_changed {
                    apply_op(
                        app,
                        DragOp::MoveArrangePlacementsGroup {
                            items: items.clone(),
                            delta_lane: next_dl,
                            delta_steps: next_ds,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
        }
        ActiveDrag::PatternPaintNote {
            step,
            midi,
            origin_x,
            step_w,
            last_gate,
        } => {
            let raw_steps = ((pos[0] - *origin_x) / *step_w).max(0.0) + 1.0;
            let gate = if mods.shift {
                ((raw_steps * 20.0).round() / 20.0).clamp(0.25, NoteGate::MAX.as_f32())
            } else if raw_steps <= 1.15 {
                0.75
            } else {
                ((raw_steps * 2.0).round() * 0.5).clamp(0.5, NoteGate::MAX.as_f32())
            };
            if !last_gate.is_finite() || (gate - *last_gate).abs() >= 0.01 {
                *last_gate = gate;
                apply_op(
                    app,
                    DragOp::PaintPatternNote {
                        step: *step,
                        midi: *midi,
                        gate,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        ActiveDrag::SplitGutter {
            split_id,
            axis,
            split_bounds,
            last_ratio,
        } => {
            let raw = match axis {
                SplitAxis::Horizontal => {
                    if split_bounds.w > 1.0 {
                        (pos[0] - split_bounds.x) / split_bounds.w
                    } else {
                        0.5
                    }
                }
                SplitAxis::Vertical => {
                    if split_bounds.h > 1.0 {
                        (pos[1] - split_bounds.y) / split_bounds.h
                    } else {
                        0.5
                    }
                }
            };
            let clamped = cadence_app::layout::sanitize_ratio(raw);
            if !last_ratio.is_finite() || (clamped - *last_ratio).abs() >= 0.002 {
                *last_ratio = clamped;
                apply_op(
                    app,
                    WorkspaceOp::ResizeSplit {
                        split: *split_id,
                        ratio: clamped,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        ActiveDrag::TileHeaderDock {
            src,
            current_pos,
            drop_target,
        } => {
            *current_pos = pos;
            let next = resolve_tile_drop_target(*src, pos, hits);
            if *drop_target != next {
                *drop_target = next;
                *redraw = true;
            }
        }
        ActiveDrag::BindControl {
            source,
            current,
            drop_target,
            ..
        } => {
            *current = pos;
            *drop_target = binding::drop_target(*source, pos, frame, hits);
            *redraw = true;
        }
        ActiveDrag::Pending { .. } => {}
    }
}
