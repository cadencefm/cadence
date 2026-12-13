//! Musical focus shared by the Score, Material Rack, mixer and sound editors.
//! Navigation and musical history capture the same identities. Each tile owns
//! its own editing cursors, including the selected voice within a note step.
use super::*;
use crate::document::HistoryStep;
use crate::layout::{Deck, WorkspacePreset};
use crate::Detail;
use cadence_core::material::Project;

const MAX_BACK_ENTRIES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    node: Option<Id>,
    lane: Option<Id>,
    placement: Option<Id>,
    rack: RackRef,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Subject {
    node: Option<Id>,
    rack: RackRef,
}

impl Subject {
    pub(super) fn node(self) -> Option<Id> {
        self.node
    }
    pub(super) fn rack(self) -> RackRef {
        self.rack
    }
}

impl Selection {
    pub(super) fn subject(self) -> Subject {
        Subject {
            node: self.node,
            rack: self.rack,
        }
    }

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

    pub fn node(self) -> Option<Id> {
        self.node
    }
    pub fn lane(self) -> Option<Id> {
        self.lane
    }
    pub fn placement(self) -> Option<Id> {
        self.placement
    }
    pub fn rack(self) -> RackRef {
        self.rack
    }

    /// The selected voice takes precedence over the lane and project defaults.
    pub fn voice_rack(self, project: &Project) -> Option<Id> {
        if let RackRef::Rack(id) = self.rack {
            if project.voice_rack(id).is_some() {
                return Some(id);
            }
        }
        self.lane
            .and_then(|id| project.lane(id))
            .and_then(|lane| project.voice_rack(lane.rack))
            .or_else(|| project.voice_racks().next())
            .map(|rack| rack.id)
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

/// Each lens travels with its layout. Large selections are shared until changed.
#[derive(Clone, Debug)]
pub(crate) struct Navigation {
    layout: Layout,
    fallback_pattern_state: DeckState,
    fallback_rack_ui: super::rack::DetachedRack,
    fallback_score_state: ScoreLensState,
    fallback_control_cursor: usize,
    score_tile: Option<TileId>,
    subject: Subject,
    fallback_mixer: MixerUiState,
    fallback_macros: MacroUiState,
    fallback_bank: BankUiState,
    inspecting: bool,
}

impl Navigation {
    pub(crate) fn focused(&self) -> Option<&Deck> {
        self.layout.focused()
    }
}

pub(crate) struct RestoredNavigation {
    pub(crate) moved: bool,
    pub(crate) inspecting: bool,
}

impl Workspace {
    pub fn active_voice_rack(&self, project: &Project) -> Option<Id> {
        if self.focus() == crate::Focus::Inspector {
            if let crate::Detail::Rack(RackRef::Rack(id)) = self.detail() {
                if project.voice_rack(id).is_some() {
                    return Some(id);
                }
            }
        }
        self.selection().voice_rack(project)
    }

    /// Preserve the musical subject of a surviving lens when the user
    /// changes the geometry. A focused upstream stage and its downstream
    /// output are different identities, even if the stage is also playable.
    pub(super) fn preset_layout(&self, preset: WorkspacePreset, has_racks: bool) -> Layout {
        let continuing = |kind, target| {
            self.lens_at(kind, None)
                .filter(|deck| deck.target == target)
                .cloned()
                .unwrap_or_else(|| Deck::new(kind, target))
        };
        let pattern = continuing(
            DeckKind::Pattern,
            self.subject.node().map_or(Target::Song, Target::Node),
        );
        let rack = has_racks.then(|| continuing(DeckKind::Rack, Target::Rack(self.subject.rack())));
        let mut next = self.layout.with_preset(preset, pattern, rack);
        if let Some(score) = next
            .find_kind(DeckKind::Arrange)
            .and_then(|id| next.deck_mut(id))
        {
            score.state.score = self.score_state().clone();
        }
        if let Some(graph) = next
            .find_kind(DeckKind::Graph)
            .and_then(|id| next.deck_mut(id))
        {
            graph.state.graph = *self.graph();
        }
        next.sync_mixers(|_| (self.subject.rack(), *self.mixer()));
        next.for_each_bank_mut(|bank, _| *bank = self.bank().clone());
        next.for_each_macro_mut(|macros| *macros = *self.macros());
        next
    }

    pub(super) fn remember_current_lenses(&mut self) {
        self.fallback_score_state = self.score_state().clone();
        self.fallback_mixer = *self.mixer();
        self.fallback_bank = self.bank().clone();
        self.fallback_macros = *self.macros();
    }

    pub(super) fn install_preset(&mut self, next: Layout) {
        self.remember_current_lenses();
        self.score_tile = next.find_kind(DeckKind::Arrange);
        self.layout = next;
        self.clear_back();
    }

    pub fn selection(&self) -> Selection {
        let score = self.arrange();
        Selection {
            node: self.subject.node,
            rack: self.subject.rack,
            lane: score.lane,
            placement: score.placement,
        }
    }

    pub(crate) fn select_node(&mut self, node: Option<Id>) {
        self.subject.node = node;
        self.follow_bank_material(node);
    }

    pub(crate) fn select_rack(&mut self, rack: RackRef) {
        self.subject.rack = rack;
    }

    /// Reconcile subjects before updating followers. Cursor bounds depend on
    /// the new targets, so they are resolved only after those transitions.
    pub(crate) fn repair_focus(&mut self, doc: &crate::Document) {
        let project = doc.project();
        self.repair_selection(project);
        // A removed rack invalidates a strip selection, never the whole console.
        self.sync_mixer(project);
        self.retain_decks(project);
        self.repair_rack_chain_focus(project);
        self.reconcile_focus(project);
        self.follow_selection(project);

        let position = &self.pattern_state().position;
        self.move_material_cursor(project, position.step(), position.voice());
        self.repair_mixer_slot(project);
        self.repair_macro_focus(project);
        self.repair_score_event(doc);
    }

    fn repair_selection(&mut self, project: &Project) {
        if self
            .subject
            .node
            .is_none_or(|id| project.node(id).is_none())
        {
            self.select_node(Selection::initial(project).node);
        }
        self.repair_scores(project);
        self.repair_bank(project);
        if project.rack_ref(self.subject.rack).is_none() {
            let fallback = self
                .arrange()
                .lane
                .and_then(|id| project.lane(id))
                .map_or_else(
                    || Selection::initial(project).rack,
                    |lane| RackRef::Rack(lane.rack),
                );
            self.select_rack(fallback);
        }
    }

    /// Activation and repair agree on the reader. The edit scope of a
    /// background Material Rack has no authority over the current selection.
    pub(super) fn reconcile_focus(&mut self, project: &Project) {
        let lane = match self.layout.focused().map(|deck| deck.kind) {
            Some(DeckKind::Arrange) => {
                let score = self.arrange();
                let block = score.placement.and_then(|id| score.block(project, id));
                let lane = block.as_ref().map(|b| b.lane).or(score.lane);
                if let Some(place) = block.as_ref().and_then(|b| b.as_play()) {
                    self.select_node(Some(place.node));
                }
                lane
            }
            Some(DeckKind::Pattern) => self.material_context(project).lane_id(),
            Some(DeckKind::Mixer) => {
                if let Some(rack) = self.focused_mixer_strip() {
                    self.select_rack(rack);
                }
                return;
            }
            _ => return,
        };
        if let Some(lane) = lane.and_then(|id| project.lane(id)) {
            self.select_rack(RackRef::Rack(lane.rack));
        }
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
                    .selection()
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
                    .selection()
                    .lane
                    .is_none_or(|id| project.lane(id).is_none())
            {
                self.select_lane(Some(lane));
            }
        }
        if clear_local {
            self.select_placement(None);
            self.set_pattern_scope(EditScope::Definition);
        } else if let Some((id, block)) = saved
            .placement
            .and_then(|id| project.block(id, None).map(|block| (id, block)))
        {
            if (redo && previous.block(id, None).is_none())
                || self
                    .selection()
                    .placement
                    .is_none_or(|id| project.block(id, None).is_none())
            {
                self.focus_block(block.lane, id, None);
                restored_focus = true;
            }
        }
        if project.rack_ref(saved.rack).is_some()
            && (project.rack_ref(self.selection().rack).is_none()
                || (redo && previous.rack_ref(saved.rack).is_none()))
        {
            self.select_rack(saved.rack);
        }
        restored_focus
    }

    /// The inspector target is always derived from the currently active object tile.
    pub fn detail(&self) -> Detail {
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

    pub(crate) fn navigation(&self, inspecting: bool) -> Navigation {
        Navigation {
            layout: self.layout.clone(),
            fallback_pattern_state: self.fallback_pattern_state.clone(),
            fallback_rack_ui: self.fallback_rack_ui,
            fallback_score_state: self.fallback_score_state.clone(),
            fallback_control_cursor: self.fallback_control_cursor,
            score_tile: self.score_tile,
            subject: self.subject,
            fallback_mixer: self.fallback_mixer,
            fallback_macros: self.fallback_macros,
            fallback_bank: self.fallback_bank.clone(),
            inspecting,
        }
    }

    pub(crate) fn restore_navigation(
        &mut self,
        n: Navigation,
        project: &Project,
    ) -> RestoredNavigation {
        let previous = self.selection();
        let old_step = self.arrange().step;
        let old_cursor = self.pattern_state().position.step();
        let old_scope = self.pattern_scope();
        self.subject = n.subject;
        self.score_tile = n.score_tile;
        self.fallback_mixer = n.fallback_mixer;
        self.fallback_macros = n.fallback_macros;
        self.fallback_bank = n.fallback_bank;
        self.layout = n.layout;
        self.repair_macro_focus(project);
        self.fallback_pattern_state = n.fallback_pattern_state;
        self.fallback_rack_ui = n.fallback_rack_ui;
        self.fallback_score_state = n.fallback_score_state;
        self.fallback_control_cursor = n.fallback_control_cursor;
        self.repair_selection(project);
        self.sync_pattern_selection();
        RestoredNavigation {
            moved: !previous.same_material(self.selection())
                || old_step != self.arrange().step
                || old_cursor != self.pattern_state().position.step()
                || old_scope != self.pattern_scope(),
            inspecting: n.inspecting,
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
    use crate::App;
    use crate::StudioCommand;
    use crate::{NodeBody, NoteEvent};

    #[test]
    fn two_material_tiles_keep_distinct_voice_cursors_on_the_same_chord() {
        let mut app = App::new_in_memory(Project::demo(), "voices.json".into()).unwrap();
        app.author(crate::MaterialEdit::CreateNode {
            name: Some("Two voices".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::midi(0, 60), NoteEvent::midi(0, 67)],
            },
        })
        .unwrap();
        let node = app.editor().workspace().selection().node().unwrap();
        app.view(crate::ViewOp::SelectNode { node }).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        let first = app.layout().focus();
        app.view(crate::WorkspaceOp::ToggleTilePin(first)).unwrap();
        app.view(crate::Cursor::Voice(usize::MAX)).unwrap();
        app.pointer_material(crate::pointer::MaterialOp::TogglePatternNote { step: 3, midi: 84 })
            .unwrap();
        app.view(crate::Cursor::Note { step: 0, voice: 1 }).unwrap();
        app.view(crate::WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Pattern),
        })
        .unwrap();
        let second = app.layout().focus();
        app.view(crate::Cursor::Voice(0)).unwrap();
        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let voice = |id| {
            let deck = frame.decks.iter().find(|deck| deck.id == id).unwrap();
            let DeckView::Pattern(pattern) = &deck.view else {
                panic!("expected Material Rack")
            };
            assert_eq!(pattern.node_id, Some(node));
            (pattern.selected_voice, pattern.pitch_viewport_locked)
        };
        assert_eq!(voice(first), (1, true));
        assert_eq!(voice(second), (0, false));
        app.view(crate::Cursor::Step(usize::MAX)).unwrap();
        assert_eq!(
            (
                app.editor().workspace().material_position().step(),
                app.editor().workspace().material_position().voice()
            ),
            (3, 0)
        );
    }

    #[test]
    fn replacing_a_document_keeps_host_geometry_but_drops_stale_selections() {
        let project = Project::demo();
        let mut workspace = Workspace::new(&project);
        workspace.select_at_cursor(&project);
        workspace.select_score_range(&project, super::super::ScoreRange::All);
        assert!(workspace.arrange().selection().has_multi_selection());
        workspace.update_bank_viewport(None, crate::view::BankCapacity::new(8, 8, 1, 1, 1, 0));
        workspace.pan_graph(&project, None, 4, 0, None);
        workspace.open_sample((1, 1, 1), 24_000, 120);
        workspace.reset_for_document(&Project::empty());
        assert_eq!(workspace.selection().node(), None);
        assert_eq!(workspace.selection().lane(), None);
        assert_eq!(workspace.selection().placement(), None);
        assert_eq!(workspace.selection().rack(), RackRef::Master);
        assert!(!workspace.arrange().selection().has_multi_selection());
        workspace.pan_bank_material(None, 9, None, isize::MAX);
        assert_eq!(workspace.bank().material_scroll(), 1);
    }
}

#[cfg(test)]
mod tile_selection_tests {
    use crate::layout::{DeckKind, DropZone, SplitAxis};
    use crate::pointer::{MaterialOp, WorkspaceOp};
    use crate::view::{AudioSnapshot, DeckView};
    use crate::StudioCommand;
    use crate::{App, NodeBody, NoteEvent, Project};

    #[test]
    fn pinned_twins_keep_their_own_marquee_through_docking_navigation_and_retargeting() {
        let mut app = App::new_in_memory(Project::demo(), "twins.json".into()).unwrap();
        app.author(crate::MaterialEdit::CreateNode {
            name: Some("Two bars".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::midi(0, 60), NoteEvent::midi(4, 64)],
            },
        })
        .unwrap();
        let node = app.editor().workspace().selection().node().unwrap();
        app.view(crate::ViewOp::SelectNode { node }).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        let first = app.layout().focus();
        app.view(WorkspaceOp::ToggleTilePin(first)).unwrap();
        let select = |app: &mut App, step| {
            app.pointer_material(MaterialOp::MarqueeSelectPatternNotes {
                start_step: step,
                end_step: step,
                min_midi: 0,
                max_midi: 127,
            })
            .unwrap();
        };
        select(&mut app, 0);
        app.view(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Pattern),
        })
        .unwrap();
        let second = app.layout().focus();
        assert_ne!(first, second);
        assert!(!app.editor().workspace().has_pattern_multi_selection());
        app.view(WorkspaceOp::ToggleTilePin(second)).unwrap();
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
        app.view(WorkspaceOp::FocusTile(first)).unwrap();
        assert_eq!(
            app.editor().workspace().pattern_selection().step_range,
            Some((0, 0))
        );
        let saved = app.editor().workspace().navigation(false);
        let project = app.document().project();
        let mut workspace = crate::WorkspaceController::new(project);
        workspace.restore_navigation(saved, project);
        let checkpoint = workspace.navigation(false);
        workspace.clear_pattern_selection();
        assert!(!workspace.has_pattern_multi_selection());
        workspace.restore_navigation(checkpoint, project);
        assert_eq!(
            workspace.pattern_selection(),
            app.editor().workspace().pattern_selection()
        );
        assert_eq!(projected(&app, second), vec![(4, 64)]);
        app.view(WorkspaceOp::DockTile {
            src: first,
            dst: second,
            zone: DropZone::Swap,
        })
        .unwrap();
        assert_eq!(projected(&app, first), vec![(4, 64)]);
        assert_eq!(projected(&app, second), vec![(0, 60)]);
        app.view(WorkspaceOp::SetTileKind {
            tile: second,
            kind: DeckKind::Mixer,
        })
        .unwrap();
        app.view(WorkspaceOp::SetTileKind {
            tile: second,
            kind: DeckKind::Pattern,
        })
        .unwrap();
        assert!(projected(&app, second).is_empty());
        assert_eq!(projected(&app, first), vec![(4, 64)]);
    }
}
