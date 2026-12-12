use super::*;

/// Control commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum ControlOp {
    StepDiscrete {
        address: ParamRef,
        delta: i8,
    },
    ClickControl {
        row: usize,
        delta: i8,
        wrap: Option<ParamRef>,
    },
    SelectControlRow(usize),
    OpenFocusedControl,
    ResetFocusedControl,
    ResetParam {
        address: ParamRef,
    },
    OpenParamValueInput {
        address: ParamRef,
    },
    BindControl {
        source: BindingSource,
        address: ParamRef,
    },
}

impl ControlOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::StepDiscrete { address, delta } => {
                let cur = app
                    .read_param_normalized(address)
                    .context("Parameter missing")?;
                let next = app.param_native_nudge_normalized(address, cur, i32::from(delta), false);
                let norm = if (next - cur).abs() <= f32::EPSILON {
                    if delta > 0 {
                        0.0
                    } else {
                        1.0
                    }
                } else {
                    next
                };
                app.pointer_set_param_normalized(address, norm)
            }
            Self::ClickControl { row, delta, wrap } => {
                let baseline = wrap.and_then(|a| app.read_param_normalized(a).map(|v| (a, v)));
                let out = DragOp::NudgeControlRow { row, delta }.dispatch(app)?;
                if let Some((address, prev)) = baseline {
                    let at_limit = (delta > 0 && prev >= 0.999) || (delta < 0 && prev <= 0.001);
                    if at_limit && app.read_param_normalized(address) == Some(prev) {
                        return app.pointer_set_param_normalized(
                            address,
                            if delta > 0 { 0.0 } else { 1.0 },
                        );
                    }
                }
                Ok(out)
            }
            Self::SelectControlRow(row) => {
                app.set_control_cursor(row);
                Ok(Outcome::default())
            }
            Self::OpenFocusedControl => app.open_current(),
            Self::ResetFocusedControl => app.reset_focused_control(),
            Self::ResetParam { address } => app.reset_param_default(address),
            Self::OpenParamValueInput { address } => {
                app.begin_param_value_input(address, String::new())
            }
            Self::BindControl { source, address } => app.bind_control(source, address),
        }
    }
}
