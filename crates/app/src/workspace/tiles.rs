//! Workspace commands coordinate tile transitions with selection, feedback and musical focus.
//! Callers may inspect the layout through App::layout. Only this subsystem edits the live tree.
use super::Workspace as TileWorkspace;
use crate::layout::{
    Deck, DeckKind, Direction, DropZone, Layout, MaterialEditScope, MaterialOccurrence, SplitAxis,
    SplitId, Target, TileId, WorkspacePreset,
};
use crate::*;

/// Maximum number of breadcrumb entries projected into the UI trail bar.
const MAX_TRAIL_CRUMBS: usize = 6;

/// A complete layout that has passed the output monitor and capacity checks.
pub(crate) struct ConfiguredLayout {
    layout: Layout,
    preset: Option<WorkspacePreset>,
}

impl DeckKind {
    /// Resolve the same subject when opening a lens and when following a selection.
    /// A missing subject leaves an existing lens alone. A new lens starts on the song.
    fn follow_target(
        self,
        selection: super::Selection,
        visit: impl FnOnce() -> Option<Id>,
        sampler: impl FnOnce() -> Option<(Id, u16, u16)>,
    ) -> Option<Target> {
        match self {
            Self::Pattern => selection.node().map(Target::Node),
            Self::Rack | Self::Mixer => Some(Target::Rack(selection.rack())),
            Self::Orbit => Some(Target::Orbit(visit())),
            Self::Sample => {
                sampler().map(|(rack, zone, module)| Target::Sample { rack, zone, module })
            }
            Self::Arrange
            | Self::Bank
            | Self::Output
            | Self::Take
            | Self::Graph
            | Self::Midi
            | Self::Macros
            | Self::Effect => None,
        }
    }

    fn canvas(self) -> Option<Workspace> {
        match self {
            Self::Arrange => Some(Workspace::Arrange),
            Self::Pattern => Some(Workspace::Pattern),
            Self::Mixer => Some(Workspace::Mixer),
            Self::Bank
            | Self::Orbit
            | Self::Sample
            | Self::Output
            | Self::Take
            | Self::Graph
            | Self::Midi
            | Self::Macros
            | Self::Rack
            | Self::Effect => None,
        }
    }
}

impl TileWorkspace {
    fn activate_focused_lens(&mut self, project: &Project) -> Option<EditScope> {
        self.activate_score(project);
        let deck = self.layout.focused()?;
        if deck.kind == DeckKind::Bank {
            self.activate_bank(project);
            return None;
        }
        if let (DeckKind::Mixer, Target::Rack(rack)) = (deck.kind, deck.target) {
            self.select_rack(rack);
            return None;
        }
        let (DeckKind::Pattern, Target::Node(id)) = (deck.kind, deck.target) else {
            return None;
        };
        let scope = deck.state.material.step_scope(project);
        self.select_node(Some(id));
        Some(scope)
    }

    /// Drop decks whose objects were deleted.
    pub(super) fn retain_decks(&mut self, project: &Project) {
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
        self.layout.retain(exists);
    }

    pub(crate) fn follow_selection(&mut self, project: &Project) {
        let selection = self.selection();
        let visit = self.score_state().orbit_visit(project);
        let sampler = selection
            .voice_rack(project)
            .and_then(|rack| self.sampler_target_for_rack(project, rack));
        self.layout.retarget_unpinned(|tile| {
            tile.deck
                .kind
                .follow_target(selection, || visit, || sampler)
        });
    }

    fn new_lens(&self, kind: DeckKind, target: Target) -> Deck {
        let mut deck = Deck::new(kind, target);
        if kind == DeckKind::Arrange {
            deck.state.score.position = self.arrange().fork();
        } else if kind == DeckKind::Bank {
            deck.state.bank = self.bank().clone();
        } else if kind == DeckKind::Macros {
            deck.state.macros = *self.macros();
        }
        deck
    }

    /// A detached cursor is relevant only after the last tile of its kind leaves.
    fn remember_removed(&mut self, deck: &Deck) {
        if self.layout.find_kind(deck.kind).is_some() {
            return;
        }
        match deck.kind {
            DeckKind::Arrange => self.fallback_score_state = deck.state.score.clone(),
            DeckKind::Bank => self.fallback_bank = deck.state.bank.clone(),
            DeckKind::Macros => self.fallback_macros = deck.state.macros,
            DeckKind::Mixer => self.fallback_mixer = deck.state.mixer,
            DeckKind::Rack
            | DeckKind::Effect
            | DeckKind::Orbit
            | DeckKind::Output
            | DeckKind::Take
            | DeckKind::Midi
            | DeckKind::Graph
            | DeckKind::Pattern
            | DeckKind::Sample => {}
        }
    }

    fn close_lens(&mut self, id: TileId) -> Result<Deck> {
        let deck = self
            .layout
            .close_tile(id)
            .context("Cannot close the last remaining tile")?;
        self.remember_removed(&deck);
        Ok(deck)
    }

    fn show_lens(&mut self, mut deck: Deck) -> Result<()> {
        let existing = match deck.kind {
            DeckKind::Arrange => self.active_score_tile(),
            DeckKind::Bank | DeckKind::Macros => self.lens_id(deck.kind, None),
            _ => None,
        };
        if let Some(tile) = existing {
            self.layout.set_zoom(false);
            self.layout.set_focus(tile);
            return Ok(());
        }
        match deck.kind {
            DeckKind::Arrange => deck.state.score = self.fallback_score_state.clone(),
            DeckKind::Bank | DeckKind::Macros => deck = self.new_lens(deck.kind, deck.target),
            DeckKind::Mixer if self.layout.find_kind(deck.kind).is_none() => {
                deck.state.mixer = self.fallback_mixer;
            }
            _ => {}
        }
        if let Some(previous) = self.layout.show(deck)? {
            self.remember_removed(&previous);
        }
        Ok(())
    }

    fn change_lens(&mut self, id: TileId, kind: DeckKind, target: Target) -> bool {
        let Some(current) = self.layout.deck(id) else {
            return false;
        };
        if current.kind == kind {
            return self.layout.set_focus(id);
        }
        let deck = self.new_lens(kind, target);
        let Some(previous) = self.layout.replace_deck(id, deck) else {
            return false;
        };
        self.remember_removed(&previous);
        true
    }

    fn keep_only_focused(&mut self) {
        self.remember_current_lenses();
        self.layout.only();
    }

    /// Report the focused canvas first, then prefer a following canvas over a pin.
    fn active_canvas(&self) -> Workspace {
        if let Some(canvas) = self.layout.focused().and_then(|deck| deck.kind.canvas()) {
            return canvas;
        }
        let tiles = self.layout.tiles();
        tiles
            .iter()
            .filter(|tile| !tile.pinned)
            .chain(tiles.iter().filter(|tile| tile.pinned))
            .find_map(|tile| tile.deck.kind.canvas())
            .unwrap_or(Workspace::Arrange)
    }

    pub(crate) fn split_deck(
        &mut self,
        tile: TileId,
        axis: SplitAxis,
        deck: Deck,
    ) -> Result<TileId> {
        ensure!(self.layout.tile(tile).is_some(), "Tile not found");
        self.layout
            .split_tile(tile, axis, deck)
            .context("Maximum tile count reached")
    }

    fn inspect_placement(
        &mut self,
        at: MaterialOccurrence,
        output: Id,
        cursor: usize,
    ) -> Result<()> {
        let is_silence = self.arrange().placement != Some(at.placement);
        let target = layout::Target::Node(output);
        let available = self
            .layout
            .tiles()
            .into_iter()
            .find(|t| t.deck.kind == DeckKind::Pattern && !t.pinned)
            .map(|t| t.id);
        let tile = if let Some(tile) = available {
            tile
        } else {
            let deck = layout::Deck::new(DeckKind::Pattern, target);
            let layout = &mut self.layout;
            if let Some(existing) = layout.find_kind(DeckKind::Pattern) {
                layout
                    .split_tile(existing, layout::SplitAxis::Horizontal, deck)
                    .context("No space for a following Material Rack")?
            } else {
                self.show_lens(deck)?;
                self.layout.focus()
            }
        };
        self.layout.set_focus(tile);
        let deck = self.layout.deck_mut(tile).context("Material Rack closed")?;
        deck.bind_placement(at, output, cursor);
        if is_silence {
            deck.state.material.trace_open = true;
        }
        Ok(())
    }

    pub(crate) fn follow_placement(&mut self, anchor: Option<(MaterialOccurrence, Id, usize)>) {
        if let Some((_, output, _)) = anchor {
            self.select_node(Some(output));
        }
        let selected = self.arrange().placement;
        self.layout.following_materials_mut(|deck| match anchor {
            Some((at, output, cursor)) => {
                deck.bind_placement(at, output, cursor);
                deck.state.material.trace_open |= selected != Some(at.placement);
            }
            None if deck.state.material.occurrence.is_some() => {
                deck.state.material.reset_for_retarget()
            }
            None => {}
        });
    }

    pub(crate) fn reveal_form(&mut self) {
        if let Some(tile) = self
            .active_score_tile()
            .and_then(|id| self.layout.tile_mut(id))
        {
            tile.show_form = true;
        }
    }

    pub(crate) fn promote_created_rack(&mut self, rack: RackRef) {
        self.layout.promote_bank_placeholder_to_rack(rack);
    }

    /// Keeps every tile on an object of the song that replaces `previous`. An insert's tile
    /// falls back to its rack, and a rack's to another of its kind.
    pub(crate) fn rebind_tiles(&mut self, previous: &Project, current: &Project) {
        self.layout.rebind_materials(previous, current);
        let stand_in = |deck: &Deck| {
            let (owner, insert_gone) = match (deck.kind, deck.target) {
                (_, Target::Effect(id)) if current.device(id).is_some() => return None,
                (_, Target::Effect(id)) => (previous.device(id)?.0, true),
                (_, Target::Sample { rack, .. }) => (RackRef::Rack(rack), false),
                (DeckKind::Rack, Target::Rack(rack)) => (rack, false),
                _ => return None,
            };
            if current.rack_ref(owner).is_some() {
                return insert_gone.then_some(owner);
            }
            let was_voice = previous.rack_ref(owner)?.role() == RackRole::Voice;
            let voice = current.voice_racks().next().filter(|_| was_voice);
            Some(voice.map_or(RackRef::Master, |rack| RackRef::Rack(rack.id)))
        };
        if let Some(rack) = self.layout.stand_in_racks(stand_in) {
            self.select_rack(rack);
        }
    }

    pub(crate) fn focus_material_replacement(&mut self, id: Id) {
        self.select_node(Some(id));
        if let Some(deck) = self
            .layout
            .focused_mut()
            .filter(|d| d.kind == DeckKind::Pattern)
        {
            deck.target = Target::Node(id);
        }
    }
}

impl App {
    pub fn set_zoomed(&mut self, zoomed: bool) {
        self.workspace_mut().layout.set_zoom(zoomed);
        self.sync_view();
    }

    pub fn toggle_zoom(&mut self) {
        self.workspace_mut().layout.toggle_zoom();
        self.sync_view();
    }

    pub(crate) fn focus_material_tile(&mut self, tile: TileId) -> Result<()> {
        ensure!(
            self.layout()
                .deck(tile)
                .is_some_and(|d| d.kind == DeckKind::Pattern),
            "Material Rack closed"
        );
        self.focus_tile(tile);
        Ok(())
    }

    pub(crate) fn toggle_material_monitor(&mut self, tile: TileId, node_id: Id) -> Result<()> {
        self.focus_material_tile(tile)?;
        let focused = self
            .selected_node()
            .context("Material Rack has no source")?;
        let owners = self.owners();
        let rack = owners.workspace.material_state_mut();
        let message = rack.toggle_monitor(node_id, focused, owners.doc.project());
        self.set_status(message);
        Ok(())
    }

    pub(crate) fn select_material_scope(
        &mut self,
        tile: layout::TileId,
        scope: MaterialEditScope,
    ) -> Result<()> {
        let owners = self.owners();
        owners
            .workspace
            .change_material_scope(owners.doc.project(), tile, scope)?;
        self.focus_tile(tile);
        self.break_coalesce();
        Ok(())
    }

    pub fn layout(&self) -> &Layout {
        &self.workspace().layout
    }

    /// The currently focused deck's kind (single source of truth for key dispatch).
    pub fn focused_deck_kind(&self) -> Option<DeckKind> {
        self.workspace().layout.focused().map(|d| d.kind)
    }

    pub fn focused_canvas(&self) -> Option<Workspace> {
        self.focused_deck_kind().and_then(DeckKind::canvas)
    }

    pub fn active_canvas(&self) -> Workspace {
        self.workspace().active_canvas()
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

    /// Open the lens requested by the keyboard, a menu, a pointer or the host.
    pub fn open_deck(&mut self, kind: DeckKind) -> Result<Outcome> {
        match kind {
            DeckKind::Arrange => self.go_to_deck(self.workspace_deck(Workspace::Arrange))?,
            DeckKind::Pattern => {
                if self.selected_node().is_none() {
                    let owners = self.owners();
                    owners
                        .workspace
                        .select_node(owners.doc.project().nodes.first().map(|n| n.id));
                }
                if let Some((at, output, cursor)) =
                    self.workspace().material_from_score(self.project())
                {
                    let origin = self
                        .layout()
                        .find_kind(kind)
                        .is_none()
                        .then(|| self.navigation());
                    self.focus_material_occurrence(at, output, cursor)?;
                    if let Some(origin) = origin {
                        self.workspace_mut().push_navigation(origin);
                    }
                } else {
                    self.go_to_deck(self.workspace_deck(Workspace::Pattern))?;
                }
            }
            DeckKind::Mixer => {
                let rack = (!self.mixer_canvas_focused())
                    .then(|| self.active_track_rack())
                    .flatten()
                    .filter(|&rack| self.rack_ref(rack).is_some());
                let target = Target::Rack(rack.unwrap_or_else(|| self.selected_rack()));
                self.go_to_deck(Deck::new(DeckKind::Mixer, target))?;
            }
            DeckKind::Rack => self.open_rack(
                self.active_track_rack()
                    .unwrap_or_else(|| self.selected_rack()),
            )?,
            DeckKind::Effect => {
                let Target::Effect(id) = self.live_target_for_kind(kind) else {
                    anyhow::bail!("No effect to open");
                };
                self.open_effect(id)?;
            }
            DeckKind::Orbit => self.open_orbit(None),
            DeckKind::Sample => return self.open_sample_deck(),
            DeckKind::Output => return self.set_monitor_visible(true),
            DeckKind::Take => {
                self.go_to_deck(Deck::song(kind))?;
                if let Some(last) = self.take_bar_count().checked_sub(1) {
                    let owners = self.owners();
                    owners
                        .session
                        .move_take_cursor(owners.session.takes().cursor_bar.min(last));
                }
            }
            DeckKind::Graph | DeckKind::Midi | DeckKind::Bank | DeckKind::Macros => {
                self.go_to_deck(Deck::song(kind))?;
            }
        }
        self.normalize_focus();
        Ok(Outcome::default())
    }

    pub(crate) fn open_orbit(&mut self, visit: Option<Id>) {
        if let Some(id) = visit.or_else(|| self.active_orbit_instance_id()) {
            self.open_section_detail(id, true);
        } else {
            self.show_detail(Detail::Orbit(None));
        }
    }

    pub(crate) fn focus_material_occurrence(
        &mut self,
        at: MaterialOccurrence,
        output: Id,
        cursor: usize,
    ) -> Result<()> {
        self.workspace_mut().inspect_placement(at, output, cursor)?;
        self.feedback_mut().clear();
        self.workspace_mut().layout.set_zoom(false);
        self.finish_tile_navigation();
        Ok(())
    }

    /// A pin freezes precisely the subject that frame projection displays.
    pub(crate) fn displayed_target(&self, deck: &Deck) -> Target {
        match (deck.kind, deck.target) {
            (DeckKind::Orbit, Target::Orbit(None)) => self.live_target_for_kind(deck.kind),
            (DeckKind::Sample, Target::Song) => Target::Song,
            (_, Target::Song) => self.live_target_for_kind(deck.kind),
            (_, target) => target,
        }
    }

    fn live_target_for_kind(&self, kind: DeckKind) -> Target {
        if kind == DeckKind::Effect {
            // An effect stays on its chosen device until explicitly retargeted.
            return match self.detail() {
                Detail::Effect(id) => Target::Effect(id),
                _ => self
                    .rack_chain(self.selected_rack())
                    .first()
                    .or_else(|| self.doc().project().all_effects().next())
                    .map_or(Target::Song, |d| Target::Effect(d.id)),
            };
        }
        kind.follow_target(
            self.workspace().selection(),
            || self.active_orbit_instance_id(),
            || self.resolve_sample_deck_target(),
        )
        .unwrap_or(Target::Song)
    }

    /// New workspace lenses start at the current musical selection.
    pub(crate) fn workspace_deck(&self, workspace: Workspace) -> Deck {
        let kind = match workspace {
            Workspace::Arrange => DeckKind::Arrange,
            Workspace::Mixer => DeckKind::Mixer,
            Workspace::Pattern => DeckKind::Pattern,
        };
        Deck::new(kind, self.live_target_for_kind(kind))
    }

    pub(crate) fn object_deck(detail: Detail) -> Option<Deck> {
        let (kind, target) = match detail {
            Detail::None => return None,
            Detail::Orbit(inst) => (DeckKind::Orbit, Target::Orbit(inst)),
            Detail::Rack(r) => (DeckKind::Rack, Target::Rack(r)),
            Detail::Effect(id) => (DeckKind::Effect, Target::Effect(id)),
        };
        Some(Deck::new(kind, target))
    }

    /// Clear any stale cross-deck pointer hover state and latch cross-deck hover suppression
    /// after an explicit deck or split-pane focus switch (`1..5`, `Tab`/`Shift+Tab`, `G` Go Pie)
    /// until the next physical pointer movement.
    pub fn suppress_cross_deck_hover_on_focus(&mut self) {
        self.workspace_mut().suppress_cross_deck_hover();
    }

    /// Show a deck and focus it: a visible deck with the same target takes
    /// focus, anything else opens in the working spot. Callers record the trail
    /// with `push_back` first.
    pub(crate) fn show_deck(&mut self, deck: Deck) {
        if let Err(error) = self.present_deck(deck, None) {
            self.set_status(error.to_string());
        }
    }

    pub(crate) fn show_workspace(&mut self, workspace: Workspace) {
        self.show_deck(self.workspace_deck(workspace));
    }

    pub(crate) fn go_to_deck(&mut self, deck: Deck) -> Result<()> {
        let origin = self
            .layout()
            .find(deck.kind, deck.target)
            .is_none()
            .then(|| self.navigation());
        self.present_deck(deck, origin)
    }

    /// Record the previous layout only after the new target is available.
    fn present_deck(&mut self, deck: Deck, origin: Option<Navigation>) -> Result<()> {
        self.workspace_mut().show_lens(deck)?;
        if let Some(origin) = origin {
            self.workspace_mut().push_navigation(origin);
        }
        self.feedback_mut().clear();
        self.finish_tile_navigation();
        Ok(())
    }

    fn finish_tile_navigation(&mut self) {
        self.sync_selection_from_focused_tile();
        self.reset_midi_pickup();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
    }

    /// Resolve the original hit before performing any action on the focused tile.
    pub(crate) fn focus_tile(&mut self, tile_id: TileId) -> bool {
        let prev = self.workspace().layout.focus();
        // An unpinned graph shows the chosen stage until it has focus, then its own cursor.
        // Start that cursor where the graph is, so a click that takes focus moves nothing.
        let follows = |t: &crate::layout::Tile| !t.pinned && t.deck.kind == DeckKind::Graph;
        if tile_id != prev && self.layout().tile(tile_id).is_some_and(follows) {
            self.adopt_followed_graph_cell(tile_id);
        }
        if !self.workspace_mut().layout.set_focus(tile_id) {
            return false;
        }
        self.sync_selection_from_focused_tile();
        if tile_id != prev {
            self.feedback_mut().clear();
            self.reset_midi_pickup();
        }
        self.sync_view();
        true
    }

    /// Tab and Shift+Tab cycle decks consistently everywhere.
    pub(crate) fn cycle_decks(&mut self, forward: bool) {
        self.feedback_mut().clear();
        self.workspace_mut().layout.cycle(forward);
        self.finish_tile_navigation();
    }

    pub(crate) fn move_deck_focus(&mut self, direction: Direction) {
        self.feedback_mut().clear();
        let moved = self.workspace_mut().layout.move_focus(direction);
        self.finish_tile_navigation();
        if !moved {
            self.set_status("No deck that way");
        }
    }

    pub(crate) fn toggle_tile_pin(&mut self, tile_id: TileId) -> Result<()> {
        let tile = self.layout().tile(tile_id).context("Nothing to pin")?;
        let live_target = (!tile.pinned).then(|| self.displayed_target(&tile.deck));
        if !tile.pinned && tile.deck.kind == DeckKind::Graph && self.layout().focus() != tile_id {
            self.sync_graph_cursors_from_selection(tile_id);
        }
        let pinned = self
            .workspace_mut()
            .layout
            .toggle_pin(tile_id, live_target)
            .context("Nothing to pin")?;
        let label = self.deck_label(self.workspace().layout.deck(tile_id).expect("toggled tile"));
        self.set_status(if pinned {
            format!("Pinned {label} · locked to this target")
        } else {
            format!("Unpinned {label} · follows selection")
        });
        self.sync_view();
        Ok(())
    }

    pub(crate) fn toggle_deck_pin(&mut self) -> Result<()> {
        self.toggle_tile_pin(self.workspace().layout.focus())
    }

    pub(crate) fn split_tile(
        &mut self,
        tile_id: TileId,
        axis: SplitAxis,
        kind: Option<DeckKind>,
    ) -> Result<()> {
        let source_kind = self
            .workspace()
            .layout
            .deck(tile_id)
            .map(|d| d.kind)
            .context("Tile not found")?;
        let next_kind = kind.unwrap_or(match source_kind {
            DeckKind::Rack => DeckKind::Mixer,
            DeckKind::Mixer => DeckKind::Graph,
            _ => DeckKind::Pattern,
        });
        let target = self.live_target_for_kind(next_kind);
        let deck = self.workspace().new_lens(next_kind, target);
        let new_id = self.workspace_mut().split_deck(tile_id, axis, deck)?;
        let label = self.deck_label(self.workspace().layout.deck(new_id).expect("split tile"));
        self.finish_tile_navigation();
        self.set_status(format!("Split tile · added {label}"));
        Ok(())
    }

    pub(crate) fn close_tile(&mut self, tile_id: TileId) -> Result<()> {
        let closed = self.workspace_mut().close_lens(tile_id)?;
        self.set_status(format!("Closed {}", self.deck_label(&closed)));
        self.finish_tile_navigation();
        Ok(())
    }

    pub(crate) fn resize_split(&mut self, split_id: SplitId, ratio: f32) {
        self.workspace_mut().layout.resize_split(split_id, ratio);
    }

    pub(crate) fn dock_tile(&mut self, src: TileId, dst: TileId, zone: DropZone) {
        if self.workspace_mut().layout.dock_tile(src, dst, zone) {
            self.finish_tile_navigation();
            self.set_status(format!("Tiled · {}", zone.label()));
        }
    }

    pub(crate) fn set_tile_kind(&mut self, tile_id: TileId, kind: DeckKind) {
        let target = self.live_target_for_kind(kind);
        if self.workspace_mut().change_lens(tile_id, kind, target) {
            self.finish_tile_navigation();
            self.set_status(format!("Lens → {}", kind.lens_name()));
        }
    }

    pub(crate) fn cycle_tile_kind(&mut self, tile_id: TileId) {
        if let Some(cur) = self.workspace().layout.deck(tile_id).map(|d| d.kind) {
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
        let prev_node = self.selected_node();
        let owners = self.owners();
        owners.workspace.inspect_stage(
            owners.doc.project(),
            tile_id,
            node_id,
            step,
            promote_output,
            owners.session.performance().live_values(),
        )?;
        self.suspend_follow();
        self.workspace_mut().clear_material_query();
        self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        self.sync_view();
        let name = self.project().node_name(node_id);
        self.set_status(format!("Material → {name}"));
        Ok(())
    }

    pub(crate) fn toggle_tile_form(&mut self, tile_id: TileId) {
        if let Some(on) = self.workspace_mut().layout.toggle_tile_form(tile_id) {
            self.set_status(if on {
                "Section Form rail shown"
            } else {
                "Section Form rail hidden"
            });
        }
    }

    pub(crate) fn close_deck(&mut self) -> Result<()> {
        self.close_tile(self.workspace().layout.focus())
    }

    pub(crate) fn only_deck(&mut self) {
        self.workspace_mut().keep_only_focused();
        self.finish_tile_navigation();
        self.set_status("Closed the other tiles");
    }

    fn preset_layout(&self, preset: WorkspacePreset) -> Layout {
        self.workspace()
            .preset_layout(preset, !self.project().racks.is_empty())
    }

    pub(crate) fn apply_workspace_preset(&mut self, preset: WorkspacePreset) {
        self.apply_config_layout(ConfiguredLayout {
            layout: self.preset_layout(preset),
            preset: Some(preset),
        });
        self.set_status(format!("Workspace → {}", preset.label()));
    }

    /// The default Compose setting preserves the current working arrangement.
    pub(crate) fn prepare_config_layout(
        &self,
        preset: u8,
        show_output: bool,
    ) -> Result<ConfiguredLayout> {
        let preset = WorkspacePreset::from_index(preset)
            .filter(|preset| *preset != WorkspacePreset::Compose);
        let mut layout = preset.map_or_else(
            || self.layout().clone(),
            |preset| self.preset_layout(preset),
        );
        layout.set_output_visible(show_output)?;
        Ok(ConfiguredLayout { layout, preset })
    }

    pub(crate) fn apply_config_layout(&mut self, change: ConfiguredLayout) {
        if let Some(preset) = change.preset {
            self.workspace_mut().install_preset(change.layout);
            if preset == WorkspacePreset::SongMap {
                self.sync_graph_cursors_from_selection(self.layout().focus());
            }
            self.finish_tile_navigation();
        } else {
            let focus = self.layout().focus();
            self.workspace_mut().layout = change.layout;
            self.finish_monitor_change(focus);
        }
    }

    /// Apply a saved workspace preset by its configuration index.
    pub(crate) fn apply_layout_preset(&mut self, preset: u8) {
        if let Some(wp) = WorkspacePreset::from_index(preset) {
            self.apply_workspace_preset(wp);
        }
    }

    pub(crate) fn toggle_output_monitor(&mut self) -> Result<Outcome> {
        self.set_monitor_visible(!self.monitor_visible())
    }

    /// Show or hide the Output deck.
    pub(crate) fn set_output_visible(&mut self, visible: bool) -> Result<()> {
        let focus = self.workspace().layout.focus();
        self.workspace_mut().layout.set_output_visible(visible)?;
        self.finish_monitor_change(focus);
        Ok(())
    }

    fn finish_monitor_change(&mut self, focus: TileId) {
        if self.workspace().layout.focus() != focus {
            self.sync_selection_from_focused_tile();
            self.suppress_cross_deck_hover_on_focus();
            self.reset_midi_pickup();
        }
        self.sync_view();
    }

    /// A short name for a deck, for the trail and status messages.
    pub fn deck_label(&self, deck: &Deck) -> String {
        let name = match deck.target {
            Target::Song => None,
            Target::Node(id) => self.node(id).map(Node::display_name),
            Target::Orbit(inst) => inst
                .and_then(|id| self.song_form().resolve(id))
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
            .workspace()
            .back_entries()
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.focused().map(|deck| (deck, Some(i))))
            .chain(self.workspace().layout.focused().map(|deck| (deck, None)));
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

    pub(crate) fn sync_selection_from_focused_tile(&mut self) {
        let previous = self.selected_node();
        let owners = self.owners();
        if let Some(scope) = owners.workspace.activate_focused_lens(owners.doc.project()) {
            self.sync_pattern_pitch_for_switched_node(previous, scope);
        }
    }

    pub(crate) fn sync_view(&mut self) {
        let owners = self.owners();
        owners.workspace.follow_selection(owners.doc.project());
    }

    /// Whether an object inspector deck (`Instrument`, `Effect`, `Lane`, `Placement`, `Channel`) is visible.
    pub fn deck_visible(&self) -> bool {
        self.workspace().layout.active_object_tile_id().is_some()
    }

    /// Whether the active context object deck is pinned in the split layout.
    pub fn deck_pinned(&self) -> bool {
        self.workspace()
            .layout
            .active_object_tile_id()
            .is_some_and(|tile_id| self.workspace().layout.is_pinned(tile_id))
    }

    /// Whether an object inspector deck is zoomed full-screen (`zz`).
    pub fn deck_zoomed(&self) -> bool {
        self.workspace().layout.zoomed()
            && self
                .workspace()
                .layout
                .focused()
                .is_some_and(|d| d.kind.is_object())
    }

    /// Whether a non-object workspace deck (`Arrange`, `Pattern`, `Mixer`, `Bank`, `Sample`, etc.) is zoomed full-screen.
    pub fn workspace_zoomed(&self) -> bool {
        self.workspace().layout.zoomed()
            && !self
                .workspace()
                .layout
                .focused()
                .is_some_and(|d| d.kind.is_object())
    }

    /// Whether the Output Monitor bar is currently present in [`Layout`].
    pub fn monitor_visible(&self) -> bool {
        self.workspace()
            .layout
            .find_kind(DeckKind::Output)
            .is_some()
    }

    /// Whether a deck kind is shown, for views that adapt to their neighbours.
    pub fn deck_visible_kind(&self, kind: DeckKind) -> bool {
        self.workspace().layout.find_kind(kind).is_some()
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
    fn full_pinned_layout_rejects_inspection_without_rebinding_the_score() {
        let mut app = test_app();
        app.only_deck();
        let score = app.layout().focus();
        if !app.layout().is_pinned(score) {
            app.toggle_tile_pin(score).unwrap();
        }
        for _ in 1..layout::MAX_TILES {
            app.split_tile(score, SplitAxis::Vertical, Some(DeckKind::Graph))
                .unwrap();
            app.toggle_deck_pin().unwrap();
        }
        app.focus_tile(score);
        let lane = app.project().lanes[0].id;
        app.set_arrange_cursor(Some(lane), 0);
        assert!(app.selected_placement().is_some());
        app.set_zoomed(true);
        let before = app.layout().clone();
        let trail = app.trail();
        assert!(app.open_deck(DeckKind::Pattern).is_err());
        assert_eq!(app.layout(), &before);
        assert_eq!(app.trail(), trail);
    }

    #[test]
    fn trail_collapses_revisit_cycles_while_preserving_esc_back_navigation() {
        let mut app = test_app();
        let node_id = app.project().nodes[0].id;
        let node_name = app.project().nodes[0].display_name();
        app.apply(Action::SelectNode { node: node_id }).unwrap();

        for _ in 0..8 {
            app.go_to_deck(Deck::song(DeckKind::Mixer)).unwrap();
            app.go_to_deck(Deck::song(DeckKind::Graph)).unwrap();
            app.go_to_deck(Deck::new(DeckKind::Pattern, Target::Node(node_id)))
                .unwrap();
        }

        let trail = app.trail();
        assert_eq!(
            trail,
            vec!["SCORE".to_string(), format!("MATERIAL RACK {node_name}")],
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
            .map(|(_, name)| format!("MATERIAL RACK {name}"))
            .collect();
        assert_eq!(trail, expected);

        // Esc still returns to the immediately previous distinct node.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.selected_node(), Some(created[created.len() - 2].0));
    }

    #[test]
    fn sibling_pinned_racks_keep_independent_tabs_and_slots() {
        let mut app = test_app();
        let rack0 = app.project().voice_racks().next().unwrap().id;
        let rack1 = app.project().voice_racks().nth(1).unwrap().id;
        app.open_rack(RackRef::Rack(rack0)).unwrap();
        let tile0 = app.workspace().layout.focus();
        app.toggle_tile_pin(tile0).unwrap();
        app.set_rack_tab(RackTab::Patchbay);
        app.apply_pointer_op(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SetRackStripScroll(3)),
        )
        .unwrap();

        app.split_tile(tile0, SplitAxis::Horizontal, Some(DeckKind::Rack))
            .unwrap();
        let tile1 = app.workspace().layout.focus();
        app.open_rack(RackRef::Rack(rack1)).unwrap();
        app.toggle_tile_pin(tile1).unwrap();
        app.set_rack_tab(RackTab::Panel);
        app.set_rack_panel_slot(1);
        app.apply_pointer_op(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SetRackStripScroll(0)),
        )
        .unwrap();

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
        assert_eq!(r0.strip_scroll, 3);
        assert_eq!(r1.strip_scroll, 0);
    }

    #[test]
    fn sibling_pinned_patterns_keep_independent_zoom_and_scroll() {
        let mut app = test_app();
        let node0 = app.project().nodes[0].id;
        let node1 = app.project().nodes[1].id;
        app.apply(Action::SelectNode { node: node0 }).unwrap();
        app.show_deck(Deck::new(DeckKind::Pattern, Target::Node(node0)));
        let tile0 = app.workspace().layout.focus();
        app.toggle_tile_pin(tile0).unwrap();
        app.workspace_mut()
            .pattern_state_mut()
            .set_pattern_zoom(2.0);
        app.workspace_mut()
            .pattern_state_mut()
            .set_pattern_v_zoom(1.75);
        app.workspace_mut().pattern_state_mut().pattern_pitch_scroll = 4;

        app.split_tile(tile0, SplitAxis::Horizontal, Some(DeckKind::Pattern))
            .unwrap();
        let tile1 = app.workspace().layout.focus();
        app.apply(Action::SelectNode { node: node1 }).unwrap();
        app.toggle_tile_pin(tile1).unwrap();
        app.workspace_mut()
            .pattern_state_mut()
            .set_pattern_zoom(1.0);
        app.workspace_mut()
            .pattern_state_mut()
            .set_pattern_v_zoom(0.85);
        app.workspace_mut().pattern_state_mut().pattern_pitch_scroll = -3;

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
        let orig_node = app.selected_node();
        app.create_root_material_in_tile(None, crate::RootMaterialKind::Notes)
            .unwrap();
        let created_node = app
            .selected_node()
            .expect("newly created root material selected");
        assert_ne!(Some(created_node), orig_node);

        app.apply(Action::Undo).unwrap();
        assert!(app.node(created_node).is_none());
        assert_eq!(app.selected_node(), orig_node);

        app.apply(Action::Redo).unwrap();
        assert!(app.node(created_node).is_some());
        assert_eq!(
            app.selected_node(),
            Some(created_node),
            "Redo must restore selection to the re-created material node"
        );
    }
}
