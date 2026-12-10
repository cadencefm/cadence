//! The session's side of decks: opening, pinning and focusing them, keeping
//! the focused deck's view state in the session where every key handler reads
//! it, and letting an unpinned working deck follow the selection.
//!
//! `workspace()`, `focus()`, and focused-canvas queries are computed directly
//! from `self.layout`, with zero mutable shadow fields to drift out of sync.
use super::layout::{
    Deck, DeckKind, DeckState, Direction, DropZone, Layout, SplitAxis, SplitId, Target, TileId,
    WorkspacePreset,
};
use super::*;

/// Maximum number of breadcrumb entries projected into the UI trail bar.
const MAX_TRAIL_CRUMBS: usize = 6;

impl App {
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The currently focused deck's kind (single source of truth for key dispatch).
    pub fn focused_deck_kind(&self) -> Option<DeckKind> {
        self.layout.focused().map(|d| d.kind)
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
        self.layout
            .focused()
            .and_then(main)
            .or_else(|| {
                self.layout
                    .tiles()
                    .into_iter()
                    .filter(|t| !t.pinned)
                    .find_map(|t| main(&t.deck))
            })
            .or_else(|| self.layout.tiles().into_iter().find_map(|t| main(&t.deck)))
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
        selected_instrument: Option<Id>,
    ) -> Layout {
        let pat = Deck::new(
            DeckKind::Pattern,
            selected_node.map_or(Target::Song, Target::Node),
        );
        let inst =
            selected_instrument.map(|id| Deck::new(DeckKind::Instrument, Target::Instrument(id)));
        Layout::from_preset(WorkspacePreset::Compose, pat, inst)
    }

    pub(super) fn reset_layout(&mut self) {
        self.layout = Self::default_layout_for(self.selected_node, self.selected_instrument);
        self.load_focused();
        self.sync_view();
    }

    /// Resolve the current live target for any lens kind so `Follow` tiles, `Pin` snapshots,
    /// `Split`, and in-place lens switches stay strictly coherent.
    pub(crate) fn live_target_for_kind(&self, kind: DeckKind) -> Target {
        match kind {
            DeckKind::Pattern => self.selected_node.map_or(Target::Song, Target::Node),
            DeckKind::Sample => self
                .selected_instrument
                .and_then(|id| self.sampler_target_for_instrument(id))
                .map_or(Target::Song, |(instrument, zone, module)| Target::Sample {
                    instrument,
                    zone,
                    module,
                }),
            DeckKind::Instrument => self
                .selected_instrument
                .map_or(Target::Song, Target::Instrument),
            DeckKind::Lane => self.selected_lane.map_or(Target::Song, Target::Lane),
            DeckKind::Placement => self
                .selected_placement
                .map_or(Target::Song, Target::Placement),
            DeckKind::Section => self
                .section_at_cursor()
                .map_or(Target::Song, |s| Target::Section(s.instance)),
            DeckKind::Channel => {
                let mixer = self
                    .layout
                    .focused()
                    .is_some_and(|d| d.kind == DeckKind::Mixer);
                if mixer {
                    Target::Channel(self.selected_channel)
                } else {
                    self.selected_instrument
                        .and_then(|id| self.instrument(id))
                        .map_or(Target::Channel(self.selected_channel), |i| {
                            Target::Channel(ChannelRef::Channel(i.channel))
                        })
                }
            }
            DeckKind::Effect => match self.detail {
                Detail::Effect(id) => Target::Effect(id),
                _ => {
                    let mixer = &self.doc.project().mixer;
                    let active_ch = self
                        .selected_instrument
                        .and_then(|id| self.instrument(id))
                        .map(|i| ChannelRef::Channel(i.channel))
                        .unwrap_or(self.selected_channel);
                    let active_ch_insert = match active_ch {
                        ChannelRef::Master => mixer.master.inserts.first(),
                        ChannelRef::Channel(cid) => mixer
                            .channels
                            .iter()
                            .find(|c| c.id == cid)
                            .and_then(|c| c.inserts.first()),
                    };
                    active_ch_insert
                        .or_else(|| mixer.all_inserts().next())
                        .map_or(Target::Song, |d| Target::Effect(d.id))
                }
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
            Detail::Instrument(id) => (DeckKind::Instrument, Target::Instrument(id)),
            Detail::Placement(id) => (DeckKind::Placement, Target::Placement(id)),
            Detail::Section(id) => (DeckKind::Section, Target::Section(id)),
            Detail::Lane(id) => (DeckKind::Lane, Target::Lane(id)),
            Detail::Channel(channel) => (DeckKind::Channel, Target::Channel(channel)),
            Detail::Effect(id) => (DeckKind::Effect, Target::Effect(id)),
        };
        Some(Deck::new(kind, target))
    }

    pub(crate) fn deck_detail(deck: &Deck) -> Detail {
        match deck.target {
            Target::Instrument(id) => Detail::Instrument(id),
            Target::Placement(id) => Detail::Placement(id),
            Target::Section(id) => Detail::Section(id),
            Target::Lane(id) => Detail::Lane(id),
            Target::Channel(channel) => Detail::Channel(channel),
            Target::Effect(id) => Detail::Effect(id),
            Target::Song | Target::Node(_) | Target::Sample { .. } => Detail::None,
        }
    }

    /// Clear any stale cross-deck pointer hover state and latch cross-deck hover suppression
    /// after an explicit deck or split-pane focus switch (`1..5`, `Tab`/`Shift+Tab`, `G` Go Pie)
    /// until the next physical pointer movement.
    pub fn suppress_cross_deck_hover_on_focus(&mut self) {
        let focused_tile = self.layout.focus();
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
        self.stash_focused();
        self.layout.show(deck);
        self.load_focused();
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
        if self.layout.find(deck.kind, deck.target).is_none() {
            self.push_back();
        }
        self.show_deck(deck);
    }

    /// Tab and Shift+Tab cycle decks consistently everywhere.
    pub(super) fn cycle_decks(&mut self, forward: bool) {
        self.stash_focused();
        self.layout.cycle(forward);
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
    }

    pub(super) fn move_deck_focus(&mut self, direction: Direction) {
        self.stash_focused();
        let moved = self.layout.move_focus(direction);
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        if !moved {
            self.status = "No deck that way".into();
        }
    }

    pub(crate) fn toggle_tile_pin(&mut self, tile_id: TileId) -> Result<()> {
        self.stash_focused();
        let kind = self
            .layout
            .deck(tile_id)
            .map(|d| d.kind)
            .context("Nothing to pin")?;
        let live_target = if self.layout.is_pinned(tile_id) {
            None
        } else {
            Some(self.live_target_for_kind(kind))
        };
        let pinned = self
            .layout
            .toggle_pin(tile_id, live_target)
            .context("Nothing to pin")?;
        let label = self.deck_label(self.layout.deck(tile_id).expect("toggled tile"));
        self.status = if pinned {
            format!("Pinned {label} · locked to this target")
        } else {
            format!("Unpinned {label} · follows selection")
        };
        self.sync_view();
        Ok(())
    }

    pub(super) fn toggle_deck_pin(&mut self) -> Result<()> {
        self.toggle_tile_pin(self.layout.focus())
    }

    pub(crate) fn split_tile(
        &mut self,
        tile_id: TileId,
        axis: SplitAxis,
        kind: Option<DeckKind>,
    ) -> Result<()> {
        self.stash_focused();
        let source_kind = self
            .layout
            .deck(tile_id)
            .map(|d| d.kind)
            .context("Tile not found")?;
        let next_kind = kind.unwrap_or(match source_kind {
            DeckKind::Arrange => DeckKind::Pattern,
            DeckKind::Pattern => DeckKind::Pattern,
            DeckKind::Instrument => DeckKind::Mixer,
            DeckKind::Mixer => DeckKind::Graph,
            _ => DeckKind::Pattern,
        });
        let target = self.live_target_for_kind(next_kind);
        let new_id = self
            .layout
            .split_tile(tile_id, axis, Deck::new(next_kind, target))
            .context("Maximum tile count reached")?;
        let label = self.deck_label(self.layout.deck(new_id).expect("split tile"));
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = format!("Split tile · added {label}");
        Ok(())
    }

    pub(crate) fn close_tile(&mut self, tile_id: TileId) -> Result<()> {
        self.stash_focused();
        let closed = self
            .layout
            .close_tile(tile_id)
            .context("Cannot close the last remaining tile")?;
        self.status = format!("Closed {}", self.deck_label(&closed));
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        Ok(())
    }

    pub(crate) fn resize_split(&mut self, split_id: SplitId, ratio: f32) {
        self.layout.resize_split(split_id, ratio);
    }

    pub(crate) fn dock_tile(&mut self, src: TileId, dst: TileId, zone: DropZone) {
        self.stash_focused();
        if self.layout.dock_tile(src, dst, zone) {
            self.load_focused();
            self.sync_view();
            self.suppress_cross_deck_hover_on_focus();
            self.status = format!("Tiled · {}", zone.label());
        }
    }

    pub(crate) fn set_tile_kind(&mut self, tile_id: TileId, kind: DeckKind) {
        self.stash_focused();
        let target = self.live_target_for_kind(kind);
        if self.layout.set_tile_kind(tile_id, kind, target) {
            self.load_focused();
            self.sync_view();
            self.suppress_cross_deck_hover_on_focus();
            self.status = format!("Lens → {}", kind.lens_name());
        }
    }

    pub(crate) fn cycle_tile_kind(&mut self, tile_id: TileId) {
        if let Some(cur) = self.layout.deck(tile_id).map(|d| d.kind) {
            self.set_tile_kind(tile_id, cur.next_switch_kind());
        }
    }

    pub(crate) fn toggle_tile_tree(&mut self, tile_id: TileId) {
        if let Some(on) = self.layout.toggle_tile_tree(tile_id) {
            self.status = if on {
                "Material Tree shown".into()
            } else {
                "Material Tree hidden".into()
            };
        }
    }

    /// Inspect `node_id` inside `tile_id` (updating only that tile if it is pinned, or syncing
    /// Follow tiles if unpinned), keeping focus squarely on `tile_id`.
    pub(crate) fn select_pattern_node_in_tile(
        &mut self,
        tile_id: TileId,
        node_id: Id,
    ) -> Result<()> {
        ensure!(self.node(node_id).is_some(), "Node missing");
        let prev_node = self.selected_node;
        self.stash_focused();
        self.suspend_follow();
        let is_pinned = self.layout.is_pinned(tile_id);
        if let Some(tile) = self.layout.tile_mut(tile_id) {
            tile.deck.kind = DeckKind::Pattern;
            tile.deck.target = Target::Node(node_id);
            tile.deck.state.local = None;
            tile.deck.state.cursor = 0;
            tile.deck.state.source_cursor = 0;
        }
        self.layout.set_focus(tile_id);
        self.selected_node = Some(node_id);
        self.scope = EditScope::Definition;
        self.cursor = 0;
        self.source_cursor = 0;
        self.query.clear();
        self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        if !is_pinned {
            self.follow_deck();
        } else {
            self.sync_view();
        }
        let name = self
            .node(node_id)
            .map_or_else(|| "Pattern".into(), Node::display_name);
        self.status = format!("Pattern → {name}");
        Ok(())
    }

    pub(crate) fn toggle_tile_form(&mut self, tile_id: TileId) {
        if let Some(on) = self.layout.toggle_tile_form(tile_id) {
            self.status = if on {
                "Section Form rail shown".into()
            } else {
                "Section Form rail hidden".into()
            };
        }
    }

    pub(super) fn close_deck(&mut self) -> Result<()> {
        self.close_tile(self.layout.focus())
    }

    pub(super) fn only_deck(&mut self) {
        self.stash_focused();
        self.layout.only();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = "Closed the other tiles".into();
    }

    pub(super) fn toggle_deck_zoom(&mut self) {
        self.layout.toggle_zoom();
        self.sync_view();
    }

    /// Apply one of the 4 curated BSP workspace presets (`Compose`, `Sound Design`, `Mix`, `Song Map`).
    pub(crate) fn apply_workspace_preset(&mut self, preset: WorkspacePreset) {
        self.stash_focused();
        self.back.clear();
        let pat_deck = self.workspace_deck(Workspace::Pattern);
        let inst_deck = self
            .selected_instrument
            .map(|id| Deck::new(DeckKind::Instrument, Target::Instrument(id)));
        self.layout = Layout::from_preset(preset, pat_deck, inst_deck);
        if preset == WorkspacePreset::SongMap {
            self.sync_graph_cursors_from_selection();
        }
        self.load_focused();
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
            self.layout.set_zoom(false);
            self.layout.pin_deck(Deck::song(DeckKind::Output));
        } else {
            self.layout.close_kind(DeckKind::Output);
        }
        self.sync_view();
    }

    /// A short name for a deck, for the trail and status messages.
    pub fn deck_label(&self, deck: &Deck) -> String {
        let name = match deck.target {
            Target::Song => None,
            Target::Node(id) => self.node(id).map(Node::display_name),
            Target::Sample {
                instrument, zone, ..
            } => self.instrument(instrument).map(|inst| {
                if inst.rack.zones.len() > 1 {
                    let zn = inst.rack.zone(zone).map_or("Zone", |z| z.name.as_str());
                    format!("{} · {zn}", inst.name)
                } else {
                    inst.name.clone()
                }
            }),
            Target::Instrument(id) => self.instrument(id).map(|i| i.name.clone()),
            Target::Lane(id) => self.lane(id).map(|l| l.name.clone()),
            Target::Placement(id) => self.block(id).and_then(|block| {
                let lane = self.lane(block.lane)?;
                match &block.kind {
                    BlockKind::Play { placement, .. } => self
                        .node(placement.node)
                        .map(|n| format!("{} on {}", n.display_name(), lane.name)),
                    BlockKind::Silence { .. } => Some(format!("Silence on {}", lane.name)),
                }
            }),
            Target::Section(id) => self
                .resolve_placed_section_for_id(id)
                .map(|p| p.name)
                .or_else(|| self.doc.project().section(id).map(|s| s.name.clone())),
            Target::Channel(channel) => Some(self.channel_name(channel).to_string()),
            Target::Effect(id) => self.effect(id).map(|(_, d)| d.name.clone()),
        };
        match name {
            Some(name) => format!("{} {name}", deck.kind.label()),
            None => deck.kind.label().into(),
        }
    }

    /// The collapsed, bounded trail entries pairing each visible breadcrumb label with
    /// its backing index in `self.back` (`None` for the current rightmost crumb).
    pub(crate) fn trail_entries(&self) -> Vec<(String, Option<usize>)> {
        let raw = self
            .back
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.layout.focused().map(|deck| (deck, Some(i))))
            .chain(self.layout.focused().map(|deck| (deck, None)));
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

    /// Save the session's view state into the focused tile before focus moves.
    pub(crate) fn stash_focused(&mut self) {
        if let Some(id) = self.active_rack_ui_instrument {
            self.rack_ui_by_instrument.insert(id, self.rack_ui);
        }
        let mut state = DeckState {
            cursor: self.cursor,
            source_cursor: self.source_cursor,
            control_cursor: self.control_cursor,
            local: match self.scope {
                EditScope::Placement(id) => Some(id),
                EditScope::Definition => None,
            },
            pattern_zoom_bits: 0,
            pattern_v_zoom_bits: 0,
            pattern_pitch_scroll: self.view_state.pattern_pitch_scroll,
            pattern_step_scroll: self.view_state.pattern_step_scroll,
        };
        state.set_pattern_zoom(self.view_state.pattern_zoom);
        state.set_pattern_v_zoom(self.view_state.pattern_v_zoom);
        let selected = self.selected_node;
        // Only an unpinned (Follow) tile tracks the selection as its target; a pinned tile keeps its own.
        let follow = !self.layout.is_pinned(self.layout.focus());
        if let Some(deck) = self.layout.focused_mut() {
            match deck.kind {
                DeckKind::Pattern => {
                    if let (true, Some(id)) = (follow, selected) {
                        deck.target = Target::Node(id);
                    }
                    deck.state = state;
                }
                kind if kind.is_object() => deck.state.control_cursor = state.control_cursor,
                _ => {}
            }
        }
    }

    /// Load the focused tile's view state into the session.
    pub(crate) fn load_focused(&mut self) {
        let Some(deck) = self.layout.focused().copied() else {
            return;
        };
        match (deck.kind, deck.target) {
            (DeckKind::Pattern, Target::Node(id)) => {
                let prev_node = self.selected_node;
                self.selected_node = Some(id);
                self.cursor = deck.state.cursor;
                self.source_cursor = deck.state.source_cursor;
                self.view_state.pattern_zoom = deck.state.pattern_zoom();
                self.view_state.pattern_v_zoom = deck.state.pattern_v_zoom();
                self.view_state.pattern_pitch_scroll = deck.state.pattern_pitch_scroll;
                self.view_state.pattern_step_scroll = deck.state.pattern_step_scroll;
                self.scope = deck
                    .state
                    .local
                    .filter(|p| self.placement(*p).is_some())
                    .map_or(EditScope::Definition, EditScope::Placement);
                self.sync_pattern_pitch_for_switched_node(prev_node, self.scope);
            }
            (DeckKind::Instrument, Target::Instrument(id)) => {
                self.control_cursor = deck.state.control_cursor;
                self.sync_active_rack_ui(Some(id));
            }
            (kind, _) if kind.is_object() => self.control_cursor = deck.state.control_cursor,
            _ => {}
        }
    }

    /// Every unpinned (`Follow`) tile tracks the current selection while another tile has focus.
    fn follow_selection(&mut self) {
        let pat_target = self.selected_node.map(Target::Node);
        let sample_target = self
            .selected_instrument
            .and_then(|id| self.sampler_target_for_instrument(id))
            .map(|(instrument, zone, module)| Target::Sample {
                instrument,
                zone,
                module,
            });
        let inst_target = self.selected_instrument.map(Target::Instrument);
        let lane_target = self.selected_lane.map(Target::Lane);
        let placement_target = self.selected_placement.map(Target::Placement);
        let section_target = self
            .section_at_cursor()
            .map(|s| Target::Section(s.instance));
        let channel_target = if self
            .layout
            .focused()
            .is_some_and(|d| d.kind == DeckKind::Mixer)
        {
            Some(Target::Channel(self.selected_channel))
        } else {
            self.selected_instrument
                .and_then(|id| self.instrument(id))
                .map(|i| Target::Channel(ChannelRef::Channel(i.channel)))
        };

        self.layout.retarget_unpinned(|tile| match tile.deck.kind {
            DeckKind::Pattern => pat_target,
            DeckKind::Sample => sample_target,
            DeckKind::Instrument => inst_target,
            DeckKind::Lane => lane_target,
            DeckKind::Placement => placement_target,
            DeckKind::Section => section_target,
            DeckKind::Channel => channel_target,
            _ => None,
        });
    }

    /// Authoritative context object tile `(tile_id, deck)` derived directly from [`Layout`]:
    /// focused object tile, else first unpinned object tile, else first pinned object tile.
    fn context_object_tile(&self) -> Option<(TileId, Deck)> {
        let focused_id = self.layout.focus();
        if let Some(deck) = self
            .layout
            .deck(focused_id)
            .filter(|d| d.kind.is_object())
            .copied()
        {
            return Some((focused_id, deck));
        }
        let tiles = self.layout.tiles();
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
            .is_some_and(|(tile_id, _)| self.layout.is_pinned(tile_id))
    }

    /// Whether an object inspector deck is zoomed full-screen (`zz`).
    pub fn deck_zoomed(&self) -> bool {
        self.layout.zoomed() && self.layout.focused().is_some_and(|d| d.kind.is_object())
    }

    /// Whether a non-object workspace deck (`Arrange`, `Pattern`, `Mixer`, `Bank`, `Sample`, etc.) is zoomed full-screen.
    pub fn workspace_zoomed(&self) -> bool {
        self.layout.zoomed() && !self.layout.focused().is_some_and(|d| d.kind.is_object())
    }

    /// Whether the Output Monitor bar is currently present in [`Layout`].
    pub fn monitor_visible(&self) -> bool {
        self.layout.find_kind(DeckKind::Output).is_some()
    }

    /// Derive the context-deck `detail` cursor from [`Layout`] and sync per-instrument `RackUiState`.
    pub(super) fn sync_view(&mut self) {
        self.follow_selection();
        self.detail = self
            .context_object_tile()
            .map_or(Detail::None, |(_, deck)| Self::deck_detail(&deck));
        let active_inst = match self.layout.focused() {
            Some(Deck {
                kind: DeckKind::Instrument,
                target: Target::Instrument(id),
                ..
            }) => Some(*id),
            _ => self.selected_instrument,
        };
        self.sync_active_rack_ui(active_inst);
    }

    /// Drop decks whose objects were deleted.
    pub(super) fn retain_decks(&mut self) {
        let project = self.doc.project();
        let exists = |deck: &Deck| match deck.target {
            Target::Song => true,
            Target::Node(id) => project.node(id).is_some(),
            Target::Sample {
                instrument,
                zone,
                module,
            } => project
                .instrument(instrument)
                .and_then(|i| i.rack.zone(zone))
                .and_then(|z| z.module(module))
                .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_))),
            Target::Instrument(id) => project.instrument(id).is_some(),
            Target::Lane(id) => project.lane(id).is_some(),
            Target::Placement(id) => project.block(id, None).is_some(),
            Target::Section(id) => {
                project
                    .instances
                    .iter()
                    .any(|i| i.id == id && project.section(i.section).is_some())
                    || project.section(id).is_some()
            }
            Target::Channel(ChannelRef::Channel(id)) => {
                project.mixer.channels.iter().any(|c| c.id == id)
            }
            Target::Channel(_) => true,
            Target::Effect(id) => project
                .mixer
                .channels
                .iter()
                .flat_map(|c| &c.inserts)
                .chain(&project.mixer.master.inserts)
                .any(|d| d.id == id),
        };
        let layout = &mut self.layout;
        layout.retain(exists);
        let project = self.doc.project();
        self.rack_ui_by_instrument
            .retain(|id, _| project.instrument(*id).is_some());
        if self
            .active_rack_ui_instrument
            .is_some_and(|id| project.instrument(id).is_none())
        {
            self.active_rack_ui_instrument = None;
        }
    }

    /// Whether a deck kind is shown, for views that adapt to their neighbours.
    pub fn deck_visible_kind(&self, kind: DeckKind) -> bool {
        self.layout.find_kind(kind).is_some()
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
        let inst0 = app.project().instruments[0].id;
        let inst1 = app.project().instruments[1].id;
        app.open_instrument(inst0).unwrap();
        let tile0 = app.layout.focus();
        app.toggle_tile_pin(tile0).unwrap();
        app.rack_ui.tab = RackTab::Patchbay;
        app.rack_ui.strip_scroll = 3;

        app.split_tile(tile0, SplitAxis::Horizontal, Some(DeckKind::Instrument))
            .unwrap();
        let tile1 = app.layout.focus();
        // Retarget tile1 to inst1 cleanly and pin it on Panel tab.
        app.selected_instrument = Some(inst1);
        app.sync_view();
        app.toggle_tile_pin(tile1).unwrap();
        app.rack_ui.tab = RackTab::Panel;
        app.rack_ui.panel_slot = 1;
        app.rack_ui.strip_scroll = 0;

        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        let slot0 = fv.decks.iter().find(|d| d.id == tile0).unwrap();
        let slot1 = fv.decks.iter().find(|d| d.id == tile1).unwrap();
        let crate::view::DeckView::Instrument(v0) = &slot0.view else {
            panic!("expected Instrument view on tile0");
        };
        let crate::view::DeckView::Instrument(v1) = &slot1.view else {
            panic!("expected Instrument view on tile1");
        };
        assert_eq!(v0.id, inst0);
        assert_eq!(v1.id, inst1);
        let crate::view::InstrumentVisualView::Rack(r0) = &v0.visual else {
            panic!("expected Rack visual on tile0");
        };
        let crate::view::InstrumentVisualView::Rack(r1) = &v1.visual else {
            panic!("expected Rack visual on tile1");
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
        let tile0 = app.layout.focus();
        app.toggle_tile_pin(tile0).unwrap();
        app.view_state.pattern_zoom = 2.0;
        app.view_state.pattern_v_zoom = 1.75;
        app.view_state.pattern_pitch_scroll = 4;

        app.split_tile(tile0, SplitAxis::Horizontal, Some(DeckKind::Pattern))
            .unwrap();
        let tile1 = app.layout.focus();
        app.selected_node = Some(node1);
        app.sync_view();
        app.toggle_tile_pin(tile1).unwrap();
        app.view_state.pattern_zoom = 1.0;
        app.view_state.pattern_v_zoom = 0.85;
        app.view_state.pattern_pitch_scroll = -3;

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
