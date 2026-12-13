//! Shared filterable list cursor (`FilterPicker`) and non-destructive live preview
//! snapshot engine (`PreviewSession<T>`) composed by `PresetBrowserState` and `GrooveBrowserState`.
use crate::commands::dialog;
use crate::document::Document;
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use anyhow::{ensure, Result};
use std::sync::Arc;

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
#[derive(Clone, Debug)]
pub(crate) struct PreviewSession<T> {
    document: crate::generation::Generation,
    original_revision: u64,
    pub original: T,
}

impl<T> PreviewSession<T> {
    pub(crate) fn capture(doc: &Document, original: T) -> Self {
        Self {
            document: doc.generation(),
            original_revision: doc.revision(),
            original,
        }
    }

    pub(crate) fn is_current(&self, doc: &Document) -> bool {
        self.document == doc.generation() && self.original_revision == doc.revision()
    }

    pub(crate) fn check(&self, doc: &Document) -> Result<()> {
        ensure!(
            self.is_current(doc),
            "Project changed during preview. Reopen the browser to continue."
        );
        Ok(())
    }
}

/// The browser owns navigation and the selection that opened it. The
/// document independently owns the authored graph and the audible trial.
#[derive(Clone, Debug)]
pub(crate) struct ProjectPreview<T> {
    session: PreviewSession<Arc<T>>,
    pub previewed_name: Option<String>,
    pub preview_error: Option<String>,
}

impl<T: Clone> ProjectPreview<T> {
    pub(crate) fn capture(doc: &Document, state: T) -> Self {
        Self {
            session: PreviewSession::capture(doc, Arc::new(state)),
            previewed_name: None,
            preview_error: None,
        }
    }

    pub(crate) fn original(&self) -> &T {
        &self.session.original
    }

    pub(crate) fn checked_original(&self, doc: &Document) -> Result<&T> {
        self.session.check(doc)?;
        Ok(self.original())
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
    use crate::StudioCommand;
    use crate::{App, MaterialEdit, Project, RackOp, ScoreEdit, SessionOp, SongOp};
    use std::path::PathBuf;

    fn preview_replacement(app: &mut App) {
        let rack = app.document().project().lanes[0].rack;
        app.studio(StudioCommand::OpenRack(crate::RackRef::Rack(rack)))
            .unwrap();
        app.studio(crate::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        let row = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap()
            .items
            .iter()
            .position(|item| !item.is_original)
            .unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(row)),
        )
        .unwrap();
        assert!(!app.document().dirty());
    }

    #[test]
    fn rejected_commands_leave_the_same_trial_available_to_cancel() {
        let original = Project::demo();
        let mut app = App::new_in_memory(original.clone(), "song.json".into()).unwrap();
        preview_replacement(&mut app);
        let trial = app.document().project().clone();
        let audio = app.playback().audio_score().clone();
        let source = app.durable_document().stamp();
        let rows = app.overlay_stamp().unwrap();
        assert_ne!(trial, original);
        let assert_trial_intact = |app: &App| {
            assert!(app
                .projection(&Default::default())
                .preset_browser()
                .is_some());
            assert_eq!(app.document().project(), &trial);
            assert_eq!(app.playback().audio_score(), &audio);
            assert_eq!(app.durable_document().project(), &original);
            assert_eq!(app.durable_document().stamp(), source);
            assert_eq!(app.overlay_stamp().as_ref(), Some(&rows));
        };
        for op in [
            SessionOp::Open {
                path: "missing.json".into(),
            },
            SessionOp::ImportExternal {
                path: "missing.rbs".into(),
            },
            SessionOp::LoadGrooveBank {
                path: "missing.grooves.json".into(),
            },
        ] {
            assert!(app.session(op).is_err());
            assert_trial_intact(&app);
        }
        for op in [
            SongOp::from(ScoreEdit::RenameLane {
                lane: 999,
                name: "Missing".into(),
            }),
            SongOp::from(RackOp::LoadPreset {
                rack: original.lanes[0].rack,
                preset: "missing.json".into(),
            }),
            SongOp::from(MaterialEdit::Transaction {
                edits: vec![crate::Edit::SetNodeBypass {
                    node: 999,
                    bypassed: true,
                }],
            }),
        ] {
            assert!(app.author(op).is_err());
            assert_trial_intact(&app);
        }
        app.studio(StudioCommand::HELP).unwrap();
        let help = app.overlay_stamp().unwrap();
        assert!(app.view(crate::ViewOp::SelectNode { node: 999 }).is_err());
        assert_eq!(app.overlay_stamp().as_ref(), Some(&help));
        app.press_key("Esc").unwrap();
        assert!(app
            .projection(&Default::default())
            .preset_browser()
            .is_some());
        assert_eq!(app.document().project(), &trial);
        app.press_key("Esc").unwrap();
        assert_eq!(app.document().project(), &original);
    }

    #[test]
    fn rejected_edit_leaves_the_audition_playing_until_acceptance() {
        let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
        preview_replacement(&mut app);
        app.press_key("A").unwrap();
        assert!(app.playback().previewing(), "{}", app.status());
        assert!(app
            .author(crate::RackOp::DeleteEffect { device: 999 })
            .is_err());
        assert!(app.playback().previewing());
        let out = app.press_key("Enter").unwrap();
        assert!(matches!(out.audition, Some(crate::AuditionCommand::Stop)));
        assert!(!app.playback().previewing());
        assert_eq!(app.document().revision(), 1);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &Project::demo());
    }

    #[test]
    fn invalid_live_window_leaves_the_trial_and_save_destination_untouched() {
        let original = Project::demo();
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        let mut app = App::new_with_host_io(original, "song.json".into(), io.clone()).unwrap();
        preview_replacement(&mut app);
        let trial = app.document().project().clone();
        let score = app.playback().audio_score().clone();
        let path = PathBuf::from("/virtual/session.json");
        let next = u64::MAX - 256;
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: next - 1,
            next_step: next,
            playing: true,
            ..Default::default()
        });
        app.press_key("Down").unwrap();
        assert!(app
            .projection(&Default::default())
            .preset_browser()
            .unwrap()
            .preview_error
            .is_some());
        assert!(app
            .session(crate::SessionOp::Save { path: path.clone() })
            .is_err());
        assert!(!crate::FileLookup::exists(io.as_ref(), &path));
        assert_eq!(app.document().project(), &trial);
        assert_eq!(app.playback().audio_score(), &score);
        assert!(app.editor().overlays().is_preview_browser());
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 0,
            next_step: 0,
            playing: false,
            ..Default::default()
        });
        app.session(crate::SessionOp::Save { path: path.clone() })
            .unwrap();
        assert!(crate::FileLookup::is_file(io.as_ref(), &path));
        assert!(!app.editor().overlays().is_preview_browser());
    }

    #[test]
    fn rewinding_during_a_trial_keeps_the_authored_take_source() {
        let original = Project::demo();
        let mut app = App::new_in_memory(original.clone(), "song.json".into()).unwrap();
        app.live(crate::LiveOp::set_take_armed(true)).unwrap();
        preview_replacement(&mut app);
        app.live(crate::LiveOp::Stop).unwrap();
        assert_ne!(app.document().project(), &original);
        assert_eq!(app.playback().performance().heard(), &original);
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        app.live(crate::LiveOp::Advance { steps: 4 }).unwrap();
        let take = app.playback().current_take().unwrap();
        assert_eq!(*take.header.project, original);
        assert_eq!(app.document().revision(), 0);
        assert!(app.editor().overlays().is_preview_browser());
        app.press_key("Esc").unwrap();
        assert_eq!(app.document().project(), &original);
        assert!(app.playback().playing());
    }

    #[test]
    fn external_edit_and_history_do_not_ingest_a_preview() {
        let original = Project::demo();
        let lane = original.lanes[0].id;
        let mut app = App::new_in_memory(original.clone(), "demo.json".into()).unwrap();
        preview_replacement(&mut app);
        assert_ne!(app.document().project(), &original);
        app.author(crate::ScoreEdit::RenameLane {
            lane,
            name: "New lead".into(),
        })
        .unwrap();
        assert!(!app.editor().overlays().is_preview_browser());
        let mut expected = original.clone();
        expected.lanes[0].name = "New lead".into();
        assert_eq!(app.document().project(), &expected);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &original);
        preview_replacement(&mut app);
        app.author(crate::HistoryStep::Redo).unwrap();
        assert_eq!(app.document().project(), &expected);
    }

    #[test]
    fn save_uses_committed_patch_and_live_flags_during_audition() {
        let original = Project::demo();
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(original.clone(), "demo.json".into(), io.clone()).unwrap();
        preview_replacement(&mut app);
        let lane = original.lanes[0].id;
        app.live(crate::LiveOp::set_lane_muted(lane, true)).unwrap();
        assert!(app.document().dirty());
        assert!(app.editor().overlays().is_preview_browser());
        let path = PathBuf::from("/virtual/snapshot.json");
        let snapshot = app.durable_document();
        crate::HostIo::save_document(
            io.as_ref(),
            &path,
            snapshot.project(),
            snapshot.flags(),
            cadence_core::store::WriteMode::CreateNew,
        )
        .unwrap();
        let (saved, flags) = crate::HostIo::load_document(io.as_ref(), &path).unwrap();
        assert_eq!(saved, original);
        assert!(flags.muted_lanes.contains(&lane));
        assert!(app.editor().overlays().is_preview_browser());
        app.session(crate::SessionOp::Save { path }).unwrap();
        assert!(!app.editor().overlays().is_preview_browser());
        assert!(!app.document().dirty());
        assert_eq!(app.document().project(), &original);
    }

    #[test]
    fn replacing_a_sheet_or_browser_never_commits_a_preview() {
        let original = Project::demo();
        let mut app = App::new_in_memory(original.clone(), "preview.json".into()).unwrap();
        preview_replacement(&mut app);
        app.studio(StudioCommand::OpenSettings).unwrap();
        assert!(!app.document().dirty());
        app.press_keys(["Esc"]).unwrap();
        assert!(app
            .projection(&Default::default())
            .preset_browser()
            .is_some());
        app.studio(crate::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.document().project(), &original);
        preview_replacement(&mut app);
        app.studio(StudioCommand::HELP).unwrap();
        app.author(crate::ScoreEdit::RenameLane {
            lane: original.lanes[0].id,
            name: "New lead".into(),
        })
        .unwrap();
        assert!(!app.editor().overlays().is_preview_browser());
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &original);
    }

    #[test]
    fn a_preview_cannot_restore_a_different_revision() {
        let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
        let preview = ProjectPreview::capture(app.document(), ());
        let other = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
        assert!(preview.checked_original(other.document()).is_err());
        app.author(crate::ScoreEdit::RenameLane {
            lane: 1,
            name: "New lead".into(),
        })
        .unwrap();
        let expected = app.document().project().clone();
        assert!(preview.checked_original(app.document()).is_err());
        assert_eq!(app.document().project(), &expected);
    }

    #[test]
    fn non_document_ops_preserve_active_preset_preview_while_song_op_suspends_and_restores_on_error(
    ) {
        let original = Project::demo();
        let mut app = App::new_in_memory(original.clone(), "preview-caps.json".into()).unwrap();
        preview_replacement(&mut app);
        let trial = app.document().project().clone();
        let audio = app.playback().audio_score().clone();
        let rows = app.overlay_stamp().unwrap();
        assert_ne!(trial, original);

        let assert_trial_preserved = |app: &App, expected_audio: &crate::ScoreWindow| {
            assert!(app
                .projection(&Default::default())
                .preset_browser()
                .is_some());
            assert_eq!(app.document().project(), &trial);
            assert_eq!(app.playback().audio_score(), expected_audio);
            assert_eq!(app.durable_document().project(), &original);
            assert_eq!(app.overlay_stamp().as_ref(), Some(&rows));
            assert!(!app.document().dirty());
        };

        // ViewOp::set_monitor (both no-op and toggle) preserves the active preview trial.
        let initial_monitor = app.editor().workspace().monitor_visible();
        app.view(crate::ViewOp::set_monitor(initial_monitor))
            .unwrap();
        assert_eq!(app.editor().workspace().monitor_visible(), initial_monitor);
        assert_trial_preserved(&app, &audio);

        app.view(crate::ViewOp::set_monitor(!initial_monitor))
            .unwrap();
        assert_eq!(app.editor().workspace().monitor_visible(), !initial_monitor);
        assert_trial_preserved(&app, &audio);

        app.view(crate::ViewOp::set_monitor(initial_monitor))
            .unwrap();
        assert_trial_preserved(&app, &audio);

        // LiveOp::Loop(LoopChange::Toggle) updates the live playback loop while preserving the trial.
        let initial_loop = app.playback().playing_loop().is_some();
        app.live(crate::LiveOp::Loop(crate::LoopChange::Toggle))
            .unwrap();
        assert_ne!(app.playback().playing_loop().is_some(), initial_loop);
        let audio_after_loop = app.playback().audio_score().clone();
        assert_trial_preserved(&app, &audio_after_loop);

        // HardwareOp::SetMidiPickup preserves the active preview trial.
        let initial_pickup = app.config().midi_pickup;
        app.hardware(crate::HardwareOp::SetMidiPickup {
            enabled: !initial_pickup,
        })
        .unwrap();
        assert_eq!(app.config().midi_pickup, !initial_pickup);
        assert_trial_preserved(&app, &audio_after_loop);

        // A failing SongOp suspends and cleanly restores the active preview trial on error.
        assert!(app
            .author(ScoreEdit::RenameLane {
                lane: 999_999,
                name: "Missing".into(),
            })
            .is_err());
        assert_trial_preserved(&app, &audio_after_loop);

        // A valid SongOp cancels the preview trial and commits strictly onto the original song.
        app.author(ScoreEdit::SetTempo { bpm: 132.0 }).unwrap();
        assert!(app
            .projection(&Default::default())
            .preset_browser()
            .is_none());
        let mut expected = original;
        expected.bpm = cadence_core::domain::Bpm::new(132.0).unwrap();
        assert_eq!(app.document().project(), &expected);
    }
}
