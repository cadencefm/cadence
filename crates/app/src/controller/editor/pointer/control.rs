use super::*;

/// Control commands dispatched through [`App::apply`].
#[derive(Clone, Debug, PartialEq)]
pub enum ControlOp {
    StepDiscrete {
        address: ParamRef,
        delta: i8,
    },
    ClickControl {
        row: usize,
        delta: i8,
    },
    SelectControlRow(usize),
    OpenRow(usize),
    ResetRow(usize),
    OpenCurrent,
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
    pub(in crate::controller::editor) fn resolve(self, params: Parameters<'_>) -> Result<Reply> {
        Ok(match self {
            Self::StepDiscrete { address, delta } => {
                Reply::command(HandGesture::StepDiscrete { address, delta })
            }
            Self::ClickControl { row, delta } => {
                Reply::Control(row, super::super::RowAction::Click(delta))
            }
            Self::SelectControlRow(row) => Reply::command(Cursor::Control(row)),
            Self::OpenRow(row) => Reply::Control(row, super::super::RowAction::Open),
            Self::ResetRow(row) => Reply::Control(row, super::super::RowAction::Reset),
            Self::OpenCurrent => Reply::OpenCurrent,
            Self::ResetParam { address } => Reply::command(HandGesture::Reset(address)),
            Self::OpenParamValueInput { address } => Reply::OpenParameter(address),
            Self::BindControl { source, address } => {
                Reply::command(params.binding_action(source, address)?)
            }
        })
    }
}
