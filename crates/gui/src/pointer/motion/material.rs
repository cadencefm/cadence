use super::*;
use cadence_app::view::{NoteGate, Velocity};

#[derive(Clone, Debug)]
pub(in crate::pointer) enum MaterialDrag {
    /// Pattern piano-roll note 2D move or `Alt+Drag` duplicate.
    Note {
        tile: Option<TileId>,
        source: PatternNoteSource,
        grab_step: isize,
        cur_step: usize,
        cur_midi: u8,
        origin_step: usize,
        origin_midi: u8,
        step_w: f32,
        row_h: f32,
        duplicate_on_drop: bool,
        body_bounds: Rect,
    },
    /// Pattern note gate drag (`NoteResizeRight`).
    NoteGate {
        step: usize,
        voice: usize,
        px_per_step: f32,
        last_pos: [f32; 2],
        raw_gate: f32,
        last_emitted_gate: f32,
    },
    /// Pattern velocity stem vertical drag (`VelocityStem`).
    Velocity {
        step: usize,
        voice: usize,
        span_px: f32,
        last_pos: [f32; 2],
        velocity: f32,
    },
    /// Pattern piano-roll free polyphonic click-drag-to-paint note & duration sweep.
    PaintNote {
        step: usize,
        midi: u8,
        origin_x: f32,
        step_w: f32,
        last_gate: f32,
    },
    /// Pattern step ruler scrub.
    RulerScrub {
        tile: Option<TileId>,
        bounds: Rect,
        last_step: Option<usize>,
    },
    /// Pattern single breakpoint vertical drag (`ValuePoint`).
    ValuePoint {
        index: usize,
        unit: ValueUnit,
        range: (f32, f32),
        span_px: f32,
        last_pos: [f32; 2],
        value: f32,
    },
    /// Pattern freehand value curve paint (`ValueCanvas`).
    ValueCanvas {
        tile: Option<TileId>,
        bounds: Rect,
        last_painted: Option<(usize, u32)>,
    },
    /// Multi-selected Pattern `Notes` group 2D move or `Alt + Left-Drag` duplicate.
    MultiNote {
        tile: Option<TileId>,
        selected_notes: Vec<(usize, u8)>,
        origin_step: isize,
        origin_midi: u8,
        bounds_step: (usize, usize),
        bounds_midi: (u8, u8),
        period: usize,
        applied_delta: (isize, i16),
        step_w: f32,
        row_h: f32,
        duplicate_on_drop: bool,
        body_bounds: Rect,
    },
}

pub(super) enum MaterialStep {
    Drag(DragOp),
    Material(MaterialOp),
    Redraw,
}

impl MaterialDrag {
    pub(in crate::pointer) fn edits_document(&self) -> bool {
        match self {
            Self::Note {
                duplicate_on_drop, ..
            }
            | Self::MultiNote {
                duplicate_on_drop, ..
            } => !duplicate_on_drop,
            Self::RulerScrub { .. } => false,
            Self::Velocity { .. }
            | Self::NoteGate { .. }
            | Self::PaintNote { .. }
            | Self::ValueCanvas { .. }
            | Self::ValuePoint { .. } => true,
        }
    }
    pub(super) fn step(&mut self, motion: Motion, emit: &mut impl FnMut(MaterialStep) -> bool) {
        let Motion {
            pos, frame, mods, ..
        } = motion;
        let scale = mods.precision_scale();
        match self {
            Self::Note {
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
                    let to_midi =
                        pattern_midi_at_y(*body_bounds, pos[1], pat, v_zoom, pitch_scroll)
                            .unwrap_or(*cur_midi);
                    if (to_step, to_midi) != (*cur_step, *cur_midi) {
                        let changed = if !*duplicate_on_drop {
                            emit(MaterialStep::Drag(DragOp::MovePatternNote {
                                from: *source,
                                to_step,
                                to_midi,
                            }))
                        } else {
                            true
                        };
                        // A blocked move keeps its origin, so dragging beyond an occupied
                        // step never transfers the stationary voice to the next cell.
                        if changed {
                            if !*duplicate_on_drop {
                                *source = PatternNoteSource::Dragged {
                                    step: to_step,
                                    midi: to_midi,
                                };
                            }
                            *cur_step = to_step;
                            *cur_midi = to_midi;
                            emit(MaterialStep::Redraw);
                        }
                    }
                }
            }
            Self::NoteGate {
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
                emit(MaterialStep::Drag(DragOp::SetPatternNoteGate {
                    step: *step,
                    voice: *voice,
                    gate: next,
                }));
            }
            Self::Velocity {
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
                let next =
                    Velocity::clamped(*velocity + (dy * scale) / (*span_px).max(1.0)).as_f32();
                if (next - *velocity).abs() < MOTION_EPSILON {
                    return;
                }
                *velocity = next;
                emit(MaterialStep::Drag(DragOp::SetPatternNoteVelocity {
                    step: *step,
                    voice: *voice,
                    velocity: next,
                }));
            }
            Self::PaintNote {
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
                    emit(MaterialStep::Drag(DragOp::PaintPatternNote {
                        step: *step,
                        midi: *midi,
                        gate,
                    }));
                }
            }
            Self::RulerScrub {
                tile,
                bounds,
                last_step,
            } => {
                if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                    let step = pattern_step_at_x(*bounds, pos[0], pat);
                    if *last_step != Some(step) {
                        *last_step = Some(step);
                        emit(MaterialStep::Material(MaterialOp::SelectPatternStep {
                            step,
                        }));
                    }
                }
            }
            Self::ValuePoint {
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
                emit(MaterialStep::Drag(DragOp::SetValuePoint {
                    index: *index,
                    value: quantized,
                }));
            }
            Self::ValueCanvas {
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
                            emit(MaterialStep::Drag(DragOp::SetValuePoint {
                                index: step,
                                value,
                            }));
                        }
                    }
                }
            }
            Self::MultiNote {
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
                    let cur_eff_midi =
                        (i16::from(*origin_midi) + applied_delta.1).clamp(0, 127) as u8;
                    let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, *tile);
                    let to_midi =
                        pattern_midi_at_y(*body_bounds, pos[1], pat, v_zoom, pitch_scroll)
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
                        let changed = if !*duplicate_on_drop {
                            emit(MaterialStep::Drag(DragOp::MovePatternMultiNotes {
                                delta_step: inc_ds,
                                delta_midi: inc_dm,
                            }))
                        } else {
                            true
                        };
                        if changed {
                            *applied_delta = (target_ds, target_dm);
                            emit(MaterialStep::Redraw);
                        }
                    }
                }
            }
        }
    }
}
