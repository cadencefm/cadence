use super::*;

/// Graph commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum GraphOp {
    SelectGraphNode { col: usize, row: usize, open: bool },
    SelectSignalCable { index: usize },
    SelectCompositionNode { col: usize, row: usize, open: bool },
    SetGraphMode(crate::GraphMode),
}

impl GraphOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::SelectGraphNode { col, row, open } => {
                Self::pick(app, GraphMode::Signal, col, row, open)
            }
            Self::SelectCompositionNode { col, row, open } => {
                Self::pick(app, GraphMode::Composition, col, row, open)
            }
            Self::SelectSignalCable { index } => {
                app.select_signal_graph_cable(None, index);
                Ok(Outcome::default())
            }
            Self::SetGraphMode(mode) => {
                app.set_graph_mode(mode);
                Ok(Outcome::default())
            }
        }
    }

    fn pick(app: &mut App, mode: GraphMode, col: usize, row: usize, open: bool) -> Result<Outcome> {
        use crate::workspace::GraphPick;
        let intent = if open {
            GraphPick::Open
        } else {
            GraphPick::Select
        };
        let Some(target) =
            app.workspace
                .pick_graph_node(app.doc.project(), None, mode, col, row, intent)
        else {
            return Ok(Outcome::default());
        };
        if open {
            return app.open_graph_target(target);
        }
        app.sync_mixer_scroll();
        app.sync_view();
        Ok(Outcome::default())
    }
}
