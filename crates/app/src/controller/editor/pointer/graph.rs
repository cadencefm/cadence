use super::*;

/// Graph commands dispatched through [`App::apply`].
#[derive(Clone, Debug, PartialEq)]
pub enum GraphOp {
    SelectNode { col: usize, row: usize, open: bool },
    SelectSignalCable { index: usize },
    SetGraphMode(crate::GraphMode),
}

impl GraphOp {
    pub(super) fn resolve(
        self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        mode: GraphMode,
    ) -> Reply {
        use crate::workspace::GraphPick;
        match self {
            Self::SelectSignalCable { index } if mode == GraphMode::Signal => workspace
                .select_signal_graph_cable(document, None, index)
                .map_or(Reply::Done, Reply::Message),
            Self::SelectSignalCable { .. } => Reply::Done,
            Self::SetGraphMode(mode) => Reply::command(StudioCommand::SetGraphMode(mode)),
            Self::SelectNode { col, row, open } => {
                let pick = if open {
                    GraphPick::Open
                } else {
                    GraphPick::Select
                };
                let target =
                    workspace.pick_graph_node(document.project(), None, mode, col, row, pick);
                target
                    .filter(|_| open)
                    .map_or(Reply::Done, |t| Reply::command(StudioCommand::from(t)))
            }
        }
    }
}
