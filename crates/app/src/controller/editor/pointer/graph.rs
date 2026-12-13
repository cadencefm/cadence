use super::*;

/// Graph commands dispatched through [`App::pointer_lens`].
#[derive(Clone, Debug, PartialEq)]
pub enum GraphOp {
    SelectNode { col: usize, row: usize, open: bool },
    SelectSignalCable { index: usize },
    SetGraphMode(crate::GraphMode),
}

/// Graph clicks can only change graph selection, mode, or open a visited entity.
pub(in crate::controller) enum GraphOutcome {
    Done,
    Message(String),
    Visit(crate::workspace::Visit),
}

impl GraphOp {
    pub(super) fn resolve(
        self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        mode: GraphMode,
    ) -> GraphOutcome {
        use crate::view::GraphTarget;
        use crate::workspace::{GraphPick, Visit};
        match self {
            Self::SelectSignalCable { index } if mode == GraphMode::Signal => workspace
                .select_signal_graph_cable(document, None, index)
                .map_or(GraphOutcome::Done, GraphOutcome::Message),
            Self::SelectSignalCable { .. } => GraphOutcome::Done,
            Self::SetGraphMode(next) => {
                workspace.change_graph_mode(next);
                GraphOutcome::Message(
                    match next {
                        GraphMode::Signal => "Signal Graph · sound routing",
                        GraphMode::Composition => "Composition Graph · material relationships",
                    }
                    .into(),
                )
            }
            Self::SelectNode { col, row, open } => {
                let pick = if open {
                    GraphPick::Open
                } else {
                    GraphPick::Select
                };
                let target =
                    workspace.pick_graph_node(document.project(), None, mode, col, row, pick);
                match target.filter(|_| open) {
                    Some(GraphTarget::Node(id)) => GraphOutcome::Visit(Visit::Node(id)),
                    Some(GraphTarget::Lane(id)) => GraphOutcome::Visit(Visit::LaneRack(id)),
                    Some(GraphTarget::Rack(rack)) => GraphOutcome::Visit(Visit::Rack(rack)),
                    Some(GraphTarget::Effect(id)) => GraphOutcome::Visit(Visit::Effect(id)),
                    Some(GraphTarget::Macro(index)) => GraphOutcome::Visit(Visit::Macro {
                        index,
                        binding: None,
                    }),
                    None => GraphOutcome::Done,
                }
            }
        }
    }
}
