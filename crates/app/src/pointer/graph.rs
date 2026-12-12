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
                let cols = app.graph_target_columns();
                let Some(&target) = cols.get(col).and_then(|rows| rows.get(row)) else {
                    return Ok(Outcome::default());
                };
                let graph = app.workspace.graph_mut();
                graph.set_mode(GraphMode::Signal);
                graph.current_mut().select(col, row, open);
                if open {
                    return app
                        .signal_graph_open_target()
                        .unwrap_or_else(|| Ok(Outcome::default()));
                }
                Self::sync_selection(app, target);
                Ok(Outcome::default())
            }
            Self::SelectSignalCable { index } => {
                app.select_signal_graph_cable(index);
                Ok(Outcome::default())
            }
            Self::SelectCompositionNode { col, row, open } => {
                let cols = app.composition_columns();
                let Some(&target) = cols.get(col).and_then(|rows| rows.get(row)) else {
                    return Ok(Outcome::default());
                };
                let graph = app.workspace.graph_mut();
                graph.set_mode(GraphMode::Composition);
                graph.current_mut().select(col, row, open);
                if open {
                    return app
                        .comp_graph_open_target()
                        .unwrap_or_else(|| Ok(Outcome::default()));
                }
                Self::sync_selection(app, target.into());
                Ok(Outcome::default())
            }
            Self::SetGraphMode(mode) => {
                app.set_graph_mode(mode);
                Ok(Outcome::default())
            }
        }
    }
    fn sync_selection(app: &mut App, target: crate::view::GraphTarget) {
        use crate::view::GraphTarget;
        match target {
            GraphTarget::Node(id) => {
                if app.node(id).is_some() {
                    app.workspace.select_node(Some(id));
                }
            }
            GraphTarget::Lane(id) => {
                if let Some(rack_id) = app.lane(id).map(|l| l.rack) {
                    app.workspace.select_lane(Some(id));
                    app.set_selected_rack(RackRef::Rack(rack_id));
                }
            }
            GraphTarget::Rack(rack) => {
                if app.rack_ref(rack).is_some() {
                    app.set_selected_rack(rack);
                }
            }
            GraphTarget::Effect(dev_id) => {
                if let Some((rack, _)) = app.effect(dev_id) {
                    app.set_selected_rack(rack);
                }
            }
            GraphTarget::Macro(index) => {
                app.workspace.view_mut().macro_cursor =
                    usize::from(index).min(MAX_PROJECT_MACROS - 1);
            }
        }
        app.sync_view();
    }
}
