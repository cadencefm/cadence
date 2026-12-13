use super::*;
use crate::pointer::marquee::resolve_arrange_row_at_y;

#[derive(Clone, Debug)]
pub(in crate::pointer) enum ScoreDrag {
    /// Arrange timeline playhead ruler scrub.
    RulerScrub {
        tile: TileId,
        bounds: Rect,
        last_step: Option<u32>,
    },
    /// Arrange placement horizontal move, `Alt+Drag` duplicate, or right-edge resize.
    Placement {
        tile: TileId,
        lane_id: u64,
        placement_id: u64,
        resize: bool,
        duplicate_on_drop: bool,
        origin_step: u32,
        px_per_step: f32,
        last_pos: [f32; 2],
        accum_steps: f64,
        last_sent: u32,
    },
    /// Multi-selected Arrange placements group 2D move or `Alt + Left-Drag` duplicate.
    MultiPlacement {
        tile: TileId,
        items: Vec<(u64, usize, u32)>,
        origin_row_idx: usize,
        origin_primary_lane_idx: usize,
        origin_row_y: Option<f32>,
        cur_row_y: Option<f32>,
        px_per_step: f32,
        last_pos: [f32; 2],
        accum_steps: f64,
        last_delta: (isize, i64),
        duplicate_on_drop: bool,
    },
    /// `Conductor Orbit` circular angular `offset_steps` phase rotation drag.
    OrbitPhase {
        placement_id: u64,
        cycle_steps: u32,
        center: [f32; 2],
        last_sent: Option<i32>,
    },
}

pub(super) enum ScoreStep {
    Drag(DragOp),
    Score(ScoreOp),
    Redraw,
}

impl ScoreDrag {
    pub(in crate::pointer) fn edits_document(&self) -> bool {
        match self {
            Self::Placement {
                duplicate_on_drop, ..
            }
            | Self::MultiPlacement {
                duplicate_on_drop, ..
            } => !duplicate_on_drop,
            Self::RulerScrub { .. } => false,
            Self::OrbitPhase { .. } => true,
        }
    }
    pub(super) fn step(&mut self, motion: Motion, emit: &mut impl FnMut(ScoreStep)) {
        let Motion {
            pos,
            frame,
            mods,
            hits,
            ..
        } = motion;
        let scale = mods.precision_scale();
        match self {
            Self::RulerScrub {
                tile,
                bounds,
                last_step,
            } => {
                if let Some(arrange) = find_arrange_view_for_tile(frame, Some(*tile)) {
                    let step = arrange_step_at_x(*bounds, pos[0], arrange);
                    if *last_step != Some(step) {
                        *last_step = Some(step);
                        emit(ScoreStep::Score(ScoreOp::SeekArrangeStep { step }));
                    }
                }
            }
            Self::Placement {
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
                *accum_steps += f64::from(dx * scale / *px_per_step);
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
                        emit(ScoreStep::Redraw);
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
                    emit(ScoreStep::Drag(op));
                }
            }
            Self::MultiPlacement {
                tile,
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
                *accum_steps += f64::from(dx * scale / *px_per_step);
                let next_ds = if *duplicate_on_drop {
                    let ts = frame
                        .interaction
                        .bar_map
                        .bar_at_step(
                            find_arrange_view_for_tile(frame, Some(*tile))
                                .map_or(0, |a| u64::from(a.cursor_step)),
                        )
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
                let cur_row =
                    resolve_arrange_row_at_y(pos[1], *tile, frame, hits).unwrap_or(*origin_row_idx);
                let next_row_y = find_arrange_view_for_tile(frame, Some(*tile))
                    .and_then(|arr| arr.lanes.get(cur_row))
                    .and_then(|r| {
                        score_bounds(hits, *tile, ArrangeHit::LaneTimelineRow { lane_id: r.id })
                    })
                    .map(|bounds| bounds.y);
                let next_dl = if cur_row == *origin_row_idx {
                    0
                } else {
                    find_arrange_view_for_tile(frame, Some(*tile))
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
                        emit(ScoreStep::Redraw);
                    } else if delta_changed {
                        emit(ScoreStep::Drag(DragOp::MoveArrangePlacementsGroup {
                            items: items.clone(),
                            delta_lane: next_dl,
                            delta_steps: next_ds,
                        }));
                    }
                }
            }
            Self::OrbitPhase {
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
                    emit(ScoreStep::Drag(DragOp::SetPlacementOffset {
                        placement_id: *placement_id,
                        offset_steps,
                    }));
                }
            }
        }
    }
}
