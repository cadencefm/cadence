//! Musical focus shared by the Score, Material Rack, mixer and sound editors.
//! Navigation and musical history capture the same identities. Each tile owns
//! its own editing cursors, including the selected voice within a note step.
use super::*;
use crate::document::HistoryStep;
use crate::layout::{Deck, WorkspacePreset};
use crate::{ArrangeView, Detail, MixerSlot};
use cadence_core::arrangement_view::EventKey;
use cadence_core::material::Project;

const MAX_BACK_ENTRIES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    node: Option<Id>,
    lane: Option<Id>,
    placement: Option<Id>,
    rack: RackRef,
}

impl Selection {
    pub(super) fn initial(project: &Project) -> Self {
        let lane = project.lanes.first();
        Self {
            node: project
                .nodes
                .iter()
                .find(|n| n.is_named())
                .or_else(|| project.nodes.first())
                .map(|n| n.id),
            lane: lane.map(|l| l.id),
            placement: None,
            rack: lane
                .map(|l| l.rack)
                .or_else(|| project.voice_racks().next().map(|r| r.id))
                .map_or(RackRef::Master, RackRef::Rack),
        }
    }

    pub(crate) fn node(self) -> Option<Id> {
        self.node
    }
    pub(crate) fn lane(self) -> Option<Id> {
        self.lane
    }
    pub(crate) fn placement(self) -> Option<Id> {
        self.placement
    }
    pub(crate) fn rack(self) -> RackRef {
        self.rack
    }

    pub(super) fn layout(self) -> Layout {
        let target = self.node.map_or(Target::Song, Target::Node);
        Layout::from_preset(
            WorkspacePreset::Compose,
            Deck::new(DeckKind::Pattern, target),
            None,
        )
    }

    fn same_material(self, other: Self) -> bool {
        self.node == other.node && self.lane == other.lane && self.placement == other.placement
    }
}

#[derive(Clone, Copy, Debug)]
struct ScorePosition {
    view: ArrangeView,
    step: u32,
    event: Option<EventKey>,
    pitch_anchor: Option<u8>,
    source_cursor: usize,
}

/// Lightweight navigation checkpoint. Waveform caches and selection sets stay
/// out of the trail and editor cursors travel with their owning tiles.
#[derive(Clone, Debug)]
pub(crate) struct Navigation {
    layout: Layout,
    fallback_pattern_state: DeckState,
    fallback_rack_ui: RackUiState,
    fallback_score_state: ScoreLensState,
    fallback_control_cursor: usize,
    arrange: ScorePosition,
    selection: Selection,
    mixer_slot: MixerSlot,
    macro_binding: Option<usize>,
    inspecting: bool,
    query: crate::input::MaterialQuery,
}

impl Navigation {
    pub(crate) fn focused(&self) -> Option<&Deck> {
        self.layout.focused()
    }
}

pub(crate) struct RestoredNavigation {
    pub(crate) moved: bool,
    pub(crate) inspecting: bool,
    pub(crate) query: crate::input::MaterialQuery,
}

impl Workspace {
    /// Preserve the musical subject of a surviving lens when the user
    /// changes the geometry. A focused upstream stage and its downstream
    /// output are different identities, even if the stage is also playable.
    pub(crate) fn apply_preset(&mut self, preset: WorkspacePreset, has_racks: bool) {
        let continuing = |kind, target| {
            self.lens_at(kind, None)
                .filter(|deck| deck.target == target)
                .cloned()
                .unwrap_or_else(|| Deck::new(kind, target))
        };
        let pattern = continuing(
            DeckKind::Pattern,
            self.selection.node().map_or(Target::Song, Target::Node),
        );
        let rack =
            has_racks.then(|| continuing(DeckKind::Rack, Target::Rack(self.selection.rack())));
        let mut next = self.layout.with_preset(preset, pattern, rack);
        if let Some(score) = next
            .find_kind(DeckKind::Arrange)
            .and_then(|id| next.deck_mut(id))
        {
            score.state.score = *self.score_state();
        }
        if let Some(graph) = next
            .find_kind(DeckKind::Graph)
            .and_then(|id| next.deck_mut(id))
        {
            graph.state.graph = *self.graph();
        }
        self.layout = next;
        self.clear_back();
    }

    pub(crate) fn selection(&self) -> Selection {
        self.selection
    }

    pub(crate) fn select_node(&mut self, node: Option<Id>) {
        self.selection.node = node;
    }

    pub(crate) fn select_lane(&mut self, lane: Option<Id>) {
        if self.selection.lane != lane {
            self.selection.lane = lane;
            self.selection.placement = None;
            self.arrange.event = None;
        }
    }

    pub(crate) fn select_rack(&mut self, rack: RackRef) {
        if self.selection.rack != rack {
            self.selection.rack = rack;
            self.view.mixer_hovered_chip_scroll = None;
        }
    }

    pub(crate) fn select_placement(&mut self, placement: Option<Id>) {
        self.selection.placement = placement;
    }

    /// Move to a block as a unit. An explicit silence keeps the existing source focus.
    pub(crate) fn focus_block(&mut self, lane: Id, placement: Id, node: Option<Id>) {
        self.select_lane(Some(lane));
        self.selection.placement = Some(placement);
        if let Some(node) = node {
            self.select_node(Some(node));
        }
    }

    pub(crate) fn select_event(&mut self, note: &cadence_core::arrangement_view::ArrangementNote) {
        self.focus_block(note.lane, note.key.placement, Some(note.node));
        self.select_rack(RackRef::Rack(note.rack));
        self.arrange.event = Some(note.key);
        self.arrange.pitch_anchor = Some(note.midi);
        self.arrange.pitch_lane = Some(note.lane);
    }

    pub(crate) fn select_voice(&mut self, index: usize) {
        self.pattern_state_mut().note_voice = index;
    }

    pub(crate) fn set_sub_ticks(&mut self, ticks: u32) {
        self.view.pattern_compose.set_sub_ticks(
            self.selection.node,
            self.pattern_state().cursor,
            ticks,
        );
    }

    pub(crate) fn sync_pattern_selection(&mut self) {
        let scope = self.pattern_scope();
        let node = self.selection.node;
        if !self.pattern_selection().matches_context(node, scope) {
            self.pattern_selection_mut().sync_context(node, scope);
        }
    }

    /// Keep a focused Material Rack's independent target while the Score cursor
    /// updates the selected occurrence, including explicit silence.
    pub(crate) fn select_at_cursor(&mut self, project: &Project) {
        self.arrange.event = None;
        let sheets = project.sheets();
        let played = self
            .selection
            .lane
            .and_then(|lane| sheets.at(lane, u64::from(self.arrange.step)));
        self.selection.placement = played.map(cadence_core::material::Played::id);
        if let Some(lane) = self.selection.lane.and_then(|lane| project.lane(lane)) {
            self.select_rack(RackRef::Rack(lane.rack));
        }
        let anchor = self
            .layout
            .focused()
            .and_then(|deck| match (deck.kind, deck.target) {
                (DeckKind::Pattern, Target::Node(id)) if project.node(id).is_some() => Some(id),
                _ => None,
            });
        if let Some(id) = anchor.or_else(|| played.and_then(|p| p.as_play()).map(|p| p.node)) {
            self.select_node(Some(id));
        }
    }

    pub(crate) fn repair_selection(&mut self, project: &Project) {
        if self
            .selection
            .node
            .is_none_or(|id| project.node(id).is_none())
        {
            self.select_node(Selection::initial(project).node);
        }
        if self
            .selection
            .lane
            .is_none_or(|id| project.lane(id).is_none())
        {
            self.select_lane(project.lanes.first().map(|lane| lane.id));
        }
        if self
            .selection
            .placement
            .is_some_and(|id| project.block(id, None).is_none())
        {
            self.selection.placement = None;
        }
        if matches!(self.pattern_scope(), EditScope::Placement(id) if project.any_placement(id).is_none())
        {
            self.set_pattern_scope(EditScope::Definition);
        }
        if project.rack_ref(self.selection.rack).is_none() {
            let fallback = self
                .selection
                .lane
                .and_then(|id| project.lane(id))
                .map_or_else(
                    || Selection::initial(project).rack,
                    |l| RackRef::Rack(l.rack),
                );
            self.select_rack(fallback);
        }
        self.arrange.step = self
            .arrange
            .step
            .min(project.arrangement_steps().saturating_sub(1) as u32);
    }

    /// Preserve valid focus on ordinary edits. Redo of a creation returns to
    /// the recreated subject without pairing it with an unrelated placement.
    pub(crate) fn restore_history_selection(
        &mut self,
        saved: Selection,
        project: &Project,
        previous: &Project,
        step: HistoryStep,
    ) -> bool {
        let redo = step == HistoryStep::Redo;
        let mut restored_focus = false;
        let mut clear_local = false;
        if let Some(node) = saved.node.filter(|&id| project.node(id).is_some()) {
            let recreated = redo && previous.node(node).is_none();
            if recreated
                || self
                    .selection
                    .node
                    .is_none_or(|id| project.node(id).is_none())
            {
                self.select_node(Some(node));
                if recreated {
                    restored_focus = true;
                    clear_local = !saved
                        .placement
                        .and_then(|id| project.any_placement(id))
                        .is_some_and(|(_, p)| p.node == node);
                }
            }
        }
        if let Some(lane) = saved.lane.filter(|&id| project.lane(id).is_some()) {
            if (redo && previous.lane(lane).is_none())
                || self
                    .selection
                    .lane
                    .is_none_or(|id| project.lane(id).is_none())
            {
                self.select_lane(Some(lane));
            }
        }
        if clear_local {
            self.selection.placement = None;
            self.set_pattern_scope(EditScope::Definition);
        } else if let Some((id, block)) = saved
            .placement
            .and_then(|id| project.block(id, None).map(|block| (id, block)))
        {
            if (redo && previous.block(id, None).is_none())
                || self
                    .selection
                    .placement
                    .is_none_or(|id| project.block(id, None).is_none())
            {
                self.focus_block(block.lane, id, None);
                restored_focus = true;
            }
        }
        if project.rack_ref(saved.rack).is_some()
            && (project.rack_ref(self.selection.rack).is_none()
                || (redo && previous.rack_ref(saved.rack).is_none()))
        {
            self.select_rack(saved.rack);
        }
        restored_focus
    }

    /// The inspector target is always derived from the currently active object tile.
    pub(crate) fn detail(&self) -> Detail {
        let target = self
            .layout
            .active_object_tile_id()
            .and_then(|id| self.layout.deck(id))
            .map(|deck| deck.target);
        match target {
            Some(Target::Orbit(inst)) => Detail::Orbit(inst),
            Some(Target::Rack(r)) => Detail::Rack(r),
            Some(Target::Effect(id)) => Detail::Effect(id),
            Some(Target::Song | Target::Node(_) | Target::Sample { .. }) | None => Detail::None,
        }
    }

    pub(crate) fn navigation(
        &self,
        query: &crate::input::MaterialQuery,
        inspecting: bool,
    ) -> Navigation {
        Navigation {
            layout: self.layout.clone(),
            fallback_pattern_state: self.fallback_pattern_state.clone(),
            fallback_rack_ui: self.fallback_rack_ui,
            fallback_score_state: self.fallback_score_state,
            fallback_control_cursor: self.fallback_control_cursor,
            arrange: ScorePosition {
                view: self.arrange.view,
                step: self.arrange.step,
                event: self.arrange.event,
                pitch_anchor: self.arrange.pitch_anchor,
                source_cursor: self.arrange.source_cursor,
            },
            selection: self.selection,
            mixer_slot: self.view.mixer_slot,
            macro_binding: self.view.macro_binding_cursor,
            inspecting,
            query: query.to_owned(),
        }
    }

    pub(crate) fn restore_navigation(
        &mut self,
        n: Navigation,
        project: &Project,
    ) -> RestoredNavigation {
        let previous = self.selection;
        let old_step = self.arrange.step;
        let old_cursor = self.pattern_state().cursor;
        let old_scope = self.pattern_scope();
        self.selection = n.selection;
        self.arrange.view = n.arrange.view;
        self.arrange.step = n.arrange.step;
        self.arrange.event = n.arrange.event;
        self.arrange.pitch_anchor = n.arrange.pitch_anchor;
        self.arrange.pitch_lane = self.selection.lane;
        self.arrange.source_cursor = n.arrange.source_cursor;
        self.view.mixer_slot = n.mixer_slot;
        self.view.macro_binding_cursor = n.macro_binding;
        self.layout = n.layout;
        self.fallback_pattern_state = n.fallback_pattern_state;
        self.fallback_rack_ui = n.fallback_rack_ui;
        self.fallback_score_state = n.fallback_score_state;
        self.fallback_control_cursor = n.fallback_control_cursor;
        self.repair_selection(project);
        self.sync_pattern_selection();
        RestoredNavigation {
            moved: !previous.same_material(self.selection)
                || old_step != self.arrange.step
                || old_cursor != self.pattern_state().cursor
                || old_scope != self.pattern_scope(),
            inspecting: n.inspecting,
            query: n.query,
        }
    }

    pub(crate) fn push_navigation(&mut self, origin: Navigation) {
        if self.back.len() >= MAX_BACK_ENTRIES {
            self.back.remove(0);
        }
        self.back.push(origin);
    }

    pub(crate) fn back_entries(&self) -> &[Navigation] {
        &self.back
    }
    pub(crate) fn clear_back(&mut self) {
        self.back.clear();
    }
    pub(crate) fn pop_navigation(&mut self) -> Option<Navigation> {
        self.back.pop()
    }
    pub(crate) fn return_to(&mut self, index: usize) -> Option<Navigation> {
        if index >= self.back.len() {
            return None;
        }
        self.back.truncate(index + 1);
        self.back.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::SplitAxis;
    use crate::view::{AudioSnapshot, DeckView};
    use crate::{Action, NoteEvent};

    #[test]
    fn two_material_tiles_keep_distinct_voice_cursors_on_the_same_chord() {
        let mut app = App::new_in_memory(Project::demo(), "voices.json".into()).unwrap();
        app.apply(Action::CreateNode {
            name: Some("Two voices".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::midi(0, 60), NoteEvent::midi(0, 67)],
            },
        })
        .unwrap();
        let node = app.selected_node().unwrap();
        app.apply(Action::SelectNode { node }).unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        let first = app.layout().focus();
        app.toggle_tile_pin(first).unwrap();
        app.set_note_voice(1);
        app.split_tile(first, SplitAxis::Horizontal, Some(DeckKind::Pattern))
            .unwrap();
        let second = app.layout().focus();
        app.set_note_voice(0);
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let voice = |id| {
            let deck = frame.decks.iter().find(|deck| deck.id == id).unwrap();
            let DeckView::Pattern(pattern) = &deck.view else {
                panic!("expected Material Rack")
            };
            assert_eq!(pattern.node_id, Some(node));
            pattern.selected_voice
        };
        assert_eq!((voice(first), voice(second)), (1, 0));
    }

    #[test]
    fn replacing_a_document_keeps_host_geometry_but_drops_stale_selections() {
        let project = Project::demo();
        let mut workspace = Workspace::new(&project);
        workspace.select_at_cursor(&project);
        workspace
            .view
            .arrange_selection
            .selected_placements
            .insert(5);
        workspace.view.bank_lane_rows = Some(8);
        workspace.view.mixer_page_size = 12;
        workspace.graph_mut().current_mut().pan(4, 0, &[1; 5]);
        workspace.open_sample((1, 1, 1), 24_000, 120);
        workspace.reset_for_document(&Project::empty());
        assert_eq!(workspace.selection.node(), None);
        assert_eq!(workspace.selection.lane(), None);
        assert_eq!(workspace.selection.placement(), None);
        assert_eq!(workspace.selection.rack(), RackRef::Master);
        assert!(workspace
            .view
            .arrange_selection
            .selected_placements
            .is_empty());
        assert_eq!(workspace.graph().signal().viewport().column, None);
        assert_eq!(workspace.sample().last_target, None);
        assert_eq!(workspace.view.bank_lane_rows, Some(8));
        assert_eq!(workspace.view.mixer_page_size, 12);
    }
}

#[cfg(test)]
mod tile_selection_tests {
    use crate::layout::{DeckKind, DropZone, SplitAxis};
    use crate::pointer::{MaterialOp, WorkspaceOp};
    use crate::view::{AudioSnapshot, DeckView};
    use crate::{Action, App, NodeBody, NoteEvent, Project};

    #[test]
    fn pinned_twins_keep_their_own_marquee_through_docking_navigation_and_retargeting() {
        let mut app = App::new_in_memory(Project::demo(), "twins.json".into()).unwrap();
        app.apply(Action::CreateNode {
            name: Some("Two bars".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::midi(0, 60), NoteEvent::midi(4, 64)],
            },
        })
        .unwrap();
        let node = app.selected_node().unwrap();
        app.apply(Action::SelectNode { node }).unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        let first = app.layout().focus();
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(first))
            .unwrap();
        let select = |app: &mut App, step| {
            app.apply_pointer_op(MaterialOp::MarqueeSelectPatternNotes {
                start_step: step,
                end_step: step,
                min_midi: 0,
                max_midi: 127,
            })
            .unwrap();
        };
        select(&mut app, 0);
        app.apply_pointer_op(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Pattern),
        })
        .unwrap();
        let second = app.layout().focus();
        assert_ne!(first, second);
        assert!(!app.has_pattern_multi_selection());
        app.apply_pointer_op(WorkspaceOp::ToggleTilePin(second))
            .unwrap();
        select(&mut app, 4);
        let projected = |app: &App, tile| {
            let frame = app.frame_view(&AudioSnapshot::default(), "");
            let DeckView::Pattern(pattern) =
                &frame.decks.iter().find(|d| d.id == tile).unwrap().view
            else {
                panic!("expected material")
            };
            pattern.selected_notes.clone()
        };
        assert_eq!(projected(&app, first), vec![(0, 60)]);
        assert_eq!(projected(&app, second), vec![(4, 64)]);
        app.apply_pointer_op(WorkspaceOp::FocusTile(first)).unwrap();
        assert_eq!(app.pattern_selection().step_range, Some((0, 0)));
        let checkpoint = app.navigation();
        app.clear_pattern_multi_selection();
        assert!(projected(&app, first).is_empty());
        assert_eq!(projected(&app, second), vec![(4, 64)]);
        app.restore_navigation(checkpoint);
        assert_eq!(projected(&app, first), vec![(0, 60)]);
        app.apply_pointer_op(WorkspaceOp::DockTile {
            src: first,
            dst: second,
            zone: DropZone::Swap,
        })
        .unwrap();
        assert_eq!(projected(&app, first), vec![(4, 64)]);
        assert_eq!(projected(&app, second), vec![(0, 60)]);
        app.apply_pointer_op(WorkspaceOp::SetTileKind {
            tile: second,
            kind: DeckKind::Mixer,
        })
        .unwrap();
        app.apply_pointer_op(WorkspaceOp::SetTileKind {
            tile: second,
            kind: DeckKind::Pattern,
        })
        .unwrap();
        assert!(projected(&app, second).is_empty());
        assert_eq!(projected(&app, first), vec![(4, 64)]);
    }
}
