use super::*;

/// Control commands dispatched through [`App::pointer_control`].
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

/// Parameter control clicks can only edit/reset/bind parameters, select a control row,
/// or open exact value entry.
pub(in crate::controller) enum ControlOutcome {
    Cursor(Cursor),
    Row(usize, super::super::RowAction),
    OpenCurrent,
    OpenParameter(ParamRef),
    Author(Box<SongOp>),
}

impl ControlOp {
    pub(in crate::controller) fn resolve(self, params: Parameters<'_>) -> Result<ControlOutcome> {
        Ok(match self {
            Self::StepDiscrete { address, delta } => ControlOutcome::Author(Box::new(
                HandGesture::StepDiscrete { address, delta }.into(),
            )),
            Self::ClickControl { row, delta } => {
                ControlOutcome::Row(row, super::super::RowAction::Click(delta))
            }
            Self::SelectControlRow(row) => ControlOutcome::Cursor(Cursor::Control(row)),
            Self::OpenRow(row) => ControlOutcome::Row(row, super::super::RowAction::Open),
            Self::ResetRow(row) => ControlOutcome::Row(row, super::super::RowAction::Reset),
            Self::OpenCurrent => ControlOutcome::OpenCurrent,
            Self::ResetParam { address } => {
                ControlOutcome::Author(Box::new(HandGesture::Reset(address).into()))
            }
            Self::OpenParamValueInput { address } => ControlOutcome::OpenParameter(address),
            Self::BindControl { source, address } => {
                ControlOutcome::Author(Box::new(params.binding_action(source, address)?))
            }
        })
    }
}
