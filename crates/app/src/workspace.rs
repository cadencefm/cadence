//! Encapsulated BSP workspace sub-controller, self-contained Lens state accessors,
//! and uniform [`FocusContext`] / [`HoverContext`] queries for cross-Lens coordination.

use crate::clipboard;
use crate::layout::{
    DeckKind, DeckState, Layout, MaterialEditScope, MaterialRackState, ScoreLensState, Target,
    TileId,
};
use crate::state::RackUiState;
use crate::{App, EditScope, Navigation};
use cadence_core::material::{Edit, Id, NodeBody};
use cadence_core::mixer::RackRef;
use cadence_core::params::{EntityRef, ParamRef};
use std::collections::HashSet;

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
    pub(crate) layout: Layout,
    pub(crate) back: Vec<Navigation>,
    pub(crate) clipboard: Option<clipboard::Clip>,
    pub(crate) last_edit: Option<Vec<Edit>>,
    pub(crate) fallback_rack_ui: RackUiState,
    pub(crate) fallback_pattern_state: DeckState,
    pub(crate) fallback_score_state: ScoreLensState,
    pub(crate) fallback_control_cursor: usize,
}

impl Workspace {
    pub(crate) fn new(layout: Layout) -> Self {
        Self {
            layout,
            back: Vec::new(),
            clipboard: None,
            last_edit: None,
            fallback_rack_ui: RackUiState::default(),
            fallback_pattern_state: DeckState::default(),
            fallback_score_state: ScoreLensState::default(),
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

    /// Authoritative [`RackUiState`] for a Voice Rack ID: checks the focused Rack tile if it
    /// targets `rack_id`, else any tile targeting `rack_id`, else the active Rack tile.
    pub(crate) fn rack_ui_for_rack(&self, rack_id: Id) -> &RackUiState {
        let target = Target::Rack(RackRef::Rack(rack_id));
        if let Some(deck) = self
            .layout
            .focused()
            .filter(|d| d.kind == DeckKind::Rack && d.target == target)
        {
            return &deck.state.rack;
        }
        if let Some(id) = self.layout.find(DeckKind::Rack, target) {
            if let Some(deck) = self.layout.deck(id) {
                return &deck.state.rack;
            }
        }
        self.rack_ui()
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

    /// Reset workspace fallback states when replacing the entire document.
    pub(crate) fn reset_fallbacks(&mut self) {
        self.fallback_rack_ui = RackUiState::default();
        self.fallback_pattern_state = DeckState::default();
        self.fallback_score_state = ScoreLensState::default();
        self.fallback_control_cursor = 0;
    }

    /// Authoritative [`DeckState`] for the active Material Rack / Pattern tile.
    pub(crate) fn pattern_state(&self) -> &DeckState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Pattern)
            .and_then(|id| self.layout.deck(id))
            .map_or(&self.fallback_pattern_state, |d| &d.state)
    }

    /// Mutable [`DeckState`] for the active Material Rack / Pattern tile.
    pub(crate) fn pattern_state_mut(&mut self) -> &mut DeckState {
        if let Some(id) = self.layout.active_tile_id_for_kind(DeckKind::Pattern) {
            if let Some(deck) = self.layout.deck_mut(id) {
                return &mut deck.state;
            }
        }
        &mut self.fallback_pattern_state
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
        self.layout.deck_mut(tile_id).map(|d| &mut d.state.material)
    }

    /// Authoritative [`ScoreLensState`] for the active Score tile.
    pub(crate) fn score_state(&self) -> &ScoreLensState {
        self.layout
            .active_tile_id_for_kind(DeckKind::Arrange)
            .and_then(|id| self.layout.deck(id))
            .map_or(&self.fallback_score_state, |d| &d.state.score)
    }

    /// Mutable [`ScoreLensState`] for the active Score tile.
    pub(crate) fn score_state_mut(&mut self) -> &mut ScoreLensState {
        if let Some(id) = self.layout.active_tile_id_for_kind(DeckKind::Arrange) {
            if let Some(deck) = self.layout.deck_mut(id) {
                return &mut deck.state.score;
            }
        }
        &mut self.fallback_score_state
    }

    /// Authoritative [`EditScope`] for the active Material Rack tile.
    pub(crate) fn pattern_scope(&self) -> EditScope {
        self.material_state()
            .edit_scope
            .local_placement()
            .map_or(EditScope::Definition, EditScope::Placement)
    }

    pub(crate) fn set_pattern_scope(&mut self, scope: EditScope) {
        let state = self.material_state_mut();
        match scope {
            EditScope::Placement(pid) => state.edit_scope = MaterialEditScope::PlacementLocal(pid),
            EditScope::Definition if state.edit_scope.local_placement().is_some() => {
                state.edit_scope = MaterialEditScope::SharedSource
            }
            EditScope::Definition => {}
        }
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
                self.selected_lane,
                self.selected_placement,
            ),
        };
        let entity = match tile.map(|t| (t.deck.kind, t.deck.target)) {
            Some((DeckKind::Pattern, Target::Node(id))) => Some(EntityRef::Node(id)),
            Some((DeckKind::Pattern, _)) => self.selected_node.map(EntityRef::Node),
            Some((DeckKind::Rack, Target::Rack(r))) => Some(EntityRef::Rack(r)),
            Some((DeckKind::Rack | DeckKind::Mixer, _)) => {
                Some(EntityRef::Rack(self.selected_rack))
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
            Some((DeckKind::Macros, _)) => {
                Some(EntityRef::Macro(self.view_state.macro_cursor.min(7) as u8))
            }
            _ => self.selected_node.map(EntityRef::Node),
        };
        let step = match kind {
            Some(DeckKind::Pattern) => material.and_then(|m| m.occurrence).map(|at| at.song_step),
            Some(DeckKind::Arrange) => Some(self.arrange_ui.step),
            _ => Some(self.arrange_ui.step),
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
            Some(HoveredEntity::OrbitPhase { placement_id }) => {
                ctx.placement = Some(placement_id);
                ctx.entity = Some(EntityRef::Placement(placement_id));
                if let Some(block) = self.block(placement_id) {
                    ctx.lane = Some(block.lane);
                    ctx.step = Some(block.start_step().max(0) as u32);
                }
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
            _ => self.selected_node.filter(|&id| self.node(id).is_some()),
        }
    }

    /// Active transform/variation stage being compared on the Score Lens when `Compare` is enabled.
    pub(crate) fn active_compare_transform_node(&self) -> Option<Id> {
        if !self.workspace.score_state().compare_transform {
            return None;
        }
        let node_id = self.active_material_highlight_node()?;
        let node = self.node(node_id)?;
        matches!(
            node.body,
            NodeBody::Apply { .. } | NodeBody::Variation { .. }
        )
        .then_some(node_id)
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
    use crate::pointer::{HoveredContext, HoveredEntity, PointerOp};
    use crate::RackTab;
    use cadence_core::material::{Edit, Node, NodeBody, Project, TransformOp};
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    #[test]
    fn same_rack_pinned_siblings_keep_independent_panel_and_patchbay_tabs() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("test.cadence")).unwrap();
        let rack_id = app.project().racks[0].id;
        app.apply_pointer_op(PointerOp::ApplyWorkspacePreset(
            WorkspacePreset::SoundDesign,
        ))
        .unwrap();
        let first_tile = app
            .layout()
            .find_kind(DeckKind::Rack)
            .expect("initial rack tile");
        app.apply_pointer_op(PointerOp::FocusTile(first_tile))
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
        app.apply_pointer_op(PointerOp::FocusTile(second_tile))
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
