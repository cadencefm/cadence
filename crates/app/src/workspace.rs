//! Encapsulated BSP workspace sub-controller, self-contained Lens state accessors,
//! and uniform [`FocusContext`] / [`HoverContext`] queries for cross-Lens coordination.

use crate::clipboard;
use crate::layout::{
    DeckKind, DeckState, Layout, MaterialEditScope, MaterialRackState, ScoreLensState, Target,
    TileId,
};
mod focus;
mod tiles;
mod viewport;
mod zoom;
use crate::state::{ArrangeUiState, RackUiState, SampleDeckUiState, ViewState};
use crate::{App, EditScope};
use cadence_core::material::{Edit, Id, NodeBody};
use cadence_core::mixer::RackRef;
use cadence_core::params::{EntityRef, ParamRef};
pub(crate) use focus::{Navigation, Selection};
use std::collections::HashSet;
pub(crate) use viewport::ViewportAnchors;
pub use zoom::WHEEL_ZOOM_BASE_FACTOR;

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
pub(crate) struct Workspace {
    layout: Layout,
    back: Vec<Navigation>,
    selection: Selection,
    arrange: ArrangeUiState,
    fallback_sample: SampleDeckUiState,
    view: ViewState,
    pub(crate) clipboard: Option<clipboard::Clip>,
    pub(crate) last_edit: Option<Vec<Edit>>,
    fallback_rack_ui: RackUiState,
    fallback_pattern_state: DeckState,
    fallback_score_state: ScoreLensState,
    fallback_graph: crate::layout::GraphLensState,
    fallback_control_cursor: usize,
}

impl Workspace {
    pub(crate) fn new(project: &cadence_core::material::Project) -> Self {
        let selection = Selection::initial(project);
        Self {
            layout: selection.layout(),
            arrange: ArrangeUiState::new(selection.lane()),
            fallback_sample: SampleDeckUiState::default(),
            view: ViewState::default(),
            selection,
            back: Vec::new(),
            clipboard: None,
            last_edit: None,
            fallback_rack_ui: RackUiState::default(),
            fallback_pattern_state: DeckState::default(),
            fallback_score_state: ScoreLensState::default(),
            fallback_graph: Default::default(),
            fallback_control_cursor: 0,
        }
    }

    /// Authoritative [`RackUiState`] for the active Sound Rack tile (or fallback when no Rack tile is open).
    pub(crate) fn rack_ui(&self) -> &RackUiState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Rack)
            .and_then(|id| self.layout.deck(id))
            .map_or(&self.fallback_rack_ui, |d| &d.state.rack)
    }

    /// Mutable [`RackUiState`] for the active Sound Rack tile (or fallback when no Rack tile is open).
    pub(crate) fn rack_ui_mut(&mut self) -> &mut RackUiState {
        if let Some(id) = self.layout.active_tile_id_for_kind(DeckKind::Rack) {
            if let Some(deck) = self.layout.deck_mut(id) {
                return &mut deck.state.rack;
            }
        }
        &mut self.fallback_rack_ui
    }

    /// Resolve the addressed lens and its own voice patch together. A stale
    /// pointer tile cannot redirect a gesture to the focused Rack.
    pub(crate) fn voice_viewport_mut<'a>(
        &'a mut self,
        project: &'a cadence_core::material::Project,
        tile: Option<TileId>,
    ) -> Option<(&'a cadence_core::rack::RackPatch, &'a mut RackUiState)> {
        let id = tile.or_else(|| self.layout.active_tile_id_for_kind(DeckKind::Rack))?;
        let deck = self
            .layout
            .deck_mut(id)
            .filter(|deck| deck.kind == DeckKind::Rack)?;
        let target = match deck.target {
            Target::Rack(target) => target,
            Target::Song => self.selection.rack(),
            _ => return None,
        };
        let RackRef::Rack(rack) = target else {
            return None;
        };
        let patch = project.voice_rack(rack)?.voice_patch()?;
        Some((patch, &mut deck.state.rack))
    }

    /// Resolve the focused instance first, then another instance of this rack.
    /// Never borrow the inline stage of an unrelated tile.
    pub(crate) fn rack_ui_for_target(&self, rack: RackRef) -> Option<&RackUiState> {
        let target = Target::Rack(rack);
        self.layout
            .focused()
            .filter(|deck| deck.kind == DeckKind::Rack && deck.target == target)
            .or_else(|| {
                self.layout
                    .find(DeckKind::Rack, target)
                    .and_then(|id| self.layout.deck(id))
            })
            .map(|deck| &deck.state.rack)
    }

    pub(crate) fn rack_ui_for_rack(&self, rack_id: Id) -> &RackUiState {
        self.rack_ui_for_target(RackRef::Rack(rack_id))
            .unwrap_or_else(|| self.rack_ui())
    }

    pub(crate) fn select_rack_chain_stage(
        &mut self,
        project: &cadence_core::material::Project,
        rack: RackRef,
        stage: crate::RackChainFocus,
    ) -> bool {
        let Some(owner) = project.rack_ref(rack) else {
            return false;
        };
        let Some(tile) = self.layout.active_tile_id_for_kind(DeckKind::Rack) else {
            return false;
        };
        self.layout
            .deck_mut(tile)
            .filter(|deck| deck.target == Target::Rack(rack))
            .is_some_and(|deck| deck.state.rack.select_chain_stage(owner, stage))
    }

    pub(crate) fn repair_rack_chain_focus(&mut self, project: &cadence_core::material::Project) {
        self.layout.repair_rack_chain_focus(project);
    }

    /// Mutable [`RackUiState`] for a specific Voice Rack ID.
    pub(crate) fn rack_ui_mut_for_rack(&mut self, rack_id: Id) -> &mut RackUiState {
        let target = Target::Rack(RackRef::Rack(rack_id));
        let tile_id = if self
            .layout
            .focused()
            .is_some_and(|d| d.kind == DeckKind::Rack && d.target == target)
        {
            Some(self.layout.focus())
        } else {
            self.layout
                .find(DeckKind::Rack, target)
                .or_else(|| self.layout.active_tile_id_for_kind(DeckKind::Rack))
        };
        if let Some(id) = tile_id {
            if let Some(deck) = self.layout.deck_mut(id) {
                return &mut deck.state.rack;
            }
        }
        &mut self.fallback_rack_ui
    }

    /// Drop document-bound cursor identities and cached waveforms together. Geometry
    /// reported by the host and the user's choice of map and Score mode remain valid.
    pub(crate) fn reset_for_document(&mut self, project: &cadence_core::material::Project) {
        let mut next = Self::new(project);
        next.arrange.view = self.arrange.view;
        next.fallback_graph.set_mode(self.graph().mode());
        next.view.mixer_page_size = self.view.mixer_page_size;
        next.view.mixer_detail_rows = self.view.mixer_detail_rows;
        next.view.bank_lane_rows = self.view.bank_lane_rows;
        next.view.bank_material_rows = self.view.bank_material_rows;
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
    pub(crate) fn graph(&self) -> &crate::layout::GraphLensState {
        self.graph_at(None)
    }
    pub(crate) fn graph_mut(&mut self) -> &mut crate::layout::GraphLensState {
        self.graph_at_mut(None)
    }
    pub(crate) fn graph_at(&self, tile: Option<TileId>) -> &crate::layout::GraphLensState {
        self.lens_at(DeckKind::Graph, tile)
            .map_or(&self.fallback_graph, |deck| &deck.state.graph)
    }
    pub(crate) fn graph_at_mut(
        &mut self,
        tile: Option<TileId>,
    ) -> &mut crate::layout::GraphLensState {
        self.lens_id(DeckKind::Graph, tile)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_graph, |deck| &mut deck.state.graph)
    }
    pub(crate) fn sample(&self) -> &SampleDeckUiState {
        self.sample_at(None)
    }
    pub(crate) fn sample_mut(&mut self) -> &mut SampleDeckUiState {
        self.sample_at_mut(None)
    }
    pub(crate) fn sample_at(&self, tile: Option<TileId>) -> &SampleDeckUiState {
        self.lens_at(DeckKind::Sample, tile)
            .map_or(&self.fallback_sample, |deck| &deck.state.sample)
    }
    pub(crate) fn sample_at_mut(&mut self, tile: Option<TileId>) -> &mut SampleDeckUiState {
        self.lens_id(DeckKind::Sample, tile)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_sample, |deck| &mut deck.state.sample)
    }
    pub(crate) fn arrange(&self) -> &ArrangeUiState {
        &self.arrange
    }
    pub(crate) fn arrange_mut(&mut self) -> &mut ArrangeUiState {
        &mut self.arrange
    }
    pub(crate) fn view(&self) -> &ViewState {
        &self.view
    }
    pub(crate) fn view_mut(&mut self) -> &mut ViewState {
        &mut self.view
    }

    /// The material cursor, scope and scroll belong to the active Pattern tile.
    pub(crate) fn pattern_state(&self) -> &DeckState {
        self.pattern_at(None)
    }
    pub(crate) fn pattern_state_mut(&mut self) -> &mut DeckState {
        self.pattern_at_mut(None)
    }
    pub(crate) fn pattern_at(&self, tile: Option<TileId>) -> &DeckState {
        self.lens_at(DeckKind::Pattern, tile)
            .map_or(&self.fallback_pattern_state, |d| &d.state)
    }
    pub(crate) fn pattern_at_mut(&mut self, tile: Option<TileId>) -> &mut DeckState {
        self.lens_id(DeckKind::Pattern, tile)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_pattern_state, |d| &mut d.state)
    }
    /// Authoritative [`MaterialRackState`] for the active Material Rack tile.
    pub(crate) fn material_state(&self) -> &MaterialRackState {
        &self.pattern_state().material
    }

    /// Mutable [`MaterialRackState`] for the active Material Rack tile.
    pub(crate) fn material_state_mut(&mut self) -> &mut MaterialRackState {
        &mut self.pattern_state_mut().material
    }

    /// Mutable [`MaterialRackState`] for a specific `TileId`.
    pub(crate) fn material_state_for_tile_mut(
        &mut self,
        tile_id: TileId,
    ) -> Option<&mut MaterialRackState> {
        self.layout
            .deck_mut(tile_id)
            .filter(|d| d.kind == DeckKind::Pattern)
            .map(|d| &mut d.state.material)
    }

    pub(crate) fn score_state(&self) -> &ScoreLensState {
        self.score_at(None)
    }
    pub(crate) fn score_state_mut(&mut self) -> &mut ScoreLensState {
        self.score_at_mut(None)
    }
    pub(crate) fn score_at(&self, tile: Option<TileId>) -> &ScoreLensState {
        self.lens_at(DeckKind::Arrange, tile)
            .map_or(&self.fallback_score_state, |deck| &deck.state.score)
    }
    pub(crate) fn score_at_mut(&mut self, tile: Option<TileId>) -> &mut ScoreLensState {
        self.lens_id(DeckKind::Arrange, tile)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_score_state, |deck| &mut deck.state.score)
    }

    /// Authoritative [`EditScope`] for the active Material Rack tile.
    pub(crate) fn pattern_scope(&self) -> EditScope {
        self.material_state()
            .edit_scope
            .local_placement()
            .map_or(EditScope::Definition, EditScope::Placement)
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

    pub(crate) fn pattern_selection(&self) -> &crate::selection::PatternSelection {
        self.pattern_state().pattern_selection()
    }

    pub(crate) fn pattern_selection_mut(&mut self) -> &mut crate::selection::PatternSelection {
        self.pattern_state_mut().pattern_selection_mut()
    }

    /// Authoritative control-row cursor for the active object/rack tile.
    pub(crate) fn control_cursor(&self) -> usize {
        self.layout
            .active_object_tile_id()
            .and_then(|id| self.layout.deck(id))
            .map_or(self.fallback_control_cursor, |d| d.state.control_cursor)
    }

    /// Update the active object/rack tile's control-row cursor.
    pub(crate) fn set_control_cursor(&mut self, cursor: usize) {
        if let Some(id) = self.layout.active_object_tile_id() {
            if let Some(deck) = self.layout.deck_mut(id) {
                deck.state.control_cursor = cursor;
                return;
            }
        }
        self.fallback_control_cursor = cursor;
    }

    /// Keep an unpinned focused `Pattern` tile's `Target::Node` synchronized when `selected_node`
    /// changes without touching pinned tiles.
    pub(crate) fn sync_unpinned_focused_pattern_target(&mut self, node_id: Id) {
        let focus = self.layout.focus();
        if !self.layout.is_pinned(focus) {
            if let Some(deck) = self.layout.focused_mut() {
                if deck.kind == DeckKind::Pattern {
                    deck.target = Target::Node(node_id);
                }
            }
        }
    }
}

impl App {
    /// Uniform semantic focus coordinate across the active Lens.
    pub fn focus_context(&self) -> FocusContext {
        let tile_id = self.workspace.layout.focus();
        let tile = self.workspace.layout.tile(tile_id);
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
                self.section_at_cursor().map(|s| s.instance),
                self.selected_lane(),
                self.selected_placement(),
            ),
        };
        let entity = match tile.map(|t| (t.deck.kind, t.deck.target)) {
            Some((DeckKind::Pattern, Target::Node(id))) => Some(EntityRef::Node(id)),
            Some((DeckKind::Pattern, _)) => self.selected_node().map(EntityRef::Node),
            Some((DeckKind::Rack, Target::Rack(r))) => Some(EntityRef::Rack(r)),
            Some((DeckKind::Rack | DeckKind::Mixer, _)) => {
                Some(EntityRef::Rack(self.selected_rack()))
            }
            Some((DeckKind::Arrange, _)) => placement
                .map(EntityRef::Placement)
                .or_else(|| lane.map(EntityRef::Lane)),
            Some((DeckKind::Orbit, Target::Orbit(inst_opt))) => {
                placement.map(EntityRef::Placement).or_else(|| {
                    inst_opt
                        .or_else(|| self.active_orbit_instance_id())
                        .and_then(|id| self.resolve_placed_section_for_id(id))
                        .map(|p| EntityRef::Section(p.section))
                })
            }
            Some((DeckKind::Effect, Target::Effect(id))) => Some(EntityRef::Effect(id)),
            Some((DeckKind::Macros, _)) => Some(EntityRef::Macro(
                self.workspace.view().macro_cursor.min(7) as u8,
            )),
            _ => self.selected_node().map(EntityRef::Node),
        };
        let step = match kind {
            Some(DeckKind::Pattern) => material.and_then(|m| m.occurrence).map(|at| at.song_step),
            Some(DeckKind::Arrange) => Some(self.workspace.arrange().step),
            _ => Some(self.workspace.arrange().step),
        };
        let musical_scope = material.map_or_else(MaterialEditScope::default, |m| m.edit_scope);
        let param = self.focused_automatable_control_param();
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
    pub fn hover_context(&self) -> HoverContext {
        use crate::pointer::HoveredEntity;
        let Some(hov) = self.hovered_context() else {
            return HoverContext::default();
        };
        let mut ctx = HoverContext {
            tile: hov.tile,
            kind: hov.deck,
            visit: self.section_at_cursor().map(|s| s.instance),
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
                ctx.entity = self
                    .doc
                    .project()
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

    /// True if `root` equals `needle` or references `needle` anywhere in its upstream Material DAG
    /// (following `Apply::main`, `Apply::side`, and `Variation::base` with cycle protection).
    pub(crate) fn node_depends_on(&self, root: Id, needle: Id) -> bool {
        self.node_depends_on_in_scope(root, needle, None)
    }

    /// Same as [`App::node_depends_on`], honoring optional scoped `node_overrides` (`Section` or
    /// `Instance`) so an active visit/section override stays anchored inside its Material Rack.
    pub(crate) fn node_depends_on_in_scope(
        &self,
        root: Id,
        needle: Id,
        scope: Option<cadence_core::material::NodeOverrideScope>,
    ) -> bool {
        if root == needle {
            return true;
        }
        let project = self.doc.project();
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(authored) = stack.pop() {
            if authored == needle {
                return true;
            }
            let (effective, _) = project.resolve_node_override(scope, authored);
            if effective == needle {
                return true;
            }
            if !seen.insert(effective) {
                continue;
            }
            if let Some(node) = project.node(effective) {
                match &node.body {
                    NodeBody::Apply { main, side, .. } => {
                        stack.push(*main);
                        stack.extend(side.iter().copied());
                    }
                    NodeBody::Variation { base, .. } => {
                        stack.push(*base);
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// Count distinct uses, preserving the first audible position when a rest
    /// splits a placement inside the same visit.
    pub(crate) fn material_uses(&self, node: Id) -> Vec<crate::layout::MaterialOccurrence> {
        let project = self.project();
        let sheets = project.sheets();
        let mut index = MaterialUses::new(self, node);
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
    pub(crate) fn active_material_highlight_node(&self) -> Option<Id> {
        if let Some(EntityRef::Node(id)) = self.hover_context().entity {
            if self.node(id).is_some() {
                return Some(id);
            }
        }
        let pat_tile = self
            .workspace
            .layout
            .active_tile_id_for_kind(DeckKind::Pattern)?;
        match self.workspace.layout.deck(pat_tile)?.target {
            Target::Node(id) if self.node(id).is_some() => Some(id),
            _ => self.selected_node().filter(|&id| self.node(id).is_some()),
        }
    }
}

/// Partition visible material at conductor boundaries without splitting
/// authored blocks or their drag handles. Cache each graph walk for the query.
pub(crate) struct MaterialUses<'a> {
    app: &'a App,
    node: Id,
    cuts: Vec<u32>,
    cache: std::collections::HashMap<(Id, Option<cadence_core::material::NodeOverrideScope>), bool>,
}

impl<'a> MaterialUses<'a> {
    pub(crate) fn new(app: &'a App, node: Id) -> Self {
        let mut cuts: Vec<_> = app
            .project()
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
            app,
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
        let project = self.app.project();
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
                    && self
                        .app
                        .node_depends_on_in_scope(place.node, self.node, scope)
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
    use crate::layout::{Deck, SplitAxis, WorkspacePreset};
    use crate::pointer::{HoveredContext, HoveredEntity};
    use crate::RackTab;
    use cadence_core::material::{Edit, Node, NodeBody, Project, TransformOp};
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    #[test]
    fn same_rack_pinned_siblings_keep_independent_panel_and_patchbay_tabs() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.cadence")).unwrap();
        let rack_id = app.project().racks[0].id;
        app.apply_pointer_op(crate::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::SoundDesign,
        ))
        .unwrap();
        let first_tile = app
            .layout()
            .find_kind(DeckKind::Rack)
            .expect("initial rack tile");
        app.apply_pointer_op(crate::pointer::WorkspaceOp::FocusTile(first_tile))
            .unwrap();
        app.toggle_deck_pin().unwrap();
        app.set_rack_tab(RackTab::Patchbay);

        // Open a second sibling tile targeting the exact same Voice Rack.
        let second_tile = app
            .workspace
            .layout
            .split_tile(
                first_tile,
                SplitAxis::Horizontal,
                Deck::new(DeckKind::Rack, Target::Rack(RackRef::Rack(rack_id))),
            )
            .expect("second rack tile");
        app.apply_pointer_op(crate::pointer::WorkspaceOp::FocusTile(second_tile))
            .unwrap();
        app.toggle_deck_pin().unwrap();
        app.set_rack_tab(RackTab::Panel);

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
        let base_id = app.project().lanes[0].placements[0].node;
        let derived_id = 999_001;
        app.commit(
            vec![Edit::PutNode {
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
            }],
            "derive test transform".into(),
        )
        .unwrap();

        assert!(app.node_depends_on(derived_id, base_id));
        assert!(!app.node_depends_on(base_id, derived_id));

        let uses = app.material_uses(base_id);
        let first_pl = app.project().lanes[0].placements[0].id;
        assert!(uses.iter().any(|at| at.placement == first_pl));

        // Hovering a Material source reports EntityRef::Node(base_id) in HoverContext.
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [0.0, 0.0],
            tile: Some(app.layout().focus()),
            deck: Some(DeckKind::Pattern),
            entity: Some(HoveredEntity::PatternSource { node_id: base_id }),
            param: None,
            radial_target: None,
        }));
        assert_eq!(app.hover_context().entity, Some(EntityRef::Node(base_id)));
        assert_eq!(app.active_material_highlight_node(), Some(base_id));
        assert_eq!(app.focus_context().tile, Some(app.layout().focus()));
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
        let uses = app.material_uses(replacement);
        assert_eq!(uses.len(), 1);
        assert_eq!(
            (uses[0].visit, uses[0].lane, uses[0].song_step),
            (Some(9003), lane, 32)
        );
        let sheets = app.project().sheets();
        let span = &sheets.lane(lane)[0];
        assert_eq!(MaterialUses::new(&app, source).ranges(span), vec![0..32]);
        assert_eq!(
            MaterialUses::new(&app, replacement).ranges(span),
            vec![32..64]
        );
    }
}
