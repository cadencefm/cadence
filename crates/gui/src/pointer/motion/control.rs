use super::*;

#[derive(Clone, Debug)]
pub(in crate::pointer) enum ControlDrag {
    /// Continuous 1D parameter drag (`SetRackFader`, `SetRackPan`, `SetMacroValue`, `SetParamNormalized`).
    Param1D {
        kind: Param1DKind,
        axis: DragAxis,
        span_px: f32,
        last_pos: [f32; 2],
        norm: f32,
    },
    /// Continuous 2D parameter pair drag (`SetParamPairNormalized`).
    Param2D {
        addr_x: ParamRef,
        addr_y: ParamRef,
        span_x_px: f32,
        span_y_px: f32,
        last_pos: [f32; 2],
        norm_x: f32,
        norm_y: f32,
    },
    /// Stepped discrete selector switch / Sample toolbar drag (`NudgeControlRow`, `NudgeSampleToolbar`).
    SteppedControl {
        kind: SteppedControlKind,
        last_pos: [f32; 2],
        accum_px: f32,
    },
}

pub(super) enum ControlStep {
    Drag(DragOp),
    Lens(LensOp),
}

impl ControlDrag {
    pub(super) fn step(&mut self, motion: Motion, emit: &mut impl FnMut(ControlStep)) {
        let Motion {
            pos, frame, mods, ..
        } = motion;
        let scale = mods.precision_scale();
        match self {
            Self::Param1D {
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
                    Param1DKind::RadialPetal { ref stamp, index } => DragOp::ScrubRadialPetal {
                        stamp: stamp.clone(),
                        index,
                        norm: next,
                    },
                };
                emit(ControlStep::Drag(op));
            }
            Self::Param2D {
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
                if (next_x - *norm_x).abs() < VALUE_EPSILON
                    && (next_y - *norm_y).abs() < VALUE_EPSILON
                {
                    return;
                }
                *norm_x = next_x;
                *norm_y = next_y;
                emit(ControlStep::Drag(DragOp::SetParamPairNormalized {
                    a: (*addr_x, next_x),
                    b: (*addr_y, next_y),
                }));
            }
            Self::SteppedControl {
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
                        match kind {
                            SteppedControlKind::ControlRow(row) => {
                                emit(ControlStep::Drag(DragOp::NudgeControlRow {
                                    row: *row,
                                    delta: dir,
                                }));
                            }
                            SteppedControlKind::SampleToolbar { source, field_idx } => {
                                emit(ControlStep::Lens(source.clone().sample(
                                    SampleOp::NudgeSampleToolbar {
                                        field_idx: *field_idx,
                                        delta: dir,
                                    },
                                )));
                            }
                        }
                    }
                }
            }
        }
    }
}
