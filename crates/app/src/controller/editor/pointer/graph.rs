use super::*;

/// Graph commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum GraphOp {
    SelectNode { col: usize, row: usize, open: bool },
    SelectSignalCable { index: usize },
    SetGraphMode(crate::GraphMode),
}

impl GraphOp {
    pub(super) fn dispatch(self, app: &mut App, mode: GraphMode) -> Result<Outcome> {
        match self {
            Self::SelectNode { col, row, open } => Self::pick(app, mode, col, row, open),
            Self::SelectSignalCable { index } => {
                if mode == GraphMode::Signal {
                    app.select_signal_graph_cable(None, index);
                }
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
        let Some(target) = app.editor.workspace.pick_graph_node(
            app.playback.project(),
            None,
            mode,
            col,
            row,
            intent,
        ) else {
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
