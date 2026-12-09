//! Shared filterable list cursor (`FilterListState`) and non-destructive live preview
//! snapshot engine (`PreviewSession<T>`) composed by `PresetBrowserState` and `GrooveBrowserState`.
use crate::document::Document;
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crate::ScoreWindow;
use anyhow::Result;
use cadence_core::material::{LiveFlags, Project};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterListKeyOutcome {
    Ignored,
    Unhandled,
    SearchStarted,
    PreviewChanged,
    ToggleTransport,
    CommitBrowser,
    CancelBrowser,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FilterListState {
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub query: String,
    pub searching: bool,
    pub pre_search_query: String,
}

impl FilterListState {
    pub(crate) fn new(initial_cursor: usize) -> Self {
        Self {
            cursor: initial_cursor,
            scroll_offset: None,
            query: String::new(),
            searching: false,
            pre_search_query: String::new(),
        }
    }

    pub(crate) fn clamp_cursor(&mut self, visible_len: usize) {
        self.cursor = if visible_len == 0 {
            0
        } else {
            self.cursor.min(visible_len - 1)
        };
        self.scroll_offset = None;
    }

    pub(crate) fn step_cursor(&mut self, delta: isize, visible_len: usize) {
        self.scroll_offset = None;
        if visible_len == 0 {
            self.cursor = 0;
            return;
        }
        let max = (visible_len - 1) as isize;
        self.cursor = (self.cursor as isize + delta).clamp(0, max) as usize;
    }

    pub(crate) fn step_scroll(&mut self, delta: isize, visible_len: usize) {
        if visible_len == 0 {
            self.scroll_offset = Some(0);
            return;
        }
        let base = self
            .scroll_offset
            .unwrap_or_else(|| self.cursor.saturating_sub(4));
        let max = (visible_len - 1) as isize;
        self.scroll_offset = Some((base as isize + delta).clamp(0, max) as usize);
    }

    pub(crate) fn select_row(&mut self, row: usize, visible_len: usize) {
        self.cursor = if visible_len == 0 {
            0
        } else {
            row.min(visible_len - 1)
        };
    }

    pub(crate) fn begin_search(&mut self) {
        if !self.searching {
            self.pre_search_query = self.query.clone();
            self.searching = true;
        }
    }

    pub(crate) fn handle_key(
        &mut self,
        key: KeyEvent,
        visible_count_for_query: impl Fn(&str) -> usize,
    ) -> FilterListKeyOutcome {
        let repeat = key.kind == KeyEventKind::Repeat;
        if key.modifiers.contains(KeyModifiers::ALT) {
            return FilterListKeyOutcome::Ignored;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if matches!(key.code, KeyCode::Char('c' | 'C')) && !repeat {
                self.searching = false;
                return FilterListKeyOutcome::CancelBrowser;
            }
            if key.code == KeyCode::Char('u') && self.searching {
                self.query.clear();
                self.cursor = 0;
                self.clamp_cursor(visible_count_for_query(&self.query));
                return FilterListKeyOutcome::PreviewChanged;
            }
            return FilterListKeyOutcome::Ignored;
        }

        if self.searching {
            return match key.code {
                KeyCode::Enter | KeyCode::Tab => {
                    self.searching = false;
                    self.clamp_cursor(visible_count_for_query(&self.query));
                    FilterListKeyOutcome::PreviewChanged
                }
                KeyCode::Esc => {
                    self.query = self.pre_search_query.clone();
                    self.searching = false;
                    self.cursor = 0;
                    self.clamp_cursor(visible_count_for_query(&self.query));
                    FilterListKeyOutcome::PreviewChanged
                }
                KeyCode::Up => {
                    self.cursor = self.cursor.saturating_sub(1);
                    self.scroll_offset = None;
                    FilterListKeyOutcome::PreviewChanged
                }
                KeyCode::Down => {
                    self.step_cursor(1, visible_count_for_query(&self.query));
                    FilterListKeyOutcome::PreviewChanged
                }
                KeyCode::Backspace => {
                    self.query.pop();
                    self.cursor = 0;
                    self.clamp_cursor(visible_count_for_query(&self.query));
                    FilterListKeyOutcome::PreviewChanged
                }
                KeyCode::Char(c) if !c.is_control() => {
                    if self.query.len() < 64 {
                        self.query.push(c);
                        self.cursor = 0;
                        self.clamp_cursor(visible_count_for_query(&self.query));
                    }
                    FilterListKeyOutcome::PreviewChanged
                }
                _ => FilterListKeyOutcome::Ignored,
            };
        }

        match key.code {
            KeyCode::Esc => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.cursor = 0;
                    self.clamp_cursor(visible_count_for_query(&self.query));
                    FilterListKeyOutcome::PreviewChanged
                } else {
                    FilterListKeyOutcome::CancelBrowser
                }
            }
            KeyCode::Char('/') if !repeat => {
                self.begin_search();
                FilterListKeyOutcome::SearchStarted
            }
            KeyCode::Down => {
                self.step_cursor(1, visible_count_for_query(&self.query));
                FilterListKeyOutcome::PreviewChanged
            }
            KeyCode::Up => {
                self.step_cursor(-1, visible_count_for_query(&self.query));
                FilterListKeyOutcome::PreviewChanged
            }
            KeyCode::Char('0') | KeyCode::Home => {
                self.cursor = 0;
                FilterListKeyOutcome::PreviewChanged
            }
            KeyCode::End => {
                self.cursor = visible_count_for_query(&self.query).saturating_sub(1);
                FilterListKeyOutcome::PreviewChanged
            }
            KeyCode::PageUp => {
                self.cursor = self.cursor.saturating_sub(6);
                FilterListKeyOutcome::PreviewChanged
            }
            KeyCode::PageDown => {
                self.step_cursor(6, visible_count_for_query(&self.query));
                FilterListKeyOutcome::PreviewChanged
            }
            KeyCode::Char(' ') if !repeat => FilterListKeyOutcome::ToggleTransport,
            KeyCode::Enter if !repeat => FilterListKeyOutcome::CommitBrowser,
            _ => FilterListKeyOutcome::Unhandled,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PreviewSession<T> {
    pub original_project: Project,
    pub original_flags: LiveFlags,
    pub original_compiled: ScoreWindow,
    pub original_dirty: bool,
    pub original_state: T,
    pub previewed_name: Option<String>,
    pub preview_error: Option<String>,
}

impl<T> PreviewSession<T> {
    pub(crate) fn capture(doc: &Document, original_state: T) -> Self {
        Self {
            original_project: doc.project().clone(),
            original_flags: doc.flags().clone(),
            original_compiled: doc.compiled().clone(),
            original_dirty: doc.dirty(),
            original_state,
            previewed_name: None,
            preview_error: None,
        }
    }

    pub(crate) fn restore_into(&self, doc: &mut Document) -> Result<()> {
        doc.restore_preview_snapshot(
            self.original_project.clone(),
            &self.original_flags,
            self.original_compiled.clone(),
        )
    }

    pub(crate) fn consume_restore_into(self, doc: &mut Document) -> Result<T> {
        doc.restore_preview_snapshot(
            self.original_project,
            &self.original_flags,
            self.original_compiled,
        )?;
        Ok(self.original_state)
    }

    pub(crate) fn record_preview(&mut self, is_original: bool, name: Option<String>) {
        self.preview_error = None;
        self.previewed_name = if is_original { None } else { name };
    }

    pub(crate) fn record_error(&mut self, message: String) {
        self.preview_error = Some(message);
    }
}
