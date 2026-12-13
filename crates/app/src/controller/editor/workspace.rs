//! Encapsulated BSP workspace sub-controller, self-contained Lens state accessors,
//! and uniform [`FocusContext`] / [`HoverContext`] queries for cross-Lens coordination.

use crate::clipboard;
use crate::layout::{
    DeckKind, DeckState, Layout, MaterialEditScope, MaterialRackState, ScoreLensState, Target,
    TileId,
};
mod bank;
pub use bank::BankUiState;
pub(crate) use bank::{is_bank_material, BankSlot, BankTarget};
mod focus;
mod graph;
pub(crate) use graph::{GraphLensState, GraphPage, GraphPick, GraphZoom};
pub use graph::{GraphViewport, GraphWindow};
mod bloom;
mod macros;
pub use macros::MacroUiState;
pub(crate) mod mixer;
pub(crate) use bloom::Bloom;
pub use mixer::MixerUiState;
mod material;
pub use material::MaterialPosition;
pub(crate) use material::{MaterialPick, MaterialRange};
mod rack;
pub use rack::RackUiState;
pub(crate) use rack::{RackCheckpoint, ZoneChoice};
mod sample;
pub use sample::SampleDeckUiState;
pub(crate) use sample::{SampleSetting, SampleZoom, GRID_DIVISIONS};
mod score;
pub use score::{ArrangeSelection, ArrangeUiState};
pub(crate) use score::{PlacementVisit, ScoreRange};
mod subject;
pub use subject::MaterialContext;
mod tiles;
pub(in crate::controller) use tiles::{
    ChainEdit, ConfiguredLayout, EditFocus, EditResult, MaterialBinding, RackEdit, SampleFocus,
    SampleTrigger, TileUpdate, Visit, Visited,
};
mod viewport;
mod zoom;
use crate::EditScope;
use cadence_core::material::{Id, Project};
use cadence_core::mixer::RackRef;
use cadence_core::params::{EntityRef, ParamRef};
pub(crate) use focus::Navigation;
pub use focus::Selection;
use std::collections::HashSet;
pub(crate) use viewport::ViewportAnchors;
pub use zoom::{ListZoom, WHEEL_ZOOM_BASE_FACTOR};
pub(crate) use zoom::{Zoom, ZoomChange};

/// A destination within the addressed lens. The lens owns all bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cursor {
    /// Select a lane at the current musical time without leaving Follow.
    Lane(Id),
    BankSlot {
        lane: usize,
        slot: usize,
    },
    /// Place the editing cursor at an explicit song position.
    Score(Option<Id>, u32),
    Step(usize),
    Voice(usize),
    Note {
        step: usize,
        voice: usize,
    },
    Source(usize),
    Control(usize),
    Panel(usize),
    Mixer(crate::MixerSlot),
    Macro(usize),
    MacroBinding {
        index: u8,
        binding: Option<usize>,
    },
}

/// The session coordinates effects that outlive the cursor movement.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::controller) enum CursorEffect {
    Moved,
    LeaveFollow,
    ResetPickup,
    MixerSelected,
    MacroSelected(u8),
}

impl Workspace {
    /// Resolve the destination on the current lens. Only lane selection
    /// consumes the heard position. Independent score edits keep their own time.
    pub(super) fn move_cursor(
        &mut self,
        doc: &crate::Document,
        target: Cursor,
        heard: Option<u32>,
        controls: &[crate::Control],
    ) -> CursorEffect {
        let project = doc.project();
        match target {
            Cursor::BankSlot { lane, slot } => {
                if self
                    .focus_bank_slot(project, BankTarget::Slot { lane, slot })
                    .is_some()
                {
                    self.follow_selection(project);
                }
            }
            Cursor::Lane(lane) => {
                if project.lane(lane).is_none() {
                    return CursorEffect::Moved;
                }
                let step = match heard {
                    Some(time) if self.arrange().view == crate::ArrangeView::Placements => {
                        project.bar_map().snap_bar_down(u64::from(time)) as u32
                    }
                    Some(time) => time,
                    None => self.arrange().step,
                };
                self.anchor_score_selection(project, Some(lane), step);
                self.set_score_cursor(project, Some(lane), step);
            }
            Cursor::Score(lane, step) => self.set_score_cursor(project, lane, step),
            Cursor::Step(step) => {
                self.move_material_cursor(project, step, self.pattern_state().position.voice())
            }
            Cursor::Voice(voice) => {
                self.move_material_cursor(project, self.pattern_state().position.step(), voice)
            }
            Cursor::Note { step, voice } => self.move_material_cursor(project, step, voice),
            Cursor::Source(row) => self.select_source(project, row),
            Cursor::Control(row) => self.focus_control(controls, row),
            Cursor::Panel(slot) => {
                let rack = match self.detail() {
                    crate::Detail::Rack(RackRef::Rack(id)) if project.voice_rack(id).is_some() => {
                        Some(id)
                    }
                    _ => self.selection().voice_rack(project),
                };
                if let Some(id) = rack {
                    self.select_panel_slot(project, id, slot);
                    return CursorEffect::ResetPickup;
                }
            }
            Cursor::Mixer(slot) => {
                self.select_mixer_slot(project, slot);
                return CursorEffect::MixerSelected;
            }
            Cursor::MacroBinding { index, binding } => {
                self.focus_macro(project, index.into(), binding)
            }
            Cursor::Macro(slot) => {
                self.focus_macro(project, slot, None);
                return CursorEffect::MacroSelected(self.macros().slot());
            }
        }
        if matches!(target, Cursor::Lane(_) | Cursor::Score(..)) {
            self.repair_score_event(doc);
            self.follow_selection(project);
        }
        if matches!(target, Cursor::Score(..)) {
            CursorEffect::LeaveFollow
        } else {
            CursorEffect::Moved
        }
    }
}

/// Uniform semantic focus coordinate reported by the active Lens so `Follow`/`Pin`,
/// `Uses N` cross-highlighting, `Compare`, and global verbs compose without deck ladders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusContext {
    pub tile: Option<TileId>,
    pub kind: Option<DeckKind>,
    pub visit: Option<Id>,
    pub lane: Option<Id>,
    pub placement: Option<Id>,
    pub entity: Option<EntityRef>,
    pub param: Option<ParamRef>,
    pub step: Option<u32>,
    pub musical_scope: MaterialEditScope,
}

/// Uniform semantic hover coordinate derived from the pointer's active hover target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoverContext {
    pub tile: Option<TileId>,
    pub kind: Option<DeckKind>,
    pub visit: Option<Id>,
    pub lane: Option<Id>,
    pub placement: Option<Id>,
    pub entity: Option<EntityRef>,
    pub param: Option<ParamRef>,
    pub step: Option<u32>,
}

/// Root BSP workspace sub-controller owned by [`crate::App`].
///
/// Each tiled Lens leaf in `layout` directly owns its own [`DeckState`] (`RackUiState`,
/// `MaterialRackState`, `ScoreLensState`, cursors, zoom, scroll, and local edit scope).
/// Switching focus changes only `layout.focus` — never stashing or repacking global fields.
pub struct Workspace {
    layout: Layout,
    back: Vec<Navigation>,
    subject: focus::Subject,
    score_tile: Option<TileId>,
    score_cache: score::ScoreCache,
    fallback_bank: BankUiState,
    fallback_macros: MacroUiState,
    fallback_sample: SampleDeckUiState,
    hover: viewport::HoverState,
    clipboard: Option<clipboard::Clip>,
    fallback_rack_ui: rack::DetachedRack,
    fallback_pattern_state: DeckState,
    fallback_score_state: ScoreLensState,
    fallback_graph: GraphLensState,
    fallback_mixer: MixerUiState,
    fallback_control_cursor: usize,
}

impl Workspace {
    pub(crate) fn new(project: &cadence_core::material::Project) -> Self {
        let selection = Selection::initial(project);
        let mut layout = selection.layout();
        let score_tile = layout.find_kind(DeckKind::Arrange);
        if let Some(deck) = score_tile.and_then(|id| layout.deck_mut(id)) {
            deck.state.score.position = ArrangeUiState::new(selection.lane());
        }
        Self {
            layout,
            score_tile,
            score_cache: Default::default(),
            fallback_bank: BankUiState::new(selection.node()),
            fallback_macros: MacroUiState::default(),
            fallback_sample: SampleDeckUiState::default(),
            hover: Default::default(),
            subject: selection.subject(),
            back: Vec::new(),
            clipboard: None,
            fallback_rack_ui: Default::default(),
            fallback_pattern_state: DeckState::default(),
            fallback_score_state: ScoreLensState::default(),
            fallback_graph: Default::default(),
            fallback_mixer: Default::default(),
            fallback_control_cursor: 0,
        }
    }

    pub(crate) fn on_placements(&self) -> bool {
        self.arrange_canvas_focused() && self.arrange().view == crate::ArrangeView::Placements
    }

    pub(super) fn copy(&mut self, clip: clipboard::Clip) {
        if let clipboard::Clip::NotesBox { anchor_midi, .. } = &clip {
            self.set_paste_anchor(*anchor_midi);
        }
        self.clipboard = Some(clip);
    }

    pub(crate) fn copied_material(&self) -> Option<clipboard::Clip> {
        self.clipboard.clone()
    }

    /// Drop document-bound cursor identities and cached waveforms together. Geometry
    /// reported by the host and the user's choice of map and Score mode remain valid.
    pub(crate) fn reset_for_document(&mut self, project: &cadence_core::material::Project) {
        let mut next = Self::new(project);
        next.score_state_mut().position.view = self.arrange().view;
        next.change_graph_mode(self.graph().mode());
        next.fallback_bank = self.bank().reset_for_document(next.subject.node());
        next.fallback_macros = self.macros().reset_for_document();
        // Only self-contained material can safely cross documents; placement
        // references belong to the originating project.
        if !matches!(
            self.clipboard.as_ref(),
            Some(clipboard::Clip::Placement(_) | clipboard::Clip::Placements { .. })
        ) {
            next.clipboard = self.clipboard.take();
        }
        *self = next;
    }

    /// Viewport gestures can target an unfocused sibling without changing
    /// keyboard focus. Non-pointer commands use the active lens.
    fn lens_id(&self, kind: DeckKind, tile: Option<TileId>) -> Option<TileId> {
        match tile {
            Some(id) => self.layout.deck(id).filter(|d| d.kind == kind).map(|_| id),
            None => self.layout.active_tile_id_for_kind(kind),
        }
    }
    pub(crate) fn lens_at(
        &self,
        kind: DeckKind,
        tile: Option<TileId>,
    ) -> Option<&crate::layout::Deck> {
        self.layout.deck(self.lens_id(kind, tile)?)
    }

    /// The material cursor, scope and scroll belong to the active Pattern tile.
    pub fn material_position(&self) -> &MaterialPosition {
        &self.pattern_state().position
    }

    pub fn pattern_state(&self) -> &DeckState {
        self.pattern_at(None)
    }
    fn pattern_state_mut(&mut self) -> &mut DeckState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Pattern)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_pattern_state, |deck| &mut deck.state)
    }
    pub(crate) fn pattern_at(&self, tile: Option<TileId>) -> &DeckState {
        self.lens_at(DeckKind::Pattern, tile)
            .map_or(&self.fallback_pattern_state, |d| &d.state)
    }
    fn material_viewport_mut(&mut self, tile: Option<TileId>) -> Option<&mut DeckState> {
        let Some(id) = tile else {
            return Some(self.pattern_state_mut());
        };
        self.layout
            .deck_mut(id)
            .filter(|deck| deck.kind == DeckKind::Pattern)
            .map(|deck| &mut deck.state)
    }
    /// Authoritative [`MaterialRackState`] for the active Material Rack tile.
    pub(crate) fn material_state(&self) -> &MaterialRackState {
        &self.pattern_state().material
    }

    /// Mutable [`MaterialRackState`] for the active Material Rack tile.
    fn material_state_mut(&mut self) -> &mut MaterialRackState {
        &mut self.pattern_state_mut().material
    }

    /// Authoritative [`EditScope`] for the active Material Rack tile.
    pub fn pattern_scope(&self) -> EditScope {
        self.material_state().step_scope()
    }

    pub(crate) fn set_pattern_scope(&mut self, scope: EditScope) {
        let state = self.pattern_state_mut();
        match scope {
            EditScope::Placement(pid) => {
                state.set_material_scope(MaterialEditScope::PlacementLocal(pid))
            }
            EditScope::Definition if state.material.edit_scope.local_placement().is_some() => {
                state.set_material_scope(MaterialEditScope::SharedSource);
            }
            EditScope::Definition => {}
        }
    }

    /// Authoritative control-row cursor for the active object/rack tile.
    pub fn control_cursor(&self) -> usize {
        self.layout
            .active_object_tile_id()
            .and_then(|id| self.layout.deck(id))
            .map_or(self.fallback_control_cursor, |d| d.state.control_cursor)
    }

    /// Update the active object/rack tile's control-row cursor.
    pub(super) fn focus_control(&mut self, controls: &[crate::Control], requested: usize) {
        self.set_control_cursor(requested.min(controls.len().saturating_sub(1)));
    }

    fn reset_control_cursor(&mut self) {
        self.set_control_cursor(0);
    }

    fn set_control_cursor(&mut self, cursor: usize) {
        if let Some(id) = self.layout.active_object_tile_id() {
            if let Some(deck) = self.layout.deck_mut(id) {
                deck.state.control_cursor = cursor;
                return;
            }
        }
        self.fallback_control_cursor = cursor;
    }
}

impl Workspace {
    /// Uniform semantic focus coordinate across the active Lens.
    pub(crate) fn focus_context(
        &self,
        project: &Project,
        param: Option<crate::ParamRef>,
    ) -> FocusContext {
        let tile_id = self.layout.focus();
        let tile = self.layout.tile(tile_id);
        let kind = tile.map(|t| t.deck.kind);
        let material = tile
            .filter(|t| t.deck.kind == DeckKind::Pattern)
            .map(|t| t.deck.state.material);
        let (visit, lane, placement) = match material {
            Some(m) => match m.occurrence {
                Some(at) => (at.visit, Some(at.lane), Some(at.placement)),
                None => (None, None, m.edit_scope.local_placement()),
            },
            None => (
                project
                    .instance_at(u64::from(self.arrange().step))
                    .map(|(v, _)| v.id),
                self.selection().lane(),
                self.selection().placement(),
            ),
        };
        let entity = match tile.map(|t| (t.deck.kind, t.deck.target)) {
            Some((DeckKind::Pattern, Target::Node(id))) => Some(EntityRef::Node(id)),
            Some((DeckKind::Pattern, _)) => self.selection().node().map(EntityRef::Node),
            Some((DeckKind::Rack, Target::Rack(r))) => Some(EntityRef::Rack(r)),
            Some((DeckKind::Rack | DeckKind::Mixer, _)) => {
                Some(EntityRef::Rack(self.selection().rack()))
            }
            Some((DeckKind::Arrange, _)) => placement
                .map(EntityRef::Placement)
                .or_else(|| lane.map(EntityRef::Lane)),
            Some((DeckKind::Orbit, Target::Orbit(inst_opt))) => {
                placement.map(EntityRef::Placement).or_else(|| {
                    inst_opt
                        .or_else(|| self.active_orbit_instance_id(project))
                        .and_then(|id| project.instance(id))
                        .map(|p| EntityRef::Section(p.section))
                })
            }
            Some((DeckKind::Effect, Target::Effect(id))) => Some(EntityRef::Effect(id)),
            Some((DeckKind::Macros, _)) => Some(EntityRef::Macro(self.macros().slot())),
            _ => self.selection().node().map(EntityRef::Node),
        };
        let step = match kind {
            Some(DeckKind::Pattern) => material.and_then(|m| m.occurrence).map(|at| at.song_step),
            _ => Some(self.arrange().step),
        };
        let musical_scope = material.map_or_else(MaterialEditScope::default, |m| m.edit_scope);
        FocusContext {
            tile: Some(tile_id),
            kind,
            visit,
            lane,
            placement,
            entity,
            param,
            step,
            musical_scope,
        }
    }

    /// Uniform semantic hover coordinate derived from the active pointer hover state.
    pub fn hover_context(&self, project: &Project) -> HoverContext {
        use crate::pointer::HoveredEntity;
        let Some(hov) = self.hovered_context() else {
            return HoverContext::default();
        };
        let mut ctx = HoverContext {
            tile: hov.tile,
            kind: hov.deck,
            visit: project
                .instance_at(u64::from(self.arrange().step))
                .map(|(v, _)| v.id),
            lane: None,
            placement: None,
            entity: None,
            param: hov.param,
            step: None,
        };
        match hov.entity {
            Some(HoveredEntity::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }) => {
                ctx.lane = Some(lane_id);
                ctx.placement = Some(placement_id);
                ctx.entity = Some(EntityRef::Placement(placement_id));
                ctx.step = Some(start_step);
            }
            Some(HoveredEntity::OrbitPlacement(at)) => {
                ctx.visit = at.visit;
                ctx.lane = Some(at.lane);
                ctx.placement = Some(at.placement);
                ctx.entity = Some(EntityRef::Placement(at.placement));
                ctx.step = Some(at.song_step);
            }
            Some(HoveredEntity::ArrangeLane { lane_id }) => {
                ctx.lane = Some(lane_id);
                ctx.entity = Some(EntityRef::Lane(lane_id));
            }
            Some(HoveredEntity::ArrangeSection { instance_id }) => {
                ctx.visit = Some(instance_id);
                ctx.entity = project
                    .instance(instance_id)
                    .map(|i| EntityRef::Section(i.section))
                    .or(Some(EntityRef::Instance(instance_id)));
            }
            Some(HoveredEntity::ArrangeStep { step }) => {
                ctx.step = Some(step);
            }
            Some(HoveredEntity::PatternNote { node_id, step, .. })
            | Some(HoveredEntity::PatternStep { node_id, step }) => {
                ctx.entity = Some(EntityRef::Node(node_id));
                ctx.step = Some(step as u32);
            }
            Some(HoveredEntity::PatternSource { node_id }) => {
                ctx.entity = Some(EntityRef::Node(node_id));
            }
            Some(HoveredEntity::RackModule {
                rack_id,
                zone_id,
                module_id,
                ..
            }) => {
                ctx.entity = Some(EntityRef::Module {
                    rack: rack_id,
                    zone: zone_id,
                    module: module_id,
                });
            }
            Some(HoveredEntity::RackZone {
                rack_id, zone_id, ..
            }) => {
                ctx.entity = Some(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                });
            }
            Some(HoveredEntity::RackCable {
                rack_id,
                zone_id,
                cable_id,
            }) => {
                ctx.entity = Some(EntityRef::Cable {
                    rack: rack_id,
                    zone: zone_id,
                    cable: cable_id,
                });
            }
            Some(HoveredEntity::Effect { device_id, .. }) => {
                ctx.entity = Some(EntityRef::Effect(device_id));
            }
            Some(HoveredEntity::MixerRack { rack, .. }) => {
                ctx.entity = Some(EntityRef::Rack(rack));
            }
            Some(HoveredEntity::MacroSlot { index, .. }) => {
                ctx.entity = Some(EntityRef::Macro(index));
            }
            _ => {}
        }
        ctx
    }

    /// Count distinct uses, preserving the first audible position when a rest
    /// splits a placement inside the same visit.
    pub(crate) fn material_uses(
        project: &Project,
        node: Id,
    ) -> Vec<crate::layout::MaterialOccurrence> {
        let sheets = project.sheets();
        let mut index = MaterialUses::new(project, node);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for lane in &project.lanes {
            for played in sheets.lane(lane.id) {
                index.for_each(played, |visit, span| {
                    if seen.insert((lane.id, visit, played.id())) {
                        out.push(crate::layout::MaterialOccurrence {
                            lane: lane.id,
                            visit,
                            placement: played.id(),
                            song_step: span.start,
                        });
                    }
                });
            }
        }
        out
    }

    /// Active Material node whose consuming placements should cross-highlight on the Score Lens.
    pub(crate) fn active_material_highlight_node(&self, project: &Project) -> Option<Id> {
        if let Some(EntityRef::Node(id)) = self.hover_context(project).entity {
            if project.node(id).is_some() {
                return Some(id);
            }
        }
        let pat_tile = self.layout.active_tile_id_for_kind(DeckKind::Pattern)?;
        match self.layout.deck(pat_tile)?.target {
            Target::Node(id) if project.node(id).is_some() => Some(id),
            _ => self
                .selection()
                .node()
                .filter(|&id| project.node(id).is_some()),
        }
    }
}

/// Partition visible material at conductor boundaries without splitting
/// authored blocks or their drag handles. Cache each graph walk for the query.
pub(crate) struct MaterialUses<'a> {
    project: &'a Project,
    node: Id,
    cuts: Vec<u32>,
    cache: std::collections::HashMap<(Id, Option<cadence_core::material::NodeOverrideScope>), bool>,
}

impl<'a> MaterialUses<'a> {
    pub(crate) fn new(project: &'a Project, node: Id) -> Self {
        let mut cuts: Vec<_> = project
            .placed_sections()
            .flat_map(|(inst, section)| {
                [
                    inst.start_step,
                    inst.start_step.saturating_add(section.length_steps),
                ]
            })
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        Self {
            project,
            node,
            cuts,
            cache: Default::default(),
        }
    }

    fn for_each(
        &mut self,
        played: &cadence_core::material::Played<'_>,
        mut record: impl FnMut(Option<Id>, std::ops::Range<u32>),
    ) {
        use cadence_core::material::{ConductorAnchor, ContextMode};
        let Some(place) = played.as_play() else {
            return;
        };
        let project = self.project;
        let mut start = played.from;
        let i = self.cuts.partition_point(|&step| step <= start);
        let j = if place.context == ContextMode::Follow {
            self.cuts.partition_point(|&step| step < played.until)
        } else {
            i
        };
        for end in self.cuts[i..j]
            .iter()
            .copied()
            .chain(std::iter::once(played.until))
        {
            let anchor = project.conductor_owner(u64::from(start), place.context, played.instance);
            let scope = project.override_scope_for(anchor);
            let used = self.cache.entry((place.node, scope)).or_insert_with(|| {
                project.resolve_node_override(scope, self.node).0 == self.node
                    && project.contains_material(place.node, self.node, scope)
            });
            if *used {
                let visit = played
                    .instance
                    .or(match anchor {
                        ConductorAnchor::Instance(v) => Some(v),
                        ConductorAnchor::Song => None,
                    })
                    .map(|at| at.id);
                record(visit, start..end);
            }
            start = end;
        }
    }

    pub(crate) fn ranges(
        &mut self,
        played: &cadence_core::material::Played<'_>,
    ) -> Vec<std::ops::Range<u32>> {
        let mut spans: Vec<std::ops::Range<u32>> = Vec::new();
        self.for_each(played, |_, span| {
            if let Some(prev) = spans.last_mut().filter(|prev| prev.end == span.start) {
                prev.end = span.end;
            } else {
                spans.push(span);
            }
        });
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{SplitAxis, WorkspacePreset};
    use crate::pointer::{HoveredContext, HoveredEntity};
    use crate::App;
    use crate::RackTab;
    use crate::StudioCommand;
    use cadence_core::material::{Edit, Node, NodeBody, Project, TransformOp};
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    #[test]
    fn same_rack_pinned_siblings_keep_independent_panel_and_patchbay_tabs() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.cadence")).unwrap();
        app.view(crate::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::SoundDesign,
        ))
        .unwrap();
        let first_tile = app
            .layout()
            .find_kind(DeckKind::Rack)
            .expect("initial rack tile");
        app.view(crate::pointer::WorkspaceOp::FocusTile(first_tile))
            .unwrap();
        app.view(crate::WorkspaceOp::ToggleTilePin(app.layout().focus()))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();

        // Open a second sibling tile targeting the exact same Voice Rack.
        app.view(crate::WorkspaceOp::SplitTile {
            tile: first_tile,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Rack),
        })
        .unwrap();
        let second_tile = app.layout().focus();
        app.view(crate::pointer::WorkspaceOp::FocusTile(second_tile))
            .unwrap();
        app.view(crate::WorkspaceOp::ToggleTilePin(app.layout().focus()))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();

        // Both tiles project simultaneously with independent tabs and zero stashing.
        let snap = AudioSnapshot::default();
        let view = app.frame_view(&snap, "");
        let tab_of = |tid: TileId| {
            view.decks
                .iter()
                .find(|d| d.id == tid)
                .and_then(|d| match &d.view {
                    crate::view::DeckView::Rack(r) => match &r.visual {
                        crate::view::RackLensVisualView::Voice(v) => Some(v.active_tab),
                        _ => None,
                    },
                    _ => None,
                })
        };
        assert_eq!(tab_of(first_tile), Some(RackTab::Patchbay));
        assert_eq!(tab_of(second_tile), Some(RackTab::Panel));
    }

    #[test]
    fn focus_hover_and_material_uses_track_upstream_dag_placements() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.cadence")).unwrap();
        let base_id = app.document().project().lanes[0].placements[0].node;
        let derived_id = 999_001;
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::PutNode {
                node: Node {
                    id: derived_id,
                    name: Some("Derived Shift".into()),
                    body: NodeBody::Apply {
                        op: TransformOp::Shift { steps: 2 },
                        main: base_id,
                        side: vec![],
                        bypassed: false,
                    },
                },
            },
        })
        .unwrap();

        assert!(app.document().project().derives_from(derived_id, base_id));
        assert!(!app.document().project().derives_from(base_id, derived_id));

        let uses = crate::WorkspaceController::material_uses(app.document().project(), base_id);
        let first_pl = app.document().project().lanes[0].placements[0].id;
        assert!(uses.iter().any(|at| at.placement == first_pl));

        // Hovering a Material source reports EntityRef::Node(base_id) in HoverContext.
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            HoveredContext {
                cursor_pos: [0.0, 0.0],
                tile: Some(app.layout().focus()),
                deck: Some(DeckKind::Pattern),
                entity: Some(HoveredEntity::PatternSource { node_id: base_id }),
                param: None,
                radial_target: None,
            },
        ));
        assert_eq!(
            app.editor()
                .workspace()
                .hover_context(app.document().project())
                .entity,
            Some(EntityRef::Node(base_id))
        );
        assert_eq!(
            app.editor()
                .workspace()
                .active_material_highlight_node(app.document().project()),
            Some(base_id)
        );
        assert_eq!(
            app.controls().focus_context().tile,
            Some(app.layout().focus())
        );
    }
    #[test]
    fn song_level_material_uses_follow_the_visits_where_the_source_is_heard() {
        use cadence_core::material::{Node, Placement, Section, SectionInstance};
        let mut project = Project::demo();
        let source = project.nodes[0].id;
        let alternate = project
            .nodes
            .iter()
            .find(|n| n.id != source && matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        let lane = project.lanes[0].id;
        for lane in &mut project.lanes {
            lane.placements.clear();
        }
        project.lanes[0]
            .placements
            .push(Placement::new(9000, source, 0, 64));
        project.sections = vec![Section::new(9001, "A", 32)];
        let mut second = SectionInstance::new(9003, 9001, 32);
        let replacement = 9004;
        project.nodes.push(Node::named(
            replacement,
            "Second",
            project.node(alternate).unwrap().body.clone(),
        ));
        second.node_overrides.push((source, replacement));
        project.instances = vec![SectionInstance::new(9002, 9001, 0), second];
        let app = App::new_in_memory(project, "uses.json".into()).unwrap();
        let uses = crate::WorkspaceController::material_uses(app.document().project(), replacement);
        assert_eq!(uses.len(), 1);
        assert_eq!(
            (uses[0].visit, uses[0].lane, uses[0].song_step),
            (Some(9003), lane, 32)
        );
        let sheets = app.document().project().sheets();
        let span = &sheets.lane(lane)[0];
        assert_eq!(
            MaterialUses::new(app.document().project(), source).ranges(span),
            vec![0..32]
        );
        assert_eq!(
            MaterialUses::new(app.document().project(), replacement).ranges(span),
            vec![32..64]
        );
    }
}
