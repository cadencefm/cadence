use super::*;
use crate::decks::pattern::{pattern_step_width, PianoRollPitchLayout};
use cadence_app::view::{NoteGate, Velocity};
use std::ops::RangeInclusive;

/// The notes a hand picked up in a piano roll, and how the roll has scrolled under them since.
#[derive(Clone, Debug)]
pub(in crate::pointer) struct RollGrip {
    pub body: Rect,
    step_w: f32,
    row_h: f32,
    /// Where the notes were drawn when they were picked up.
    notes: Vec<Rect>,
    /// The first step and the top pitch on screen, when picked up and now.
    from: (usize, u8),
    now: (usize, u8),
    /// Rows scrolled to keep up with a hand past the top or bottom.
    reached: isize,
}

impl RollGrip {
    pub(in crate::pointer) fn new(
        body: Rect,
        view: &PatternDeckView,
        rows: &PianoRollPitchLayout,
        notes: Vec<Rect>,
    ) -> Self {
        let from = (view.page_start, rows.shown.top());
        Self {
            body,
            step_w: pattern_step_width(body, view),
            row_h: rows.row_h,
            notes,
            from,
            now: from,
            reached: 0,
        }
    }

    /// The pitch the hand holds at `y`, scrolling the roll when it is past the top or bottom. Rows
    /// count from where the roll would be without that, so coming back brings it back too.
    fn follow(
        &mut self,
        y: f32,
        pitches: RangeInclusive<u8>,
        view: &PatternDeckView,
        v_zoom: f32,
        out: &mut Output,
    ) -> Option<u8> {
        if !out.pitches_held() {
            // The lens was framed again during the drag, and starts over from there.
            self.reached = 0;
        }
        let scroll = out.pitch_scroll() - self.reached;
        let rows = PianoRollPitchLayout::from_view(self.body, view, v_zoom, scroll)?;
        let (midi, top) = rows.reach(y, pitches);
        let reached = match isize::from(rows.shown.top()) - isize::from(top) {
            0 => 0,
            moved => moved - rows.shown.overscroll,
        };
        if reached != self.reached {
            out.emit(DragOp::ScrollPatternPitches {
                rows: reached - self.reached,
            });
            out.redraw();
            self.reached = reached;
        }
        self.now = (view.page_start, top);
        Some(midi)
    }

    /// The picked-up notes, moved by whole steps and semitones. None is narrower than `min_w`.
    pub(in crate::pointer) fn ghosts(&self, steps: isize, semitones: i16, min_w: f32) -> Vec<Rect> {
        let steps = steps + self.from.0 as isize - self.now.0 as isize;
        let rows = i16::from(self.now.1) - i16::from(self.from.1) - semitones;
        let (dx, dy) = (steps as f32 * self.step_w, f32::from(rows) * self.row_h);
        self.notes
            .iter()
            .map(|note| {
                let w = note.w.max(min_w);
                Rect::new(note.x + dx + (note.w - w) * 0.5, note.y + dy, w, note.h)
            })
            .filter(|note| !note.intersect(self.body).is_empty())
            .collect()
    }
}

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
        duplicate_on_drop: bool,
        grip: RollGrip,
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
        origin_step: isize,
        origin_midi: u8,
        bounds_step: (usize, usize),
        bounds_midi: (u8, u8),
        period: usize,
        applied_delta: (isize, i16),
        duplicate_on_drop: bool,
        grip: RollGrip,
    },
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
    pub(super) fn step(&mut self, motion: Motion, out: &mut Output) {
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
                grip,
                ..
            } => {
                if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                    // A long gate or late onset can put the grab in a later cell.
                    let step = pattern_unclamped_step_at_x(grip.body, pos[0], pat);
                    let to_step = origin_step
                        .saturating_add_signed(step.saturating_sub(*grab_step))
                        .min(pat.period.saturating_sub(1));
                    let (v_zoom, _) = pattern_slot_zoom_scroll(frame, *tile);
                    let to_midi = grip
                        .follow(pos[1], 0..=127, pat, v_zoom, out)
                        .unwrap_or(*cur_midi);
                    if (to_step, to_midi) != (*cur_step, *cur_midi) {
                        if !*duplicate_on_drop {
                            out.emit(DragOp::MovePatternNote {
                                from: *source,
                                to_step,
                                to_midi,
                            });
                        }
                        // A blocked move keeps its origin, so dragging beyond an occupied
                        // step never transfers the stationary voice to the next cell.
                        if *duplicate_on_drop || out.changed() {
                            if !*duplicate_on_drop {
                                *source = PatternNoteSource::Dragged {
                                    step: to_step,
                                    midi: to_midi,
                                };
                            }
                            *cur_step = to_step;
                            *cur_midi = to_midi;
                            out.redraw();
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
                out.emit(DragOp::SetPatternNoteGate {
                    step: *step,
                    voice: *voice,
                    gate: next,
                });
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
                out.emit(DragOp::SetPatternNoteVelocity {
                    step: *step,
                    voice: *voice,
                    velocity: next,
                });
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
                    out.emit(DragOp::PaintPatternNote {
                        step: *step,
                        midi: *midi,
                        gate,
                    });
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
                        out.emit(MaterialOp::SelectPatternStep { step });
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
                out.emit(DragOp::SetValuePoint {
                    index: *index,
                    value: quantized,
                });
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
                            out.emit(DragOp::SetValuePoint { index: step, value });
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
                grip,
                ..
            } => {
                if let Some(pat) = find_pattern_view_for_tile(frame, *tile) {
                    let raw_step = pattern_unclamped_step_at_x(grip.body, pos[0], pat);
                    let cur_eff_midi =
                        (i16::from(*origin_midi) + applied_delta.1).clamp(0, 127) as u8;
                    let (v_zoom, _) = pattern_slot_zoom_scroll(frame, *tile);
                    // The whole group stays within the pitches there are.
                    let pitches = origin_midi.saturating_sub(*min_m)
                        ..=origin_midi.saturating_add(127_u8.saturating_sub(*max_m));
                    let to_midi = grip
                        .follow(pos[1], pitches, pat, v_zoom, out)
                        .unwrap_or(cur_eff_midi);
                    let raw_ds = raw_step.saturating_sub(*origin_step);
                    let min_ds = -(*min_s as isize);
                    let max_ds = (*period).saturating_sub(1) as isize - *max_s as isize;
                    let target_ds = raw_ds.clamp(min_ds, max_ds.max(min_ds));

                    let target_dm = i16::from(to_midi) - i16::from(*origin_midi);

                    if (target_ds, target_dm) != *applied_delta {
                        let inc_ds = target_ds - applied_delta.0;
                        let inc_dm = target_dm - applied_delta.1;
                        if !*duplicate_on_drop {
                            out.emit(DragOp::MovePatternMultiNotes {
                                delta_step: inc_ds,
                                delta_midi: inc_dm,
                            });
                        }
                        if *duplicate_on_drop || out.changed() {
                            *applied_delta = (target_ds, target_dm);
                            out.redraw();
                        }
                    }
                }
            }
        }
    }
}
