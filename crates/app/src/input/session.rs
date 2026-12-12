//! Keyboard session, Jam layers and the live pointer gesture.
use super::{keyboard, MaterialQuery, WorkspaceMode};
use crate::navigation::KitZoneLayout;
use crate::{Id, PointerDragSession, RackNoteOff};

pub(crate) struct Input {
    drag: PointerDragSession,
    workspace_mode: WorkspaceMode,
    /// The original destination stays bound to the key until release.
    held: std::collections::BTreeMap<char, RackNoteOff>,
    /// The octave of the Jam keyboard.
    octave: i8,
    /// The lane whose layer is open after a lane key: the next key chooses
    /// a part or toggles the lane.
    lane_layer: Option<Id>,
    /// The lane named by the last lane key. Naming a lane never moves the
    /// selection.
    focused_lane: Option<Id>,
    /// Which bank of ten lanes and sections the performance keys address.
    bank: usize,
    /// Accepted material-bank search. The current character edit belongs
    /// to the active Search overlay until accepted.
    material_query: MaterialQuery,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            drag: Default::default(),
            workspace_mode: WorkspaceMode::Normal,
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
    pub(crate) fn mode(&self) -> WorkspaceMode {
        self.workspace_mode
    }

    pub(crate) fn enter_studio(&mut self) {
        self.workspace_mode = WorkspaceMode::Normal;
        self.lane_layer = None;
    }
    pub(super) fn enter_jam(&mut self) {
        self.workspace_mode = WorkspaceMode::Jam;
        self.lane_layer = None;
        self.focused_lane = None;
    }

    pub(super) fn open_lane_layer(&mut self, lane: Id) {
        self.focused_lane = Some(lane);
        self.lane_layer = Some(lane);
    }

    pub(super) fn focused_lane(&self) -> Option<Id> {
        self.focused_lane
    }
    pub(crate) fn lane_layer(&self) -> Option<Id> {
        self.lane_layer
    }
    pub(crate) fn take_lane_layer(&mut self) -> Option<Id> {
        self.lane_layer.take()
    }

    pub(crate) fn bank(&self, count: usize) -> usize {
        self.bank.min(count.saturating_sub(1))
    }
    pub(super) fn step_bank(&mut self, count: usize, delta: isize) -> usize {
        self.bank = self
            .bank(count)
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
        self.bank
    }

    pub(super) fn octave(&self) -> i8 {
        self.octave
    }

    pub(crate) fn shift_octave(&mut self, step: i8) -> i8 {
        self.octave = keyboard::shift_octave(self.octave, step);
        self.octave
    }
    pub(crate) fn align_kit_octave(&mut self, layout: KitZoneLayout, force: bool) {
        if force
            || !crate::navigation::octave_overlaps_range(
                self.octave,
                layout.raw_min_midi,
                layout.raw_max_midi,
            )
        {
            self.octave = layout.default_octave;
        }
    }

    pub(super) fn holding(&self, key: char) -> bool {
        self.held.contains_key(&key.to_ascii_lowercase())
    }
    pub(super) fn hold(&mut self, key: char, note: RackNoteOff) {
        self.held.insert(key.to_ascii_lowercase(), note);
    }

    pub(crate) fn drag(&self) -> PointerDragSession {
        self.drag
    }
    pub(crate) fn begin_drag(&mut self) {
        self.drag.begin();
    }
    pub(crate) fn end_drag(&mut self) {
        self.drag.end();
    }
    pub(crate) fn observe_drag(&mut self, before: u64, after: u64) {
        self.drag.observe(before, after);
    }

    pub(crate) fn set_material_query(&mut self, query: String) {
        self.material_query = MaterialQuery::from(query);
    }
    pub(crate) fn clear_material_query(&mut self) {
        self.material_query = MaterialQuery::default();
    }

    pub(crate) fn held_pitches(&self) -> impl Iterator<Item = u8> + '_ {
        self.held.values().map(|n| n.midi)
    }

    pub(super) fn release_key(&mut self, key: char) -> Option<RackNoteOff> {
        self.held.remove(&key.to_ascii_lowercase())
    }

    pub(super) fn release_notes(&mut self) -> Vec<RackNoteOff> {
        std::mem::take(&mut self.held).into_values().collect()
    }

    /// Drop project-specific input targets. Keep held notes until the controller
    /// drains their note-offs to the host, and preserve the player's octave.
    pub(crate) fn reset_document_context(&mut self) {
        self.enter_studio();
        self.focused_lane = None;
        self.bank = 0;
        self.clear_material_query();
    }

    pub(crate) fn material_query(&self) -> &MaterialQuery {
        &self.material_query
    }

    pub(crate) fn accept_material_query(&mut self, query: MaterialQuery) {
        self.material_query = query;
    }
}
