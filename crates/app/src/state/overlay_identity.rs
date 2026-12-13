//! An overlay projection names the map from displayed rows to actions.
//! A retained generation cannot become current again after replacement.
use super::{ActiveOverlay, OverlayStack};
use crate::generation::Generation;
use crate::App;
use cadence_core::arrangement_view::EventKey;
use std::sync::Arc;

/// An opaque capability for a sheet and its exact mapping of rows to items.
/// Previewing a row may move the cursor without invalidating the mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayStamp {
    mapping: RowMapping,
    selection: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowMapping {
    rows: Generation,
    keyboard_session: Generation,
    document: Generation,
    revision: u64,
    source: RowSource,
}

/// Rows backed by an owner outside the stack also depend on that owner's state.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowSource {
    Sheet,
    Samples(Generation),
    Radial(Generation),
    Inspection(Option<EventKey>),
    Directories(Arc<[Vec<String>; 2]>),
}

impl App {
    pub fn overlay_stamp(&self) -> Option<OverlayStamp> {
        use ActiveOverlay::*;
        let (source, selection) = match self.overlays().top()? {
            Browser(_) => (
                RowSource::Samples(self.assets().sample_rows()),
                Some(self.assets().sample_cursor()),
            ),
            PresetBrowser(state) => (RowSource::Sheet, Some(state.list.cursor)),
            GrooveBrowser(state) => (RowSource::Sheet, Some(state.list.cursor)),
            FileHub(state) => (RowSource::Sheet, Some(state.cursor)),
            ArrangementInspect => (RowSource::Inspection(self.arrange_ui().event), None),
            Settings => (
                RowSource::Directories(Arc::new([
                    self.config().sample_dirs.clone(),
                    self.config().preset_dirs.clone(),
                ])),
                None,
            ),
            Radial(menu) => (RowSource::Radial(menu.ring_identity()), None),
            Picker(_)
            | Palette(_)
            | SongProperties(_)
            | Properties(_)
            | Card { .. }
            | ValueInput(_)
            | Confirm(_)
            | Search { .. } => (RowSource::Sheet, None),
        };
        Some(OverlayStamp {
            mapping: RowMapping {
                rows: self.overlays().rows.clone(),
                keyboard_session: self.overlays().keyboard_session.clone(),
                document: self.document().generation(),
                revision: self.revision(),
                source,
            },
            selection,
        })
    }
}

impl OverlayStamp {
    /// Hover and manual sculpting do not replace the ring. Popping and
    /// rebuilding the same petal list starts a distinct interaction.
    pub fn same_ring(&self, other: &Self) -> bool {
        matches!(&self.mapping.source, RowSource::Radial(_))
            && self.mapping.source == other.mapping.source
            && self.mapping.rows == other.mapping.rows
            && self.mapping.document == other.mapping.document
    }

    pub(crate) fn accepts_scrub(&self, current: &Self, drag: crate::PointerDragSession) -> bool {
        self.same_ring(current)
            && drag.accepts_revision(self.mapping.revision, current.mapping.revision)
    }

    pub fn matches_scrub(&self, frame: &crate::view::FrameView) -> bool {
        frame
            .overlay_stamp
            .as_ref()
            .is_some_and(|current| self.accepts_scrub(current, frame.interaction.drag))
    }

    /// Opening a sheet from the keyboard starts a new pointer sequence. Editing
    /// a filter inside an open sheet still invalidates an in-flight click.
    pub fn same_keyboard_session(&self, other: &Self) -> bool {
        self.mapping.keyboard_session == other.mapping.keyboard_session
    }

    /// A row still identifies the same item after a cursor-only preview, but
    /// the previous selection's Load button no longer does.
    pub fn same_rows(&self, other: &Self) -> bool {
        self.mapping == other.mapping
    }
}

impl OverlayStack {
    pub(crate) fn start_dialog(&mut self) -> Generation {
        self.pending_dialog.insert(Generation::default()).clone()
    }

    pub(crate) fn dialog_pending(&self, id: &Generation) -> bool {
        self.pending_dialog.as_ref() == Some(id)
    }

    pub(crate) fn consume_dialog(&mut self, id: &Generation) -> bool {
        self.pending_dialog
            .take_if(|pending| pending == id)
            .is_some()
    }

    pub(crate) fn begin_keyboard_session(&mut self) {
        self.keyboard_session.invalidate();
    }

    // All unscoped mutation invalidates row identity. These operations touch
    // only selection or preview feedback, leaving the row mapping intact.
    pub(crate) fn sample_selection_changed(&mut self) {
        if let Some(ActiveOverlay::Browser(browser)) = self.stack.last_mut() {
            browser.selection_changed();
        }
    }

    pub(crate) fn select_preview_row(&mut self, row: usize) -> bool {
        match self.stack.last_mut() {
            Some(ActiveOverlay::PresetBrowser(browser)) => {
                browser.list.select_row(row, browser.visible_count())
            }
            Some(ActiveOverlay::GrooveBrowser(browser)) => {
                browser.list.select_row(row, browser.visible_count())
            }
            _ => false,
        }
    }

    pub(crate) fn record_preview(&mut self, original: bool, name: Option<String>) {
        match self.stack.last_mut() {
            Some(ActiveOverlay::PresetBrowser(browser)) => {
                browser.session.record_preview(original, name)
            }
            Some(ActiveOverlay::GrooveBrowser(browser)) => {
                browser.session.record_preview(original, name)
            }
            _ => {}
        }
    }

    pub(crate) fn record_preview_error(&mut self, error: String) {
        match self.stack.last_mut() {
            Some(ActiveOverlay::PresetBrowser(browser)) => browser.session.record_error(error),
            Some(ActiveOverlay::GrooveBrowser(browser)) => browser.session.record_error(error),
            _ => {}
        }
    }

    pub(crate) fn select_file_hub_row(
        &mut self,
        row: usize,
        preview: Option<String>,
    ) -> Option<crate::file_hub::HubRow> {
        let Some(ActiveOverlay::FileHub(hub)) = self.stack.last_mut() else {
            return None;
        };
        let previous = hub.cursor;
        let selected = hub.select_row(row, preview)?;
        if hub.cursor != previous {
            self.pending_dialog = None;
        }
        Some(selected)
    }
}
