//! A map tile owns the two graph pages, including their independent cursors and viewports.
use crate::GraphMode;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphViewport {
    pub horizontal: f32,
    pub vertical: f32,
    pub column: Option<usize>,
    pub row: Option<usize>,
}

impl Default for GraphViewport {
    fn default() -> Self {
        Self {
            horizontal: 1.0,
            vertical: 1.0,
            column: None,
            row: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GraphPage {
    col: usize,
    row: usize,
    viewport: GraphViewport,
}

impl GraphPage {
    pub fn viewport(&self) -> GraphViewport {
        self.viewport
    }

    pub fn position(&self) -> (usize, usize) {
        (self.col, self.row)
    }

    pub fn reveal(&mut self, col: usize, row: usize) {
        if self.col != col {
            self.viewport.column = None;
        }
        if self.row != row {
            self.viewport.row = None;
        }
        self.col = col;
        self.row = row;
    }

    pub fn zoom_horizontal(&mut self, factor: f32) -> f32 {
        let zoom = &mut self.viewport.horizontal;
        *zoom = crate::state::scaled_zoom(
            *zoom,
            factor,
            crate::state::GRAPH_ZOOM_MIN,
            crate::state::GRAPH_ZOOM_MAX,
        );
        *zoom
    }

    pub fn zoom_vertical(&mut self, factor: f32) -> f32 {
        let zoom = &mut self.viewport.vertical;
        *zoom = crate::state::scaled_zoom(
            *zoom,
            factor,
            crate::state::GRAPH_V_ZOOM_MIN,
            crate::state::GRAPH_V_ZOOM_MAX,
        );
        *zoom
    }

    pub fn reset_viewport(&mut self) {
        self.viewport = GraphViewport::default();
    }

    pub fn resolve<T>(&self, columns: &[Vec<T>]) -> (usize, usize) {
        let mut col = self.col.min(columns.len().saturating_sub(1));
        if columns.get(col).is_none_or(Vec::is_empty) {
            col = columns
                .iter()
                .position(|rows| !rows.is_empty())
                .unwrap_or(0);
        }
        let len = columns.get(col).map_or(0, Vec::len);
        (col, self.row.min(len.saturating_sub(1)))
    }

    pub fn select(&mut self, col: usize, row: usize, open: bool) {
        if open {
            self.reveal(col, row);
            return;
        }
        if (self.viewport.horizontal - 1.0).abs() > 1e-4 {
            self.viewport.column.get_or_insert(self.col);
        }
        if col != self.col || self.row == 0 {
            self.viewport.row.get_or_insert(0);
        }
        self.col = col;
        self.row = row;
    }

    pub fn pan(&mut self, dx: isize, dy: isize, lengths: &[usize]) {
        fn move_axis(pos: &mut Option<usize>, cursor: usize, delta: isize, count: usize) {
            if delta != 0 {
                let limit = count.saturating_sub(1);
                let start = pos.unwrap_or(cursor).min(limit);
                *pos = Some(start.saturating_add_signed(delta).min(limit));
            }
        }
        move_axis(&mut self.viewport.column, self.col, dx, lengths.len());
        move_axis(
            &mut self.viewport.row,
            self.row,
            dy,
            lengths.iter().copied().max().unwrap_or(0),
        );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GraphLensState {
    mode: GraphMode,
    signal: GraphPage,
    composition: GraphPage,
}

impl GraphLensState {
    pub fn mode(&self) -> GraphMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: GraphMode) {
        self.mode = mode;
    }

    pub fn signal(&self) -> &GraphPage {
        &self.signal
    }

    pub fn composition(&self) -> &GraphPage {
        &self.composition
    }

    pub fn reveal_signal(&mut self, col: usize, row: usize) {
        self.signal.reveal(col, row);
    }

    pub fn reveal_composition(&mut self, col: usize, row: usize) {
        self.composition.reveal(col, row);
    }

    pub fn current(&self) -> &GraphPage {
        match self.mode {
            GraphMode::Signal => &self.signal,
            GraphMode::Composition => &self.composition,
        }
    }

    pub fn current_mut(&mut self) -> &mut GraphPage {
        match self.mode {
            GraphMode::Signal => &mut self.signal,
            GraphMode::Composition => &mut self.composition,
        }
    }
}
