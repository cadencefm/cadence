//! Shared filterable list cursor (`FilterPicker`) and non-destructive live preview
//! snapshot engine (`PreviewSession<T>`) composed by `PresetBrowserState` and `GrooveBrowserState`.
use crate::commands::dialog;
use crate::document::Document;
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crate::{App, ScoreWindow};
use anyhow::{ensure, Result};
use cadence_core::material::{LiveFlags, Project};
use cadence_core::rack::ModuleSampleKey;
use std::sync::Arc;
use std::{collections::HashMap, path::PathBuf};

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

/// Input shared by in-memory choices, an indexed sample library and a folder
/// browser. The owner keeps the authoritative query, visible rows and cursor.
#[derive(Clone, Debug, Default)]
pub(crate) struct FilterInput {
    before: Option<String>,
}

pub(crate) enum FilterCommand {
    Select(usize),
    Query(String),
    Action(FilterListKeyOutcome),
}

impl FilterInput {
    pub(crate) fn searching(&self) -> bool {
        self.before.is_some()
    }

    pub(crate) fn begin_search(&mut self, query: &str) {
        self.before.get_or_insert_with(|| query.to_owned());
    }

    pub(crate) fn finish_search(&mut self) {
        self.before = None;
    }

    pub(crate) fn command(
        &mut self,
        key: KeyEvent,
        query: &str,
        cursor: usize,
        count: impl FnOnce() -> usize,
        page: usize,
        limit: usize,
    ) -> FilterCommand {
        use FilterCommand::{Action, Query, Select};
        use FilterListKeyOutcome::*;
        let repeat = key.kind == KeyEventKind::Repeat;
        if key.kind == KeyEventKind::Release || key.modifiers.contains(KeyModifiers::ALT) {
            return Action(Ignored);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Char('c' | 'C') if !repeat => Action(CancelBrowser),
                crate::commands::CLEAR_TEXT if self.searching() => Query(String::new()),
                _ => Action(Ignored),
            };
        }
        let last = || count().saturating_sub(1);
        match key.code {
            dialog::PREVIOUS => Select(cursor.saturating_sub(1)),
            dialog::NEXT => Select(cursor.saturating_add(1).min(last())),
            KeyCode::PageUp => Select(cursor.saturating_sub(page)),
            KeyCode::PageDown => Select(cursor.saturating_add(page).min(last())),
            dialog::LAST_ROW => Select(last()),
            dialog::CANCEL if self.searching() => Query(self.before.take().unwrap_or_default()),
            dialog::CANCEL if !query.is_empty() => Query(String::new()),
            dialog::CANCEL => Action(CancelBrowser),
            dialog::ACCEPT | dialog::ADVANCE if self.searching() => {
                self.finish_search();
                Action(Ignored)
            }
            KeyCode::Backspace if self.searching() => {
                let mut updated = query.to_owned();
                updated.pop();
                Query(updated)
            }
            KeyCode::Char(c)
                if self.searching() && !c.is_control() && query.chars().count() < limit =>
            {
                let mut updated = query.to_owned();
                updated.push(c);
                Query(updated)
            }
            _ if self.searching() => Action(Ignored),
            dialog::FILTER if !repeat => {
                self.begin_search(query);
                Action(SearchStarted)
            }
            dialog::FIRST_ROW | dialog::SCROLL_TOP => Select(0),
            dialog::LAST_ROW_ALIAS | KeyCode::Char('$') => Select(last()),
            crate::commands::browser::PLAY if !repeat => Action(ToggleTransport),
            dialog::ACCEPT if !repeat => Action(CommitBrowser),
            _ => Action(Unhandled),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FilterPicker<T> {
    pub entries: Vec<T>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub query: String,
    input: FilterInput,
}

impl<T> FilterPicker<T> {
    pub(crate) fn new(entries: Vec<T>, initial_cursor: usize) -> Self {
        Self {
            entries,
            cursor: initial_cursor,
            scroll_offset: None,
            query: String::new(),
            input: FilterInput::default(),
        }
    }

    pub(crate) fn clamp_cursor(&mut self, visible_len: usize) {
        self.cursor = self.cursor.min(visible_len.saturating_sub(1));
        self.scroll_offset = None;
    }

    pub(crate) fn step_scroll(&mut self, delta: isize, visible_len: usize) {
        let base = self
            .scroll_offset
            .unwrap_or_else(|| self.cursor.saturating_sub(4));
        self.scroll_offset = Some(
            base.saturating_add_signed(delta)
                .min(visible_len.saturating_sub(1)),
        );
    }

    /// A pointer identifies a particular visible row. If the list shrank since
    /// paint, reject that hit instead of activating the new last row.
    #[must_use]
    pub(crate) fn select_row(&mut self, row: usize, visible_len: usize) -> bool {
        if row >= visible_len {
            return false;
        }
        self.cursor = row;
        true
    }

    pub(crate) fn visible_count(&self, matches: impl Fn(&T, &str) -> bool) -> usize {
        let query = self.query.trim();
        self.entries
            .iter()
            .filter(|item| matches(item, query))
            .count()
    }

    pub(crate) fn begin_search(&mut self) {
        self.input.begin_search(&self.query);
    }

    pub(crate) fn searching(&self) -> bool {
        self.input.searching()
    }

    pub(crate) fn visible_indices(&self, matches: impl Fn(&T, &str) -> bool) -> Vec<usize> {
        let query = self.query.trim();
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, item)| matches(item, query).then_some(i))
            .collect()
    }

    pub(crate) fn selected(&self, matches: impl Fn(&T, &str) -> bool) -> Option<&T> {
        let query = self.query.trim();
        self.entries
            .iter()
            .filter(|item| matches(item, query))
            .nth(self.cursor)
    }

    pub(crate) fn handle_key(
        &mut self,
        key: KeyEvent,
        matches: impl Fn(&T, &str) -> bool,
    ) -> FilterListKeyOutcome {
        let count = || {
            self.entries
                .iter()
                .filter(|row| matches(row, self.query.trim()))
                .count()
        };
        self.scroll_offset = None;
        match self
            .input
            .command(key, &self.query, self.cursor, count, 6, 64)
        {
            FilterCommand::Select(row) => self.cursor = row,
            FilterCommand::Query(query) => {
                self.query = query;
                self.cursor = 0;
            }
            FilterCommand::Action(action) => return action,
        }
        FilterListKeyOutcome::PreviewChanged
    }
}

/// A browser may only restore state captured from this exact document revision.
/// Sample decoding needs only its navigation origin. Rack previews also snapshot
/// the project and compiled graph while they temporarily replace the audible patch.
#[derive(Clone, Debug)]
pub(crate) struct PreviewSession<T> {
    document: u64,
    original_revision: u64,
    pub original: T,
}

impl<T> PreviewSession<T> {
    pub(crate) fn capture(doc: &Document, original: T) -> Self {
        Self {
            document: doc.identity(),
            original_revision: doc.revision(),
            original,
        }
    }

    pub(crate) fn is_current(&self, doc: &Document) -> bool {
        self.document == doc.identity() && self.original_revision == doc.revision()
    }

    pub(crate) fn check(&self, doc: &Document) -> Result<()> {
        ensure!(
            self.is_current(doc),
            "Project changed during preview. Reopen the browser to continue."
        );
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PreviewDocument {
    pub project: Project,
    pub flags: LiveFlags,
    pub compiled: ScoreWindow,
    pub samples: HashMap<ModuleSampleKey, PathBuf>,
}

#[derive(Clone, Debug)]
pub(crate) struct PreviewSnapshot<T> {
    pub document: PreviewDocument,
    pub state: T,
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectPreview<T> {
    // A selection change shares the immutable snapshot until the final restore.
    session: PreviewSession<Arc<PreviewSnapshot<T>>>,
    pub previewed_name: Option<String>,
    pub preview_error: Option<String>,
}

impl<T: Clone> ProjectPreview<T> {
    pub(crate) fn capture(app: &App, state: T) -> Self {
        let doc = app.doc();
        let base = PreviewSnapshot {
            document: PreviewDocument {
                project: doc.project().clone(),
                flags: doc.flags().clone(),
                compiled: doc.compiled().clone(),
                samples: app.assets().sample_paths(),
            },
            state,
        };
        Self {
            session: PreviewSession::capture(doc, Arc::new(base)),
            previewed_name: None,
            preview_error: None,
        }
    }

    pub(crate) fn original(&self) -> &PreviewSnapshot<T> {
        &self.session.original
    }

    pub(crate) fn checked_original(&self, doc: &Document) -> Result<&PreviewSnapshot<T>> {
        self.session.check(doc)?;
        Ok(self.original())
    }

    pub(crate) fn restore_into(&self, doc: &mut Document) -> Result<()> {
        let base = &self.checked_original(doc)?.document;
        doc.restore_preview_snapshot(base.project.clone(), &base.flags, base.compiled.clone())
    }

    pub(crate) fn consume_restore_into(self, doc: &mut Document) -> Result<T> {
        self.session.check(doc)?;
        let PreviewSnapshot { document, state } = Arc::unwrap_or_clone(self.session.original);
        doc.restore_preview_snapshot(document.project, &document.flags, document.compiled)?;
        Ok(state)
    }

    pub(crate) fn record_preview(&mut self, is_original: bool, name: Option<String>) {
        self.preview_error = None;
        self.previewed_name = if is_original { None } else { name };
    }

    pub(crate) fn record_error(&mut self, message: String) {
        self.preview_error = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saving::{Consent, Save};
    use crate::Action;
    use cadence_core::store::Destination;

    fn preview_replacement(app: &mut App) {
        let rack = app.project().lanes[0].rack;
        app.open_rack(crate::RackRef::Rack(rack)).unwrap();
        app.open_preset_browser_view().unwrap();
        let browser = app.overlays_mut().preset_browser_mut().unwrap();
        let original = &browser.session.original().state.patch;
        browser.list.cursor = browser
            .list
            .entries
            .iter()
            .position(|entry| entry.preset.patch != *original)
            .unwrap();
        app.apply_preset_browser_preview().unwrap();
        assert!(!app.dirty());
    }

    #[test]
    fn external_edit_and_history_do_not_ingest_a_preview() {
        let original = Project::demo();
        let lane = original.lanes[0].id;
        let mut app = App::new_in_memory(original.clone(), "demo.json".into()).unwrap();
        preview_replacement(&mut app);
        assert_ne!(app.project(), &original);
        app.apply(Action::RenameLane {
            lane,
            name: "New lead".into(),
        })
        .unwrap();
        assert!(!app.has_preview_browser());
        let mut expected = original.clone();
        expected.lanes[0].name = "New lead".into();
        assert_eq!(app.project(), &expected);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &original);
        preview_replacement(&mut app);
        app.apply(Action::Redo).unwrap();
        assert_eq!(app.project(), &expected);
    }

    #[test]
    fn save_uses_committed_patch_and_live_flags_during_audition() {
        let original = Project::demo();
        let mut app = App::new_in_memory(original.clone(), "demo.json".into()).unwrap();
        preview_replacement(&mut app);
        let lane = original.lanes[0].id;
        app.apply(Action::SetLaneMuted { lane, muted: true })
            .unwrap();
        assert!(app.dirty());
        assert!(app.has_preview_browser());
        assert_eq!(app.committed_project(), &original);
        let path = PathBuf::from("/virtual/snapshot.json");
        app.save_project(&crate::Approved::unused(&path)).unwrap();
        let (saved, flags) = crate::load_document_with_io(app.io().as_ref(), &path).unwrap();
        assert_eq!(saved, original);
        assert!(flags.muted_lanes.contains(&lane));
        let bundle = PathBuf::from("/virtual/bundle");
        app.save(Save::Bundle(bundle.clone()), Consent::Ask)
            .unwrap();
        let bundle = bundle.join("project.json");
        let (bundled, _) = crate::load_document_with_io(app.io().as_ref(), &bundle).unwrap();
        assert_eq!(bundled.racks, original.racks);
        assert!(app.has_preview_browser());
        app.apply(Action::Save {
            to: Destination::replacing(path),
        })
        .unwrap();
        assert!(!app.has_preview_browser());
        assert!(!app.dirty());
        assert_eq!(app.project(), &original);
    }

    #[test]
    fn replacing_a_sheet_or_browser_never_commits_a_preview() {
        let original = Project::demo();
        let mut app = App::new_in_memory(original.clone(), "preview.json".into()).unwrap();
        preview_replacement(&mut app);
        app.open_settings_view();
        assert!(!app.dirty());
        app.press_keys(["Esc"]).unwrap();
        assert!(app.preset_browser_view().is_some());
        app.open_preset_browser_view().unwrap();
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.project(), &original);
        preview_replacement(&mut app);
        app.open_help_view(None, 0);
        app.apply(Action::RenameLane {
            lane: original.lanes[0].id,
            name: "New lead".into(),
        })
        .unwrap();
        assert!(!app.has_preview_browser());
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &original);
    }

    #[test]
    fn a_preview_cannot_restore_a_different_revision() {
        let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
        let preview = ProjectPreview::capture(&app, ());
        app.apply(Action::RenameLane {
            lane: 1,
            name: "New lead".into(),
        })
        .unwrap();
        let expected = app.project().clone();
        assert!(app.restore_preview(&preview).is_err());
        assert!(app.end_preview(preview).is_err());
        assert_eq!(app.project(), &expected);
    }
}
