//! A map tile owns the two graph pages, including their independent cursors and viewports.
use super::Workspace;
use crate::layout::{DeckKind, TileId};
use crate::view::{CompositionTarget, GraphTarget};
use crate::{GraphMode, Project, RackRef};

/// Hover reveals a position. A click preserves the visible window while
/// selecting an entity. Opening the entity brings its row into view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphPick {
    Reveal,
    Select,
    Open,
}

/// Whole-column anchors sharing an edge and actual row capacity of a rendered graph.
/// The controller receives logical limits, independent of pixel geometry and scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphWindow {
    edge_columns: usize,
    first_row: usize,
    last_start: usize,
}

impl GraphWindow {
    pub fn measured(edge_columns: usize, first_row: usize, last_start: usize) -> Self {
        Self {
            edge_columns,
            first_row: first_row.min(last_start),
            last_start,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphViewport {
    pub horizontal: f32,
    pub vertical: f32,
    pub column: Option<usize>,
    pub row: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) enum GraphZoom {
    Reset,
    Horizontal(f32),
    Vertical(f32),
}

impl From<super::zoom::Zoom> for GraphZoom {
    fn from(change: super::zoom::Zoom) -> Self {
        use super::zoom::Zoom;
        match change {
            Zoom::Fit | Zoom::Reset => Self::Reset,
            Zoom::In | Zoom::Out | Zoom::Scale(..) => {
                Self::Horizontal(change.factor(super::WHEEL_ZOOM_BASE_FACTOR))
            }
        }
    }
}

impl Default for GraphViewport {
    fn default() -> Self {
        Self::FIT
    }
}

impl GraphViewport {
    const FIT: Self = Self {
        horizontal: 1.0,
        vertical: 1.0,
        column: None,
        row: None,
    };

    pub fn zoom_badge(self) -> Option<String> {
        ((self.horizontal - 1.0).abs() > 0.02 || (self.vertical - 1.0).abs() > 0.02).then(|| {
            format!(
                "H {:.0}% V {:.0}%",
                self.horizontal * 100.0,
                self.vertical * 100.0
            )
        })
    }

    pub(crate) fn center(&mut self) {
        self.column = None;
        self.row = None;
    }

    pub(crate) fn zoom(&mut self, change: GraphZoom) -> f32 {
        use crate::state;
        let (scale, factor, min, max) = match change {
            GraphZoom::Reset => {
                *self = Self::FIT;
                return self.horizontal;
            }
            GraphZoom::Horizontal(factor) => (
                &mut self.horizontal,
                factor,
                state::GRAPH_ZOOM_MIN,
                state::GRAPH_ZOOM_MAX,
            ),
            GraphZoom::Vertical(factor) => (
                &mut self.vertical,
                factor,
                state::GRAPH_V_ZOOM_MIN,
                state::GRAPH_V_ZOOM_MAX,
            ),
        };
        *scale = state::scaled_zoom(*scale, factor, min, max);
        *scale
    }

    pub(crate) fn pan(
        &mut self,
        (col, row): (usize, usize),
        lengths: &[usize],
        dx: isize,
        dy: isize,
        window: Option<GraphWindow>,
    ) {
        let bottom = lengths.iter().copied().max().unwrap_or(0).saturating_sub(1);
        let window = window.unwrap_or_else(|| GraphWindow::measured(0, row, bottom));
        if dx != 0 {
            let last = lengths.len().saturating_sub(1);
            // All anchors inside an edge inset render identically. From either
            // edge, count the next movement from its innermost such anchor.
            let inset = window.edge_columns.min(last.saturating_sub(1) / 2);
            let origin = self.column.unwrap_or(col).clamp(inset, last - inset);
            let next = origin.saturating_add_signed(dx);
            self.column = Some(if next <= inset {
                0
            } else if next >= last - inset {
                last
            } else {
                next
            });
        }
        if dy != 0 {
            let last = window.last_start.min(bottom);
            let origin = self.row.unwrap_or(window.first_row).min(last);
            self.row = Some(origin.saturating_add_signed(dy).min(last));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GraphPage {
    col: usize,
    row: usize,
    viewport: GraphViewport,
}

impl GraphPage {
    pub(super) const EMPTY: Self = Self {
        col: 0,
        row: 0,
        viewport: GraphViewport::FIT,
    };

    pub(super) fn retarget(mut self) -> Self {
        self.col = 0;
        self.row = 0;
        self.viewport.center();
        self
    }

    pub fn viewport(&self) -> GraphViewport {
        self.viewport
    }

    pub fn position(&self) -> (usize, usize) {
        (self.col, self.row)
    }

    pub(super) fn reveal(&mut self, col: usize, row: usize) {
        if self.col != col {
            self.viewport.column = None;
        }
        if self.row != row {
            self.viewport.row = None;
        }
        self.col = col;
        self.row = row;
    }

    pub(super) fn zoom(&mut self, change: GraphZoom) -> f32 {
        self.viewport.zoom(change)
    }

    pub(crate) fn locate<T: PartialEq>(columns: &[Vec<T>], target: T) -> Option<(usize, usize)> {
        columns.iter().enumerate().find_map(|(col, rows)| {
            rows.iter()
                .position(|cell| *cell == target)
                .map(|row| (col, row))
        })
    }

    fn visible_column(&self, count: usize, rows: impl Fn(usize) -> usize) -> (usize, usize) {
        let col = self.col.min(count.saturating_sub(1));
        if count == 0 {
            return (0, 0);
        }
        let col = if rows(col) == 0 {
            (0..count).find(|&i| rows(i) > 0).unwrap_or(0)
        } else {
            col
        };
        (col, rows(col).saturating_sub(1))
    }

    pub fn resolve<T>(&self, columns: &[Vec<T>]) -> (usize, usize) {
        let (col, last) = self.visible_column(columns.len(), |i| columns[i].len());
        (col, self.row.min(last))
    }

    fn edge(&mut self, lengths: &[usize], end: bool) {
        let (col, last) = self.visible_column(lengths.len(), |i| lengths[i]);
        self.reveal(col, if end { last } else { 0 });
    }

    fn select(&mut self, col: usize, row: usize) {
        if self.viewport.horizontal != 1.0 {
            self.viewport.column.get_or_insert(self.col);
        }
        if col != self.col || self.row == 0 {
            self.viewport.row.get_or_insert(0);
        }
        self.col = col;
        self.row = row;
    }

    pub(super) fn pan(
        &mut self,
        dx: isize,
        dy: isize,
        lengths: &[usize],
        window: Option<GraphWindow>,
    ) {
        self.viewport.pan(self.position(), lengths, dx, dy, window);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GraphLensState {
    mode: GraphMode,
    signal: GraphPage,
    composition: GraphPage,
}

impl GraphLensState {
    pub fn mode(&self) -> GraphMode {
        self.mode
    }

    pub fn signal(&self) -> &GraphPage {
        &self.signal
    }

    pub fn composition(&self) -> &GraphPage {
        &self.composition
    }

    pub fn current(&self) -> &GraphPage {
        match self.mode {
            GraphMode::Signal => &self.signal,
            GraphMode::Composition => &self.composition,
        }
    }

    fn current_mut(&mut self) -> &mut GraphPage {
        match self.mode {
            GraphMode::Signal => &mut self.signal,
            GraphMode::Composition => &mut self.composition,
        }
    }
}

impl GraphMode {
    fn lengths(self, project: &Project) -> Vec<usize> {
        match self {
            Self::Signal => GraphTarget::columns(project).iter().map(Vec::len).collect(),
            Self::Composition => CompositionTarget::columns(project)
                .iter()
                .map(Vec::len)
                .collect(),
        }
    }

    fn target(self, project: &Project, col: usize, row: usize) -> Option<GraphTarget> {
        match self {
            Self::Signal => GraphTarget::columns(project).get(col)?.get(row).copied(),
            Self::Composition => CompositionTarget::columns(project)
                .get(col)?
                .get(row)
                .copied()
                .map(Into::into),
        }
    }
}

impl Workspace {
    pub(crate) fn selected_graph_target(&self, project: &Project) -> Option<GraphTarget> {
        let columns = GraphTarget::columns(project);
        let (col, row) = self.graph().signal().resolve(&columns);
        columns.get(col)?.get(row).copied()
    }

    pub(crate) fn focused_graph_entity(&self, project: &Project) -> Option<GraphTarget> {
        match self.graph().mode() {
            GraphMode::Signal => self.selected_graph_target(project),
            GraphMode::Composition => self.selected_composition_target(project).map(Into::into),
        }
    }

    /// Pinning and drawing resolve the same graph cell from the active lens.
    pub(crate) fn graph_follow<T: Copy + Into<GraphTarget>>(
        &self,
        project: &Project,
        mode: GraphMode,
        columns: &[Vec<T>],
    ) -> Option<(usize, usize)> {
        let selection = self.selection();
        let node = selection.node().map(GraphTarget::Node);
        let lane = selection.lane().map(GraphTarget::Lane);
        let rack = match mode {
            GraphMode::Signal => Some(GraphTarget::Rack(selection.rack())),
            GraphMode::Composition => selection
                .voice_rack(project)
                .map(|id| GraphTarget::Rack(RackRef::Rack(id))),
        };
        let first = match self.focused_deck_kind() {
            Some(DeckKind::Pattern) => node,
            Some(DeckKind::Arrange) => lane,
            Some(DeckKind::Rack) => rack,
            Some(DeckKind::Mixer) if mode == GraphMode::Signal => rack,
            Some(DeckKind::Effect) if mode == GraphMode::Signal => match self.detail() {
                crate::Detail::Effect(id) => Some(GraphTarget::Effect(id)),
                _ => None,
            },
            Some(DeckKind::Macros) if mode == GraphMode::Signal => {
                Some(GraphTarget::Macro(self.macros().slot()))
            }
            _ => None,
        };
        [first, node, lane, rack]
            .into_iter()
            .flatten()
            .find_map(|target| {
                columns.iter().enumerate().find_map(|(col, items)| {
                    items
                        .iter()
                        .position(|&item| item.into() == target)
                        .map(|row| (col, row))
                })
            })
    }

    pub(super) fn seed_graph(&mut self, project: &Project, tile: TileId) {
        let signal = self.graph_follow(project, GraphMode::Signal, &GraphTarget::columns(project));
        let composition = self.graph_follow(
            project,
            GraphMode::Composition,
            &CompositionTarget::columns(project),
        );
        self.seed_graph_cursors(tile, signal, composition);
    }

    /// The node under the Composition Graph's cursor.
    pub(crate) fn selected_composition_target(
        &self,
        project: &Project,
    ) -> Option<CompositionTarget> {
        let columns = CompositionTarget::columns(project);
        let (col, row) = self.graph().composition().resolve(&columns);
        columns.get(col)?.get(row).copied()
    }

    pub fn graph(&self) -> &GraphLensState {
        self.lens_at(DeckKind::Graph, None)
            .map_or(&self.fallback_graph, |deck| &deck.state.graph)
    }

    // Commands without an addressed tile can set up the next Map. Explicit
    // gestures belong only to their original tile, even if it closed.
    fn active_graph_mut(&mut self) -> &mut GraphLensState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Graph)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_graph, |deck| &mut deck.state.graph)
    }

    fn graph_for_gesture(&mut self, tile: Option<TileId>) -> Option<&mut GraphLensState> {
        let Some(id) = tile else {
            return Some(self.active_graph_mut());
        };
        self.layout
            .deck_mut(id)
            .filter(|deck| deck.kind == DeckKind::Graph)
            .map(|deck| &mut deck.state.graph)
    }

    pub(crate) fn change_graph_mode(&mut self, mode: GraphMode) {
        self.active_graph_mut().mode = mode;
    }

    pub(crate) fn seed_graph_cursors(
        &mut self,
        tile: TileId,
        signal: Option<(usize, usize)>,
        composition: Option<(usize, usize)>,
    ) {
        let Some(graph) = self.graph_for_gesture(Some(tile)) else {
            return;
        };
        if let Some((col, row)) = signal {
            graph.signal.reveal(col, row);
        }
        if let Some((col, row)) = composition {
            graph.composition.reveal(col, row);
        }
    }

    pub(crate) fn reveal_composition_target(
        &mut self,
        project: &Project,
        target: CompositionTarget,
    ) {
        if let Some((col, row)) = GraphPage::locate(&CompositionTarget::columns(project), target) {
            self.active_graph_mut().composition.reveal(col, row);
        }
    }

    pub(crate) fn reveal_signal_source(
        &mut self,
        tile: Option<TileId>,
        col: usize,
        row: usize,
    ) -> bool {
        let Some(graph) = self.graph_for_gesture(tile) else {
            return false;
        };
        if tile.is_some() && graph.mode != GraphMode::Signal {
            return false;
        }
        graph.mode = GraphMode::Signal;
        graph.signal.reveal(col, row);
        true
    }

    pub(crate) fn pick_graph_node(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        mode: GraphMode,
        col: usize,
        row: usize,
        pick: GraphPick,
    ) -> Option<GraphTarget> {
        let graph = self.graph_for_gesture(tile)?;
        if pick == GraphPick::Reveal && graph.mode != mode {
            return None;
        }
        let target = mode.target(project, col, row)?;
        graph.mode = mode;
        match pick {
            GraphPick::Open | GraphPick::Reveal => graph.current_mut().reveal(col, row),
            GraphPick::Select => {
                graph.current_mut().select(col, row);
                match target {
                    GraphTarget::Node(id) => self.select_node(Some(id)),
                    GraphTarget::Lane(id) => {
                        self.select_lane(Some(id));
                        self.select_rack(RackRef::Rack(project.lane(id)?.rack));
                    }
                    GraphTarget::Rack(rack) => self.select_rack(rack),
                    GraphTarget::Effect(id) => self.select_rack(project.device(id)?.0),
                    GraphTarget::Macro(index) => {
                        self.focus_macro(project, usize::from(index), None)
                    }
                }
            }
        }
        Some(target)
    }

    pub(crate) fn graph_edge(&mut self, project: &Project, end: bool) {
        let graph = self.active_graph_mut();
        let lengths = graph.mode.lengths(project);
        graph.current_mut().edge(&lengths, end);
    }

    pub(crate) fn pan_graph(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        dx: isize,
        dy: isize,
        window: Option<GraphWindow>,
    ) {
        let Some(graph) = self.graph_for_gesture(tile) else {
            return;
        };
        let lengths = graph.mode.lengths(project);
        graph.current_mut().pan(dx, dy, &lengths, window);
    }

    pub(super) fn zoom_graph(&mut self, tile: Option<TileId>, change: GraphZoom) -> Option<f32> {
        Some(self.graph_for_gesture(tile)?.current_mut().zoom(change))
    }
}

impl Workspace {
    pub(crate) fn select_signal_graph_cable(
        &mut self,
        document: &crate::Document,
        tile: Option<crate::layout::TileId>,
        index: usize,
    ) -> Option<String> {
        let topology = document.collect_signal_graph_topology();
        let edge = topology.edges.get(index)?;
        self.reveal_signal_source(tile, edge.from_col, edge.from_row)
            .then(|| {
                format!(
                    "{} cable · {} → {}",
                    edge.kind.label(),
                    document.graph_target_label(edge.from),
                    document.graph_target_label(edge.to)
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::SplitAxis;
    use crate::StudioCommand;
    use crate::{
        pointer::{GraphOp, ViewportOp, ViewportTarget, WorkspaceOp},
        view::{AudioSnapshot, DeckView},
        App,
    };

    #[test]
    fn panning_an_unfocused_map_is_page_local_and_stale_gestures_are_inert() {
        let mut app = App::new_in_memory(Project::demo(), "maps.json".into()).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        let signal = app.layout().focus();
        app.view(crate::WorkspaceOp::ToggleTilePin(signal)).unwrap();
        app.view(crate::WorkspaceOp::SplitTile {
            tile: signal,
            axis: SplitAxis::Vertical,
            kind: Some(DeckKind::Graph),
        })
        .unwrap();
        let composition = app.layout().focus();
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .graph(GraphOp::SetGraphMode(GraphMode::Composition)),
        )
        .unwrap();
        let target = ViewportTarget::tile(signal, DeckKind::Graph);
        app.view(ViewportOp::ZoomDeckHorizontal {
            target,
            factor: 1.25,
            anchor: None,
        })
        .unwrap();
        app.view(ViewportOp::ScrollDeck {
            target,
            delta_x: 2.,
            delta_y: 0.,
        })
        .unwrap();
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let DeckView::Graph(view) = &frame
            .decks
            .iter()
            .find(|slot| slot.id == signal)
            .unwrap()
            .view
        else {
            panic!("Signal map expected")
        };
        assert_eq!(view.viewport.column, Some(2));
        assert_eq!(view.viewport.horizontal, 1.25);
        assert_eq!(frame.focused, composition);
        assert_eq!(
            app.editor().workspace().graph().mode(),
            GraphMode::Composition
        );
        assert_eq!(
            app.editor().workspace().graph().current().viewport(),
            GraphViewport::default()
        );
        app.view(WorkspaceOp::SetTileKind {
            tile: signal,
            kind: DeckKind::Mixer,
        })
        .unwrap();
        app.view(WorkspaceOp::FocusTile(composition)).unwrap();
        let fallback = app.editor().workspace().fallback_graph;
        let before = *app.editor().workspace().graph();
        app.view(ViewportOp::ZoomDeckHorizontal {
            target,
            factor: 1.5,
            anchor: None,
        })
        .unwrap();
        app.view(ViewportOp::ScrollDeck {
            target,
            delta_x: 2.,
            delta_y: 1.,
        })
        .unwrap();
        assert_eq!(app.editor().workspace().graph(), &before);
        assert_eq!(app.editor().workspace().fallback_graph, fallback);
    }
}

// ─── Graph Pickers, Cable Actions & Unlink ───────────────────────────────────
mod graph_pickers {
    use crate::controller::editor::picker::{GraphCableOutcome, Pick, Picker, Row};
    use crate::view::GraphCable;
    use crate::*;

    impl crate::Editor {
        pub(in crate::controller) fn open_graph_route_rack_picker(
            &mut self,
            document: &Document,
            rack: Id,
        ) -> Result<String> {
            let r = document.project().rack(rack).context("Rack missing")?;
            ensure!(
                r.role() != RackRole::Return,
                "Return racks always route directly to Master"
            );
            let rack_name = r.name.clone();
            let current_out = r.out().output();
            let targets =
                cadence_core::mixer::valid_output_targets(&document.project().racks, rack);
            let items: Vec<Row<RackRef>> = targets
                .into_iter()
                .map(|dest| match dest {
                    RackRef::Master => (
                        RackRef::Master,
                        "Master".into(),
                        "Master output rack".into(),
                    ),
                    RackRef::Rack(gid) => {
                        let gname = workspace::mixer::label(document.project(), RackRef::Rack(gid))
                            .to_string();
                        let next = document.project().rack(gid).map_or("Master".into(), |g| {
                            workspace::mixer::label(document.project(), g.out().output())
                                .to_string()
                        });
                        (dest, gname, format!("Bus rack → {next}"))
                    }
                })
                .collect();
            Ok(self.open_picker(Picker::choices(
                format!("ROUTE OUTPUT · {rack_name}"),
                "Routing unchanged",
                items,
                Some(&current_out),
                |output| Pick::action(RackOp::SetRackOutput { rack, output }),
            )))
        }

        pub(in crate::controller) fn open_graph_cable_picker(
            &mut self,
            title: String,
            entries: Vec<Row<GraphCable>>,
            delete: bool,
        ) -> Result<String> {
            ensure!(!entries.is_empty(), "No cables available");
            Ok(self.open_picker(Picker::choices(
                title,
                "Cables unchanged",
                entries,
                None,
                |cable| Pick::GraphCable { cable, delete },
            )))
        }

        pub(in crate::controller) fn open_graph_add_picker(&mut self) -> Result<String> {
            let rows = [
                (
                    WorkflowKind::Send,
                    "Add Rack Send…".into(),
                    "Route a Voice or Bus Rack to a Return Rack".into(),
                ),
                (
                    WorkflowKind::Modulation,
                    "Add Modulation…".into(),
                    "Connect a Values curve to any Rack, Effect, Out, Macro, or Score target"
                        .into(),
                ),
                (
                    WorkflowKind::Duck,
                    "Add Sidechain Duck…".into(),
                    "Trigger gain ducking on a Rack from a Lane".into(),
                ),
            ];
            Ok(self.open_picker(Picker::choices(
                "ADD GRAPH CONNECTION",
                "Nothing added",
                rows,
                None,
                Pick::WorkflowKind,
            )))
        }

        pub(in crate::controller) fn edit_graph_cable(
            &mut self,
            playback: &Playback,
            assets: &AssetCatalogs,
            cable: GraphCable,
        ) -> Result<GraphCableOutcome> {
            match cable {
                GraphCable::Send { source, target, .. } => {
                    let mut context = self.workflow_context(playback, assets);
                    context.rack = Some(RackRef::Rack(source));
                    context.send_target = Some(target);
                    self.begin_workflow_with_context(playback, assets, WorkflowKind::Send, context)
                        .map(GraphCableOutcome::PresentSheet)
                }
                GraphCable::Modulation(id) => self
                    .begin_workflow(playback, assets, WorkflowKind::EditModulation(id))
                    .map(GraphCableOutcome::PresentSheet),
                GraphCable::MacroBinding { index, binding } => {
                    Ok(GraphCableOutcome::OpenMacro { index, binding })
                }
                GraphCable::Duck(id) => self
                    .begin_workflow(playback, assets, WorkflowKind::EditDuck(id))
                    .map(GraphCableOutcome::PresentSheet),
                GraphCable::BusRoute { rack, .. } => self
                    .open_graph_route_rack_picker(playback.document(), rack)
                    .map(GraphCableOutcome::Message),
                GraphCable::FilterEnv { device, .. } => Ok(GraphCableOutcome::Visit(
                    workspace::Visit::FilterSource(device),
                )),
            }
        }
    }

    impl GraphCable {
        pub(crate) fn unlink(self) -> SongOp {
            match self {
                Self::Send { source, target, .. } => RackOp::SetRackSend {
                    rack: source,
                    target,
                    amount: None,
                }
                .into(),
                Self::Modulation(modulation) => ParamOp::DeleteModulation { modulation }.into(),
                Self::Duck(duck) => RackOp::DeleteDuck { duck }.into(),
                Self::FilterEnv { device, .. } => {
                    RackOp::SetFilterEnvSource { device, node: None }.into()
                }
                Self::BusRoute { rack, .. } => RackOp::SetRackOutput {
                    rack,
                    output: RackRef::Master,
                }
                .into(),
                Self::MacroBinding { index, binding } => ParamOp::UnbindMacro {
                    index,
                    binding: Some(binding),
                }
                .into(),
            }
        }
    }
}
