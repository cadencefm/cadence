//! The session's side of decks: opening, pinning and focusing them, keeping
//! the focused deck's view state in the session where every key handler reads
//! it, and letting an unpinned working deck follow the selection.
//!
//! `workspace()`, `focus()`, and focused-canvas queries are computed directly
//! from `self.workspace.layout`, with zero mutable shadow fields to drift out of sync.
use super::layout::{
    Deck, DeckKind, Direction, DropZone, Layout, SplitAxis, SplitId, Target, TileId,
    WorkspacePreset,
};
use super::*;

/// Maximum number of breadcrumb entries projected into the UI trail bar.
const MAX_TRAIL_CRUMBS: usize = 6;

impl App {
    pub fn layout(&self) -> &Layout {
        &self.workspace.layout
    }

    /// The currently focused deck's kind (single source of truth for key dispatch).
    pub fn focused_deck_kind(&self) -> Option<DeckKind> {
        self.workspace.layout.focused().map(|d| d.kind)
    }

    /// The focused main workspace ONLY when Arrange, Pattern canvas, or Mixer is focused.
    /// Returns `None` for Take, Graph, Midi, Macros, Bank, Output, or object decks.
    pub fn focused_canvas(&self) -> Option<Workspace> {
        match self.focused_deck_kind() {
            Some(DeckKind::Arrange) => Some(Workspace::Arrange),
            Some(DeckKind::Pattern) => Some(Workspace::Pattern),
            Some(DeckKind::Mixer) => Some(Workspace::Mixer),
            _ => None,
        }
    }

    /// Active main workspace derived purely from the layout (focused -> any unpinned -> any tile -> Arrange).
    /// Used for status/serialization/context queries; NEVER for gating canvas key dispatch.
    pub fn workspace(&self) -> Workspace {
        let main = |deck: &Deck| match deck.kind {
            DeckKind::Arrange => Some(Workspace::Arrange),
            DeckKind::Pattern => Some(Workspace::Pattern),
            DeckKind::Mixer => Some(Workspace::Mixer),
            _ => None,
        };
        self.workspace
            .layout
            .focused()
            .and_then(main)
            .or_else(|| {
                self.workspace
                    .layout
                    .tiles()
                    .into_iter()
                    .filter(|t| !t.pinned)
                    .find_map(|t| main(&t.deck))
            })
            .or_else(|| {
                self.workspace
                    .layout
                    .tiles()
                    .into_iter()
                    .find_map(|t| main(&t.deck))
            })
            .unwrap_or(Workspace::Arrange)
    }

    /// Coarse focus region derived purely from the focused deck.
    pub fn focus(&self) -> Focus {
        match self.focused_deck_kind() {
            Some(DeckKind::Bank) => Focus::Library,
            Some(kind) if kind.is_object() => Focus::Inspector,
            _ => Focus::Canvas,
        }
    }

    pub fn arrange_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Arrange)
    }

    pub fn pattern_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Pattern)
    }

    pub fn sample_deck_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Sample)
    }

    pub fn mixer_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Mixer)
    }

    pub fn bank_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Bank)
    }

    /// Default `Compose` tiled preset: `Arrange` across the top over `Pattern` (left) and `Rack` (right).
    pub(super) fn default_layout_for(
        selected_node: Option<Id>,
        selected_rack: Option<RackRef>,
    ) -> Layout {
        let pat = Deck::new(
            DeckKind::Pattern,
            selected_node.map_or(Target::Song, Target::Node),
        );
        let rack = selected_rack.map(|r| Deck::new(DeckKind::Rack, Target::Rack(r)));
        Layout::from_preset(WorkspacePreset::Compose, pat, rack)
    }

    pub(super) fn reset_layout(&mut self) {
        let initial_rack = self
            .selected_voice_rack_id()
            .map(RackRef::Rack)
            .or_else(|| {
                self.rack_ref(self.selected_rack)
                    .map(|_| self.selected_rack)
            });
        self.workspace.layout = Self::default_layout_for(self.selected_node, initial_rack);
        self.sync_selection_from_focused_tile();
        self.sync_view();
    }

    /// Resolve the current live target for any lens kind so `Follow` tiles, `Pin` snapshots,
    /// `Split`, and in-place lens switches stay strictly coherent.
    pub(crate) fn live_target_for_kind(&self, kind: DeckKind) -> Target {
        match kind {
            DeckKind::Pattern => self.selected_node.map_or(Target::Song, Target::Node),
            DeckKind::Orbit => Target::Orbit(self.active_orbit_instance_id()),
            DeckKind::Sample => self
                .selected_voice_rack_id()
                .and_then(|id| self.sampler_target_for_rack(id))
                .map_or(Target::Song, |(rack, zone, module)| Target::Sample {
                    rack,
                    zone,
                    module,
                }),
            DeckKind::Rack => Target::Rack(self.selected_rack),
            DeckKind::Effect => match self.detail {
                Detail::Effect(id) => Target::Effect(id),
                _ => self
                    .rack_chain(self.selected_rack)
                    .first()
                    .or_else(|| self.doc.project().all_effects().next())
                    .map_or(Target::Song, |d| Target::Effect(d.id)),
            },
            _ => Target::Song,
        }
    }

    /// The deck for a workspace: the song for Arrange and Mixer, the selected node for Pattern.
    pub(super) fn workspace_deck(&self, workspace: Workspace) -> Deck {
        match workspace {
            Workspace::Arrange => Deck::song(DeckKind::Arrange),
            Workspace::Mixer => Deck::song(DeckKind::Mixer),
            Workspace::Pattern => Deck::new(
                DeckKind::Pattern,
                self.selected_node.map_or(Target::Song, Target::Node),
            ),
        }
    }

    pub(super) fn object_deck(detail: Detail) -> Option<Deck> {
        let (kind, target) = match detail {
            Detail::None => return None,
            Detail::Orbit(inst) => (DeckKind::Orbit, Target::Orbit(inst)),
            Detail::Rack(r) => (DeckKind::Rack, Target::Rack(r)),
            Detail::Effect(id) => (DeckKind::Effect, Target::Effect(id)),
        };
        Some(Deck::new(kind, target))
    }

    pub(crate) fn deck_detail(deck: &Deck) -> Detail {
        match deck.target {
            Target::Orbit(inst) => Detail::Orbit(inst),
            Target::Rack(r) => Detail::Rack(r),
            Target::Effect(id) => Detail::Effect(id),
            Target::Song | Target::Node(_) | Target::Sample { .. } => Detail::None,
        }
    }

    /// Clear any stale cross-deck pointer hover state and latch cross-deck hover suppression
    /// after an explicit deck or split-pane focus switch (`1..5`, `Tab`/`Shift+Tab`, `G` Go Pie)
    /// until the next physical pointer movement.
    pub fn suppress_cross_deck_hover_on_focus(&mut self) {
        let focused_tile = self.workspace.layout.focus();
        let focused_kind = self.focused_deck_kind();
        let is_same_deck = self.view_state.hovered.is_some_and(|hov| {
            hov.tile == Some(focused_tile) || (hov.tile.is_none() && hov.deck == focused_kind)
        });
        if !is_same_deck {
            self.view_state.hovered = None;
        }
        self.view_state.hover_suppressed_until_move = true;
    }

    /// Show a deck and focus it: a visible deck with the same target takes
    /// focus, anything else opens in the working spot. Callers record the trail
    /// with `push_back` first.
    pub(super) fn show_deck(&mut self, deck: Deck) {
        self.workspace.layout.show(deck);
        self.sync_selection_from_focused_tile();
        self.reset_midi_pickup();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
    }

    pub(super) fn show_workspace(&mut self, workspace: Workspace) {
        self.show_deck(self.workspace_deck(workspace));
    }

    /// `g` and a deck letter: like `show_deck`, but replacing a tile
    /// adds a step to the trail, so Esc returns to what was there.
    pub(super) fn go_to_deck(&mut self, deck: Deck) {
        if self.workspace.layout.find(deck.kind, deck.target).is_none() {
            self.push_back();
        }
        self.show_deck(deck);
    }

    /// Tab and Shift+Tab cycle decks consistently everywhere.
    pub(super) fn cycle_decks(&mut self, forward: bool) {
        self.workspace.layout.cycle(forward);
        self.sync_selection_from_focused_tile();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
    }

    pub(super) fn move_deck_focus(&mut self, direction: Direction) {
        let moved = self.workspace.layout.move_focus(direction);
        self.sync_selection_from_focused_tile();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        if !moved {
            self.status = "No deck that way".into();
        }
    }

    pub(crate) fn toggle_tile_pin(&mut self, tile_id: TileId) -> Result<()> {
        let kind = self
            .workspace
            .layout
            .deck(tile_id)
            .map(|d| d.kind)
            .context("Nothing to pin")?;
        let live_target = if self.workspace.layout.is_pinned(tile_id) {
            None
        } else {
            Some(self.live_target_for_kind(kind))
        };
        let pinned = self
            .workspace
            .layout
            .toggle_pin(tile_id, live_target)
            .context("Nothing to pin")?;
        let label = self.deck_label(self.workspace.layout.deck(tile_id).expect("toggled tile"));
        self.status = if pinned {
            format!("Pinned {label} · locked to this target")
        } else {
            format!("Unpinned {label} · follows selection")
        };
        self.sync_view();
        Ok(())
    }

    pub(super) fn toggle_deck_pin(&mut self) -> Result<()> {
        self.toggle_tile_pin(self.workspace.layout.focus())
    }

    pub(crate) fn split_tile(
        &mut self,
        tile_id: TileId,
        axis: SplitAxis,
        kind: Option<DeckKind>,
    ) -> Result<()> {
        let source_kind = self
            .workspace
            .layout
            .deck(tile_id)
            .map(|d| d.kind)
            .context("Tile not found")?;
        let next_kind = kind.unwrap_or(match source_kind {
            DeckKind::Arrange => DeckKind::Pattern,
            DeckKind::Pattern => DeckKind::Pattern,
            DeckKind::Rack => DeckKind::Mixer,
            DeckKind::Mixer => DeckKind::Graph,
            _ => DeckKind::Pattern,
        });
        let target = self.live_target_for_kind(next_kind);
        let new_id = self
            .workspace
            .layout
            .split_tile(tile_id, axis, Deck::new(next_kind, target))
            .context("Maximum tile count reached")?;
        let label = self.deck_label(self.workspace.layout.deck(new_id).expect("split tile"));
        self.sync_selection_from_focused_tile();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = format!("Split tile · added {label}");
        Ok(())
    }

    pub(crate) fn close_tile(&mut self, tile_id: TileId) -> Result<()> {
        let closed = self
            .workspace
            .layout
            .close_tile(tile_id)
            .context("Cannot close the last remaining tile")?;
        self.status = format!("Closed {}", self.deck_label(&closed));
        self.sync_selection_from_focused_tile();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        Ok(())
    }

    pub(crate) fn resize_split(&mut self, split_id: SplitId, ratio: f32) {
        self.workspace.layout.resize_split(split_id, ratio);
    }

    pub(crate) fn dock_tile(&mut self, src: TileId, dst: TileId, zone: DropZone) {
        if self.workspace.layout.dock_tile(src, dst, zone) {
            self.sync_selection_from_focused_tile();
            self.sync_view();
            self.suppress_cross_deck_hover_on_focus();
            self.status = format!("Tiled · {}", zone.label());
        }
    }

    pub(crate) fn set_tile_kind(&mut self, tile_id: TileId, kind: DeckKind) {
        let target = self.live_target_for_kind(kind);
        if self.workspace.layout.set_tile_kind(tile_id, kind, target) {
            self.sync_selection_from_focused_tile();
            self.sync_view();
            self.suppress_cross_deck_hover_on_focus();
            self.status = format!("Lens → {}", kind.lens_name());
        }
    }

    pub(crate) fn cycle_tile_kind(&mut self, tile_id: TileId) {
        if let Some(cur) = self.workspace.layout.deck(tile_id).map(|d| d.kind) {
            self.set_tile_kind(tile_id, cur.next_switch_kind());
        }
    }

    /// Inspect `node_id` inside `tile_id` (updating only that tile if it is pinned, or syncing
    /// Follow tiles if unpinned), keeping focus squarely on `tile_id` and preserving its anchored
    /// Material Rack `output_node` when stepping upstream within the same composition graph.
    pub(crate) fn select_pattern_node_in_tile(
        &mut self,
        tile_id: TileId,
        node_id: Id,
    ) -> Result<()> {
        self.select_material_stage_in_tile(tile_id, node_id, None, false)
    }

    pub(crate) fn select_material_stage_in_tile(
        &mut self,
        tile_id: TileId,
        node_id: Id,
        step: Option<usize>,
        promote_output: bool,
    ) -> Result<()> {
        ensure!(self.node(node_id).is_some(), "Node missing");
        let prev_node = self.selected_node;
        self.suspend_follow();
        let is_pinned = self.workspace.layout.is_pinned(tile_id);

        // Determine the anchored output node before mutating the tile.
        let prev_info = self.workspace.layout.deck(tile_id).map(|d| {
            (
                match d.target {
                    Target::Node(id) => Some(id),
                    _ => None,
                },
                d.state.material.output_node,
                d.state.material.edit_scope,
            )
        });
        let next_output = if promote_output {
            Some(node_id)
        } else if let Some((prev_target, prev_out, edit_scope)) = prev_info {
            let ov = match edit_scope {
                crate::layout::MaterialEditScope::ThisVisit(iid) => {
                    Some(cadence_core::material::NodeOverrideScope::Instance(iid))
                }
                crate::layout::MaterialEditScope::SharedSection(sid) => {
                    Some(cadence_core::material::NodeOverrideScope::Section(sid))
                }
                _ => None,
            };
            let anchor = prev_out.or(prev_target);
            match anchor {
                Some(out_id)
                    if self.node(out_id).is_some()
                        && self.node_depends_on_in_scope(out_id, node_id, ov) =>
                {
                    Some(out_id)
                }
                _ => Some(node_id),
            }
        } else {
            Some(node_id)
        };

        let clamped_step = step.map(|s| {
            let len = self.length_of(Some(node_id), EditScope::Definition).max(1);
            s % len
        });
        if let Some(tile) = self.workspace.layout.tile_mut(tile_id) {
            tile.deck.kind = DeckKind::Pattern;
            tile.deck.target = Target::Node(node_id);

            if matches!(
                tile.deck.state.material.edit_scope,
                crate::layout::MaterialEditScope::PlacementLocal(_)
            ) {
                tile.deck.state.material.edit_scope =
                    crate::layout::MaterialEditScope::SharedSource;
            }
            tile.deck.state.material.output_node = next_output;
            tile.deck.state.cursor = clamped_step.unwrap_or(0);
            tile.deck.state.source_cursor = 0;
        }
        self.workspace.layout.set_focus(tile_id);
        self.selected_node = Some(node_id);
        self.query.clear();
        self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        if !is_pinned {
            self.follow_deck();
        } else {
            self.sync_view();
        }
        let name = self
            .node(node_id)
            .map_or_else(|| "Material".into(), Node::display_name);
        self.status = format!("Material → {name}");
        Ok(())
    }

    pub(crate) fn toggle_tile_form(&mut self, tile_id: TileId) {
        if let Some(on) = self.workspace.layout.toggle_tile_form(tile_id) {
            self.status = if on {
                "Section Form rail shown".into()
            } else {
                "Section Form rail hidden".into()
            };
        }
    }

    pub(super) fn close_deck(&mut self) -> Result<()> {
        self.close_tile(self.workspace.layout.focus())
    }

    pub(super) fn only_deck(&mut self) {
        self.workspace.layout.only();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = "Closed the other tiles".into();
    }

    pub(super) fn toggle_deck_zoom(&mut self) {
        self.workspace.layout.toggle_zoom();
        self.sync_view();
    }

    /// Apply one of the 4 curated BSP workspace presets (`Compose`, `Sound Design`, `Mix`, `Song Map`).
    pub(crate) fn apply_workspace_preset(&mut self, preset: WorkspacePreset) {
        self.workspace.back.clear();
        let pat_deck = self.workspace_deck(Workspace::Pattern);
        let rack_deck = (!self.doc.project().racks.is_empty())
            .then(|| Deck::new(DeckKind::Rack, Target::Rack(self.selected_rack)));
        self.workspace.layout = Layout::from_preset(preset, pat_deck, rack_deck);
        if preset == WorkspacePreset::SongMap {
            self.sync_graph_cursors_from_selection();
        }
        self.sync_selection_from_focused_tile();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = format!("Workspace → {}", preset.label());
    }

    /// 1-key workspace layout presets (`1`..`4`) mapped onto [`WorkspacePreset`].
    pub(super) fn apply_layout_preset(&mut self, preset: u8) {
        if let Some(wp) = WorkspacePreset::from_index(preset) {
            self.apply_workspace_preset(wp);
        }
    }

    /// Show or hide the Output deck.
    pub(super) fn set_output_visible(&mut self, visible: bool) {
        if visible {
            self.workspace.layout.set_zoom(false);
            self.workspace.layout.pin_deck(Deck::song(DeckKind::Output));
        } else {
            self.workspace.layout.close_kind(DeckKind::Output);
        }
        self.sync_view();
    }

    /// A short name for a deck, for the trail and status messages.
    pub fn deck_label(&self, deck: &Deck) -> String {
        let name = match deck.target {
            Target::Song => None,
            Target::Node(id) => self.node(id).map(Node::display_name),
            Target::Orbit(inst) => inst
                .and_then(|id| self.resolve_placed_section_for_id(id))
                .map(|p| p.name),
            Target::Sample { rack, zone, .. } => self.rack(rack).map(|r| {
                if let Some(patch) = r.voice_patch().filter(|p| p.zones.len() > 1) {
                    let zn = patch.zone(zone).map_or("Zone", |z| z.name.as_str());
                    format!("{} · {zn}", r.name)
                } else {
                    r.name.clone()
                }
            }),
            Target::Rack(r) => Some(self.rack_name(r).to_string()),
            Target::Effect(id) => self.effect(id).map(|(_, d)| d.name.clone()),
        };
        match name {
            Some(name) => format!("{} {name}", deck.kind.label()),
            None => deck.kind.label().into(),
        }
    }

    /// The collapsed, bounded trail entries pairing each visible breadcrumb label with
    /// its backing index in `self.workspace.back` (`None` for the current rightmost crumb).
    pub(crate) fn trail_entries(&self) -> Vec<(String, Option<usize>)> {
        let raw = self
            .workspace
            .back
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.layout.focused().map(|deck| (deck, Some(i))))
            .chain(self.workspace.layout.focused().map(|deck| (deck, None)));
        let mut crumbs: Vec<(String, Option<usize>)> = Vec::new();
        for (deck, back_idx) in raw {
            let label = self.deck_label(deck);
            if let Some(pos) = crumbs.iter().position(|(c, _)| c == &label) {
                crumbs.truncate(pos + 1);
                crumbs[pos].1 = back_idx;
            } else {
                crumbs.push((label, back_idx));
            }
        }
        if crumbs.len() > MAX_TRAIL_CRUMBS {
            let drop = crumbs.len() - MAX_TRAIL_CRUMBS;
            crumbs.drain(..drop);
        }
        crumbs
    }

    /// The trail: the working decks back navigation returns through, then the
    /// current one, with revisit cycles collapsed and bounded to recent entries.
    pub fn trail(&self) -> Vec<String> {
        self.trail_entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    }

    /// Sync primary selection (`selected_node` / octave) when focus moves onto a tile targeting a node.
    /// Per-tile state (`cursor`, `zoom`, `scroll`, `scope`, `rack_ui`) stays owned directly by each tile.
    pub(crate) fn sync_selection_from_focused_tile(&mut self) {
        let Some(deck) = self.workspace.layout.focused().copied() else {
            return;
        };
        if let (DeckKind::Pattern, Target::Node(id)) = (deck.kind, deck.target) {
            let prev_node = self.selected_node;
            self.selected_node = Some(id);
            let scope = deck
                .state
                .material
                .edit_scope
                .local_placement()
                .filter(|p| self.placement(*p).is_some())
                .map_or(EditScope::Definition, EditScope::Placement);
            self.sync_pattern_pitch_for_switched_node(prev_node, scope);
        }
    }

    /// Every unpinned (`Follow`) tile tracks the current selection while another tile has focus.
    fn follow_selection(&mut self) {
        let pat_target = self.selected_node.map(Target::Node);
        let orbit_target = Some(Target::Orbit(self.active_orbit_instance_id()));
        let sample_target = self
            .selected_voice_rack_id()
            .and_then(|id| self.sampler_target_for_rack(id))
            .map(|(rack, zone, module)| Target::Sample { rack, zone, module });
        let rack_target = Some(Target::Rack(self.selected_rack));

        self.workspace
            .layout
            .retarget_unpinned(|tile| match tile.deck.kind {
                DeckKind::Pattern => pat_target,
                DeckKind::Orbit => orbit_target,
                DeckKind::Sample => sample_target,
                DeckKind::Rack => rack_target,
                _ => None,
            });
    }

    /// Authoritative context object tile `(tile_id, deck)` derived directly from [`Layout`]:
    /// focused object tile, else first unpinned object tile, else first pinned object tile.
    fn context_object_tile(&self) -> Option<(TileId, Deck)> {
        let focused_id = self.workspace.layout.focus();
        if let Some(deck) = self
            .workspace
            .layout
            .deck(focused_id)
            .filter(|d| d.kind.is_object())
            .copied()
        {
            return Some((focused_id, deck));
        }
        let tiles = self.workspace.layout.tiles();
        tiles
            .iter()
            .find(|t| !t.pinned && t.deck.kind.is_object())
            .or_else(|| tiles.iter().find(|t| t.deck.kind.is_object()))
            .map(|t| (t.id, t.deck))
    }

    /// Whether an object inspector deck (`Instrument`, `Effect`, `Lane`, `Placement`, `Channel`) is visible.
    pub fn deck_visible(&self) -> bool {
        self.context_object_tile().is_some()
    }

    /// Whether the active context object deck is pinned in the split layout.
    pub fn deck_pinned(&self) -> bool {
        self.context_object_tile()
            .is_some_and(|(tile_id, _)| self.workspace.layout.is_pinned(tile_id))
    }

    /// Whether an object inspector deck is zoomed full-screen (`zz`).
    pub fn deck_zoomed(&self) -> bool {
        self.workspace.layout.zoomed()
            && self
                .workspace
                .layout
                .focused()
                .is_some_and(|d| d.kind.is_object())
    }

    /// Whether a non-object workspace deck (`Arrange`, `Pattern`, `Mixer`, `Bank`, `Sample`, etc.) is zoomed full-screen.
    pub fn workspace_zoomed(&self) -> bool {
        self.workspace.layout.zoomed()
            && !self
                .workspace
                .layout
                .focused()
                .is_some_and(|d| d.kind.is_object())
    }

    /// Whether the Output Monitor bar is currently present in [`Layout`].
    pub fn monitor_visible(&self) -> bool {
        self.workspace.layout.find_kind(DeckKind::Output).is_some()
    }

    /// Derive the context-deck `detail` cursor from [`Layout`].
    pub(super) fn sync_view(&mut self) {
        self.follow_selection();
        self.detail = self
            .context_object_tile()
            .map_or(Detail::None, |(_, deck)| Self::deck_detail(&deck));
    }

    /// Drop decks whose objects were deleted.
    pub(super) fn retain_decks(&mut self) {
        let project = self.doc.project();
        let exists = |deck: &Deck| match deck.target {
            Target::Song => true,
            Target::Node(id) => project.node(id).is_some(),
            Target::Orbit(inst) => inst
                .is_none_or(|id| project.instance(id).is_some() || project.section(id).is_some()),
            Target::Sample { rack, zone, module } => project
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .and_then(|z| z.module(module))
                .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_))),
            Target::Rack(r) => project.rack_ref(r).is_some(),
            Target::Effect(id) => project.device(id).is_some(),
        };
        self.workspace.layout.retain(exists);
    }

    /// Whether a deck kind is shown, for views that adapt to their neighbours.
    pub fn deck_visible_kind(&self, kind: DeckKind) -> bool {
        self.workspace.layout.find_kind(kind).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{NodeBody, Project};
    use cadence_core::music::{NoteEvent, Pitch};

    fn test_app() -> App {
        App::new_in_memory(Project::demo(), PathBuf::from("decks_test.json")).unwrap()
    }

    #[test]
    fn trail_collapses_revisit_cycles_while_preserving_esc_back_navigation() {
        let mut app = test_app();
        let node_id = app.project().nodes[0].id;
        let node_name = app.project().nodes[0].display_name();
        app.apply(Action::SelectNode { node: node_id }).unwrap();

        for _ in 0..8 {
            app.go_to_deck(Deck::song(DeckKind::Mixer));
            app.go_to_deck(Deck::song(DeckKind::Graph));
            app.go_to_deck(Deck::new(DeckKind::Pattern, Target::Node(node_id)));
        }

        let trail = app.trail();
        assert_eq!(
            trail,
            vec!["ARRANGE".to_string(), format!("PATTERN {node_name}")],
            "revisit cycles must collapse back to the revisited crumb"
        );

        // Esc still unwinds back through the immediately preceding navigation steps.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Graph));
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    }

    #[test]
    fn trail_bounds_long_distinct_chains_keeping_recent_crumbs() {
        let mut app = test_app();
        let mut created = Vec::new();
        for i in 1..=9 {
            let name = format!("Phrase {i}");
            app.apply(Action::CreateNode {
                name: Some(name.clone()),
                body: NodeBody::Notes {
                    length_steps: 1,
                    events: vec![NoteEvent::note(0, Pitch::degree(1))],
                },
            })
            .unwrap();
            let id = app
                .project()
                .nodes
                .iter()
                .find(|n| n.name_str() == Some(name.as_str()))
                .unwrap()
                .id;
            created.push((id, name));
        }

        for &(id, _) in &created {
            app.apply(Action::SelectNode { node: id }).unwrap();
        }

        let trail = app.trail();
        assert_eq!(trail.len(), MAX_TRAIL_CRUMBS);
        let expected: Vec<String> = created[created.len() - MAX_TRAIL_CRUMBS..]
            .iter()
            .map(|(_, name)| format!("PATTERN {name}"))
            .collect();
        assert_eq!(trail, expected);

        // Esc still returns to the immediately previous distinct node.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.selected_node, Some(created[created.len() - 2].0));
    }

    #[test]
    fn sibling_pinned_racks_keep_independent_tabs_and_slots() {
        let mut app = test_app();
        let rack0 = app.project().voice_racks().next().unwrap().id;
        let rack1 = app.project().voice_racks().nth(1).unwrap().id;
        app.open_rack(RackRef::Rack(rack0)).unwrap();
        let tile0 = app.workspace.layout.focus();
        app.toggle_tile_pin(tile0).unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Patchbay;
        app.workspace.rack_ui_mut().strip_scroll = 3;

        app.split_tile(tile0, SplitAxis::Horizontal, Some(DeckKind::Rack))
            .unwrap();
        let tile1 = app.workspace.layout.focus();
        // Retarget tile1 to rack1 cleanly and pin it on Panel tab.
        app.selected_rack = RackRef::Rack(rack1);
        app.sync_view();
        app.toggle_tile_pin(tile1).unwrap();
        app.workspace.rack_ui_mut().tab = RackTab::Panel;
        app.workspace.rack_ui_mut().panel_slot = 1;
        app.workspace.rack_ui_mut().strip_scroll = 0;

        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        let slot0 = fv.decks.iter().find(|d| d.id == tile0).unwrap();
        let slot1 = fv.decks.iter().find(|d| d.id == tile1).unwrap();
        let crate::view::DeckView::Rack(v0) = &slot0.view else {
            panic!("expected Rack view on tile0");
        };
        let crate::view::DeckView::Rack(v1) = &slot1.view else {
            panic!("expected Rack view on tile1");
        };
        assert_eq!(v0.rack_ref, RackRef::Rack(rack0));
        assert_eq!(v1.rack_ref, RackRef::Rack(rack1));
        let crate::view::RackLensVisualView::Voice(r0) = &v0.visual else {
            panic!("expected Voice Rack visual on tile0");
        };
        let crate::view::RackLensVisualView::Voice(r1) = &v1.visual else {
            panic!("expected Voice Rack visual on tile1");
        };
        assert_eq!(r0.active_tab, RackTab::Patchbay);
        assert_eq!(r1.active_tab, RackTab::Panel);
        assert_eq!(slot0.rack_strip_scroll, 3);
        assert_eq!(slot1.rack_strip_scroll, 0);
    }

    #[test]
    fn sibling_pinned_patterns_keep_independent_zoom_and_scroll() {
        let mut app = test_app();
        let node0 = app.project().nodes[0].id;
        let node1 = app.project().nodes[1].id;
        app.apply(Action::SelectNode { node: node0 }).unwrap();
        app.show_deck(Deck::new(DeckKind::Pattern, Target::Node(node0)));
        let tile0 = app.workspace.layout.focus();
        app.toggle_tile_pin(tile0).unwrap();
        app.workspace.pattern_state_mut().set_pattern_zoom(2.0);
        app.workspace.pattern_state_mut().set_pattern_v_zoom(1.75);
        app.workspace.pattern_state_mut().pattern_pitch_scroll = 4;

        app.split_tile(tile0, SplitAxis::Horizontal, Some(DeckKind::Pattern))
            .unwrap();
        let tile1 = app.workspace.layout.focus();
        app.selected_node = Some(node1);
        app.sync_view();
        app.toggle_tile_pin(tile1).unwrap();
        app.workspace.pattern_state_mut().set_pattern_zoom(1.0);
        app.workspace.pattern_state_mut().set_pattern_v_zoom(0.85);
        app.workspace.pattern_state_mut().pattern_pitch_scroll = -3;

        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        let slot0 = fv.decks.iter().find(|d| d.id == tile0).unwrap();
        let slot1 = fv.decks.iter().find(|d| d.id == tile1).unwrap();
        assert!((slot0.pattern_v_zoom - 1.75).abs() < 1e-4);
        assert_eq!(slot0.pattern_pitch_scroll, 4);
        assert!((slot1.pattern_v_zoom - 0.85).abs() < 1e-4);
        assert_eq!(slot1.pattern_pitch_scroll, -3);
    }

    #[test]
    fn undo_and_redo_restore_selection_of_newly_created_material() {
        let mut app = test_app();
        let orig_node = app.selected_node;
        app.create_root_material_in_tile(None, crate::RootMaterialKind::Notes)
            .unwrap();
        let created_node = app
            .selected_node
            .expect("newly created root material selected");
        assert_ne!(Some(created_node), orig_node);

        app.apply(Action::Undo).unwrap();
        assert!(app.node(created_node).is_none());
        assert_eq!(app.selected_node, orig_node);

        app.apply(Action::Redo).unwrap();
        assert!(app.node(created_node).is_some());
        assert_eq!(
            app.selected_node,
            Some(created_node),
            "Redo must restore selection to the re-created material node"
        );
    }
}
