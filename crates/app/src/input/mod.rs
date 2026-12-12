//! Keyboard input state and hierarchical responder routing.
use super::*;
use crate::state::WorkspaceMode;

mod alt;
mod decks;
mod jam;
mod keyboard;
mod manipulate;
mod normal;
mod overlays;
mod parse;
mod prefixes;
pub(crate) mod responder;
mod route;
mod search;
pub(crate) use search::MaterialQuery;

pub(crate) use keyboard::midi_note;
pub use parse::{format_key_stroke, normalize_shifted_key, parse_key_stroke};

/// Base keyboard session state: workspace modality, pending count, held notes,
/// and live performance bank/lane focus. Session state, never saved or undone.
pub(super) struct Input {
    pub(super) drag: crate::pointer::PointerDragSession,
    pub(super) workspace_mode: WorkspaceMode,
    /// A count typed before a command, such as the 4 in `4l`.
    pub(super) count: Option<usize>,
    /// The original destination stays bound to the key until release.
    held: std::collections::BTreeMap<char, RackNoteOff>,
    /// The octave of the Jam keyboard.
    pub(super) octave: i8,
    /// The lane whose layer is open after a lane key: the next key chooses
    /// a part or toggles the lane.
    pub(super) lane_layer: Option<Id>,
    /// The lane named by the last lane key. Naming a lane never moves the
    /// selection.
    pub(super) focused_lane: Option<Id>,
    /// Which bank of ten lanes and sections the performance keys address.
    pub(super) bank: usize,
    /// Accepted material-bank search. The current character edit belongs
    /// to the active Search overlay until accepted.
    material_query: MaterialQuery,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            drag: Default::default(),
            workspace_mode: WorkspaceMode::Normal,
            count: None,
            held: Default::default(),
            octave: 4,
            lane_layer: None,
            focused_lane: None,
            bank: 0,
            material_query: MaterialQuery::default(),
        }
    }
}

impl Input {
    pub(crate) fn held_pitches(&self) -> impl Iterator<Item = u8> + '_ {
        self.held.values().map(|n| n.midi)
    }

    fn release_key(&mut self, key: char) -> Option<RackNoteOff> {
        self.held.remove(&key.to_ascii_lowercase())
    }

    fn release_notes(&mut self) -> Vec<RackNoteOff> {
        std::mem::take(&mut self.held).into_values().collect()
    }

    /// Drop project-specific input targets. Keep held notes until the controller
    /// drains their note-offs to the host, and preserve the player's octave.
    pub(crate) fn reset_document_context(&mut self) {
        self.workspace_mode = WorkspaceMode::Normal;
        self.count = None;
        self.lane_layer = None;
        self.focused_lane = None;
        self.bank = 0;
        self.clear_material_query();
    }

    pub(super) fn material_query(&self) -> &MaterialQuery {
        &self.material_query
    }

    pub(super) fn accept_material_query(&mut self, query: MaterialQuery) {
        self.material_query = query;
    }
}
