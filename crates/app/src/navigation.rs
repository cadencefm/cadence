//! Selection, focus, the context deck and back navigation.
use super::*;
#[cfg(test)]
use cadence_core::domain::{NoteGate, Velocity};

impl App {
    pub(super) fn navigation(&self) -> Navigation {
        Navigation {
            layout: self.workspace.layout.clone(),
            fallback_pattern_state: self.workspace.fallback_pattern_state,
            fallback_rack_ui: self.workspace.fallback_rack_ui,
            fallback_score_state: self.workspace.fallback_score_state,
            fallback_control_cursor: self.workspace.fallback_control_cursor,
            arrange: ArrangeNav {
                view: self.arrange_ui.view,
                step: self.arrange_ui.step,
                event: self.arrange_ui.event,
                pitch_anchor: self.arrange_ui.pitch_anchor,
                source_cursor: self.arrange_ui.source_cursor,
                inspecting: self.is_arrangement_inspection(),
            },
            selection: SelectionNav {
                node: self.selected_node,
                lane: self.selected_lane,
                placement: self.selected_placement,
                rack: self.selected_rack,
            },
            cursors: CursorNav {
                note_voice: self.note_voice,
                mixer_slot: self.view_state.mixer_slot,
                macro_binding: self.view_state.macro_binding_cursor,
            },
            query: self.query.clone(),
        }
    }
    pub(super) fn restore_navigation(&mut self, n: Navigation) {
        let next_scope = n
            .layout
            .active_tile_id_for_kind(layout::DeckKind::Pattern)
            .and_then(|id| n.layout.deck(id))
            .map_or(
                n.fallback_pattern_state
                    .material
                    .edit_scope
                    .local_placement(),
                |d| d.state.material.edit_scope.local_placement(),
            );
        let next_cursor = n
            .layout
            .active_tile_id_for_kind(layout::DeckKind::Pattern)
            .and_then(|id| n.layout.deck(id))
            .map_or(n.fallback_pattern_state.cursor, |d| d.state.cursor);
        if self.selected_node != n.selection.node
            || self
                .workspace
                .pattern_state()
                .material
                .edit_scope
                .local_placement()
                != next_scope
            || self.workspace.pattern_state().cursor != next_cursor
            || self.arrange_ui.step != n.arrange.step
            || self.selected_lane != n.selection.lane
            || self.selected_placement != n.selection.placement
        {
            self.suspend_follow();
        }
        self.arrange_ui.view = n.arrange.view;
        self.arrange_ui.step = n.arrange.step;
        self.arrange_ui.event = n.arrange.event;
        self.arrange_ui.pitch_anchor = n.arrange.pitch_anchor;
        self.arrange_ui.pitch_lane = n.selection.lane;
        self.arrange_ui.source_cursor = n.arrange.source_cursor;
        if n.arrange.inspecting {
            self.open_sheet_overlay(crate::state::ActiveOverlay::ArrangementInspect);
        }
        self.selected_node = n.selection.node;
        self.selected_lane = n.selection.lane;
        self.selected_placement = n.selection.placement;
        self.selected_rack = n.selection.rack;
        self.note_voice = n.cursors.note_voice;
        self.view_state.mixer_slot = n.cursors.mixer_slot;
        self.view_state.macro_binding_cursor = n.cursors.macro_binding;
        self.query = n.query;
        self.workspace.layout = n.layout;
        self.workspace.fallback_pattern_state = n.fallback_pattern_state;
        self.workspace.fallback_rack_ui = n.fallback_rack_ui;
        self.workspace.fallback_score_state = n.fallback_score_state;
        self.workspace.fallback_control_cursor = n.fallback_control_cursor;
        // Derive the view first, so selection repair sees the restored decks.
        self.sync_view();
        self.normalize_focus();
    }
    pub(super) fn push_back(&mut self) {
        self.workspace.back.push(self.navigation());
        if self.workspace.back.len() > 32 {
            self.workspace.back.remove(0);
        }
    }
    /// Open an object's deck in the working spot, or focus it where it is.
    pub(super) fn show_detail(&mut self, detail: Detail) {
        if let Some(deck) = Self::object_deck(detail) {
            self.show_deck(deck);
        }
    }
    pub(super) fn select_library_node(&mut self, node: Option<Id>) {
        if self.selected_node == node {
            return;
        }
        self.suspend_follow();
        if matches!(self.workspace.pattern_scope(), EditScope::Placement(_))
            && !self.overlays.has_search_origin()
        {
            self.push_back();
        }
        self.selected_node = node;
        self.workspace.set_pattern_scope(EditScope::Definition);
        self.workspace.pattern_state_mut().cursor = 0;
        self.workspace.pattern_state_mut().source_cursor = 0;
        self.workspace.pattern_state_mut().pattern_pitch_scroll = 0;
        self.view_state.pattern_pitch_range_lock = None;
        if let Some(id) = node {
            self.sync_kit_octave_for_node(id, EditScope::Definition, true);
        }
    }
    pub(super) fn follow_deck(&mut self) {
        self.sync_view();
    }
    /// Open the selection's sound, lane or channel in a deck, or close the
    /// object deck that has focus.
    pub(super) fn set_deck_visible(&mut self, visible: bool) -> Result<()> {
        if visible {
            // An object deck already on screen takes focus, pinned ones first.
            let tiles = self.workspace.layout.tiles();
            let shown = tiles
                .iter()
                .find(|t| t.pinned && t.deck.kind.is_object())
                .or_else(|| tiles.iter().find(|t| t.deck.kind.is_object()))
                .map(|t| t.deck);
            if let Some(deck) = shown {
                self.show_deck(deck);
                return Ok(());
            }
            let target = if self.workspace() == Workspace::Mixer {
                Detail::Rack(self.selected_rack)
            } else if let Some(id) = self.selected_voice_rack_id() {
                Detail::Rack(RackRef::Rack(id))
            } else {
                Detail::Rack(self.selected_rack)
            };
            self.push_back();
            self.show_detail(target);
            self.status = "Deck open".into();
        } else if self
            .workspace
            .layout
            .focused()
            .is_some_and(|d| d.kind.is_object())
        {
            self.close_deck()?;
        }
        Ok(())
    }
    pub(super) fn pin_deck(&mut self, pinned: bool) -> Result<()> {
        let focused = self.workspace.layout.focus();
        if self.workspace.layout.is_pinned(focused) != pinned {
            self.toggle_deck_pin()?;
        }
        Ok(())
    }
    pub(super) fn cycle_focus(&mut self) {
        self.cycle_decks(true);
    }
    pub(super) fn zoom_active(&mut self) {
        self.toggle_deck_zoom();
    }

    #[cfg(test)]
    pub(crate) fn step_pattern_source(&mut self, delta: isize) {
        let sources = self
            .selected_node_object()
            .map(|n| n.body.sources())
            .unwrap_or_default();
        if sources.is_empty() {
            return;
        }
        let next = (self.workspace.pattern_state().source_cursor as isize + delta)
            .clamp(0, sources.len() as isize - 1) as usize;
        self.workspace.pattern_state_mut().source_cursor = next;
        if let Some(src) = self.node(sources[next]) {
            self.status = format!(
                "Source {}/{}: {} ({}) · Enter opens",
                next + 1,
                sources.len(),
                src.display_name(),
                kind_label(&src.body),
            );
        }
    }
    pub(super) fn navigate_edge(&mut self, end: bool) {
        if matches!(
            self.focused_canvas(),
            Some(Workspace::Arrange | Workspace::Pattern)
        ) {
            self.suspend_follow();
        }
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Bank) => {
                if !self.bank_target_is_material() {
                    let count = self.doc.project().lanes.len();
                    if count > 0 {
                        self.view_state.bank_lane_idx = if end { count - 1 } else { 0 };
                        self.view_state.bank_lane_follow_selection = true;
                        self.view_state.bank_lane_scroll = if end { count } else { 0 };
                        self.sync_bank_part_selection();
                    }
                } else {
                    let (node, total) = {
                        let nodes = self.visible_nodes();
                        let picked = if end { nodes.last() } else { nodes.first() }.map(|n| n.id);
                        (picked, nodes.len())
                    };
                    self.view_state.bank_material_follow_selection = true;
                    self.view_state.bank_material_scroll = if end { total } else { 0 };
                    self.select_library_node(node);
                }
            }
            Some(kind) if kind.is_object() => {
                if matches!(self.detail, Detail::Rack(_))
                    && self.workspace.rack_ui().tab == RackTab::Patchbay
                {
                    if let Some(patch) = self
                        .detail_voice_rack_id()
                        .and_then(|id| self.voice_patch(id))
                    {
                        let zone_idx = self.active_zone_index(patch);
                        if let Some(zone) = patch.zones.get(zone_idx).cloned() {
                            self.rack_patchbay_navigate_edge(&zone, end);
                        }
                    }
                    return;
                }
                self.workspace.set_control_cursor(if end {
                    self.control_descriptors().len().saturating_sub(1)
                } else {
                    0
                });
            }
            Some(layout::DeckKind::Pattern) => {
                self.workspace.pattern_state_mut().cursor = if end {
                    self.current_length().saturating_sub(1)
                } else {
                    0
                };
            }
            Some(layout::DeckKind::Sample) => {
                self.navigate_sample_deck_edge(end);
                return;
            }
            Some(layout::DeckKind::Arrange) => {
                self.arrange_ui.step = if end {
                    let project = self.doc.project();
                    if self.arrange_ui.view == ArrangeView::Placements {
                        project
                            .bar_map()
                            .bar_start(project.bars.get().saturating_sub(1))
                            as u32
                    } else {
                        project.arrangement_steps().saturating_sub(1) as u32
                    }
                } else {
                    0
                };
                self.select_at_cursor();
            }
            Some(layout::DeckKind::Mixer) => {
                let racks = self.all_racks();
                if let Some(&rack) = if end { racks.last() } else { racks.first() } {
                    self.selected_rack = rack;
                    self.clamp_mixer_slot();
                }
            }
            Some(layout::DeckKind::Midi) => {
                if self.capture.devices.tab == DevicesTab::Audio {
                    let total = AudioDeckRow::ALL.len();
                    self.capture.devices.cursor = if end { total.saturating_sub(1) } else { 0 };
                } else {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                    self.capture.midi.cursor = if end { total.saturating_sub(1) } else { 0 };
                }
            }
            Some(layout::DeckKind::Graph) => {
                let lengths = self.graph_column_lengths();
                let (col, row) = self.graph_cursor();
                let len = lengths.get(*col).copied().unwrap_or(0);
                *row = if end { len.saturating_sub(1) } else { 0 };
            }
            Some(layout::DeckKind::Take) => {
                let total_bars = self.current_take().map_or(0, |t| t.bars() as usize);
                self.session.takes.cursor_bar = if end { total_bars.saturating_sub(1) } else { 0 };
                self.sync_take_visual_marks();
            }
            Some(layout::DeckKind::Macros) => {
                self.view_state.macro_cursor = if end {
                    cadence_core::macros::MAX_PROJECT_MACROS - 1
                } else {
                    0
                };
                self.view_state.macro_binding_cursor = None;
                self.status = self.macro_slot_status(self.view_state.macro_cursor as u8);
            }
            _ => return,
        }
        self.follow_deck();
    }

    pub(super) fn normalize_focus(&mut self) {
        if self.selected_node.is_none_or(|id| self.node(id).is_none()) {
            let project = self.doc.project();
            self.selected_node = project
                .nodes
                .iter()
                .find(|n| n.is_named())
                .or_else(|| project.nodes.first())
                .map(|n| n.id);
        }
        if self.selected_lane.is_none_or(|id| self.lane(id).is_none()) {
            self.selected_lane = self.doc.project().lanes.first().map(|p| p.id);
        }
        if self
            .selected_placement
            .is_some_and(|id| self.block(id).is_none())
        {
            self.selected_placement = None;
            self.workspace.set_pattern_scope(EditScope::Definition);
        }
        if self.rack_ref(self.selected_rack).is_none() {
            self.selected_rack = self
                .doc
                .project()
                .voice_racks()
                .next()
                .map_or(RackRef::Master, |r| RackRef::Rack(r.id));
        }
        self.retain_decks();
        let placement_context = match self.workspace.pattern_scope() {
            EditScope::Placement(id) => self.placement(id).map(|(l, p)| (p.node, l.rack)),
            EditScope::Definition if self.arrange_canvas_focused() => self
                .selected_placement
                .and_then(|id| self.placement(id).map(|(l, p)| (p.node, l.rack))),
            _ => None,
        };
        if let Some((node, rack_id)) = placement_context {
            self.selected_node = Some(node);
            self.selected_rack = RackRef::Rack(rack_id);
        } else if self.arrange_canvas_focused() {
            if let Some(rack_id) = self.selected_lane_object().map(|l| l.rack) {
                self.selected_rack = RackRef::Rack(rack_id);
            }
        }
        self.sync_view();
        if matches!(self.workspace.pattern_scope(), EditScope::Placement(id) if self.placement(id).is_none())
        {
            self.workspace.set_pattern_scope(EditScope::Definition);
        }
        self.workspace.pattern_state_mut().cursor = self
            .workspace
            .pattern_state()
            .cursor
            .min(self.current_length().saturating_sub(1));
        self.clamp_note_voice();
        self.clamp_mixer_slot();
        self.clamp_macro_binding_cursor();
        self.arrange_ui.step = self
            .arrange_ui
            .step
            .min(self.doc.project().arrangement_steps().saturating_sub(1) as u32);
        self.normalize_arrangement_event();
        if let Some(patch) = self
            .detail_voice_rack_id()
            .or_else(|| self.selected_voice_rack_id())
            .and_then(|id| self.voice_patch(id))
            .cloned()
        {
            self.clamp_rack_state(&patch);
        }
        let count = self.control_descriptors().len();
        self.workspace
            .set_control_cursor(self.workspace.control_cursor().min(count.saturating_sub(1)));
    }
    /// Reset `pattern_pitch_scroll` and align keyboard octave onto a multi-zone Kit's pad span
    /// whenever the session's active `selected_node` switches to a different node (SPOT).
    pub(crate) fn sync_pattern_pitch_for_switched_node(
        &mut self,
        prev_node: Option<Id>,
        scope: EditScope,
    ) {
        if self.selected_node != prev_node {
            self.workspace.pattern_state_mut().pattern_pitch_scroll = 0;
            self.view_state.pattern_pitch_range_lock = None;
        }
        if let Some(id) = self.selected_node {
            self.sync_kit_octave_for_node(id, scope, true);
        }
    }
    pub(super) fn select_node(&mut self, id: Id) -> Result<()> {
        ensure!(self.node(id).is_some(), "Node missing");
        let prev_node = self.selected_node;
        self.suspend_follow();
        self.push_back();
        self.selected_node = Some(id);
        self.show_workspace(Workspace::Pattern);
        self.workspace.set_pattern_scope(EditScope::Definition);
        self.workspace.pattern_state_mut().cursor = 0;
        self.query.clear();
        self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        Ok(())
    }
    pub(super) fn select_placement(&mut self, id: Id) -> Result<()> {
        let block = self.block(id).context("Placement missing")?;
        self.push_back();
        self.set_placement_context(id)?;
        self.workspace.score_state_mut().inline_focus =
            crate::layout::ScoreInlineFocus::Placement(id);
        self.focus_score_material(block.lane, self.arrange_ui.step)
    }

    /// Resolve an occurrence against the winning sheet, retaining the prior
    /// material for inspection when explicit Silence masks a lower placement.
    pub(crate) fn score_material_at(
        &self,
        lane: Id,
        step: u32,
    ) -> Option<(layout::MaterialOccurrence, Id, usize)> {
        let project = self.project();
        let sheets = project.sheets();
        let at = sheets.at(lane, u64::from(step))?;
        let hidden = if at.is_silence() {
            project.occluded_placement_under_silence(project.lane(lane)?, at.id(), step)
        } else {
            None
        };
        let (place, owner) = match hidden.as_ref() {
            Some(block) => (block.as_play()?, block.home.instance()),
            None => (at.as_play()?, at.instance),
        };
        let visit = owner
            .map(|v| v.id)
            .or_else(|| project.instance_at(u64::from(step)).map(|(i, _)| i.id));
        let occurrence = layout::MaterialOccurrence {
            visit,
            lane,
            placement: place.id,
            song_step: step,
        };
        let time = place.pattern_time(i64::from(step));
        let period = project.editor_period(place.node).ok()?.max(1);
        Some((
            occurrence,
            place.node,
            time.rem_euclid(period as i64) as usize,
        ))
    }

    pub(crate) fn open_score_material(&mut self, lane: Id, step: u32) -> Result<()> {
        self.push_back();
        self.focus_score_material(lane, step)
    }

    fn focus_score_material(&mut self, lane: Id, step: u32) -> Result<()> {
        let Some((at, output, cursor)) = self.score_material_at(lane, step) else {
            self.show_workspace(Workspace::Arrange);
            return Ok(());
        };
        let is_silence = self.selected_placement != Some(at.placement);
        let target = layout::Target::Node(output);
        let available = self
            .workspace
            .layout
            .tiles()
            .into_iter()
            .find(|t| t.deck.kind == DeckKind::Pattern && !t.pinned)
            .map(|t| t.id);
        let tile = if let Some(tile) = available {
            tile
        } else {
            let deck = layout::Deck::new(DeckKind::Pattern, target);
            let layout = &mut self.workspace.layout;
            if let Some(existing) = layout.find_kind(DeckKind::Pattern) {
                layout
                    .split_tile(existing, layout::SplitAxis::Horizontal, deck)
                    .context("No space for a following Material Rack")?
            } else {
                layout.show(deck);
                layout.focus()
            }
        };
        self.workspace.layout.set_focus(tile);
        let deck = self
            .workspace
            .layout
            .deck_mut(tile)
            .context("Material Rack closed")?;
        deck.bind_placement(at, output, cursor);
        if is_silence {
            deck.state.material.trace_open = true;
        }
        self.sync_selection_from_focused_tile();
        self.sync_view();
        Ok(())
    }

    pub(super) fn set_placement_context(&mut self, id: Id) -> Result<()> {
        let block = self.block(id).context("Placement missing")?;
        let prev_node = self.selected_node;
        self.suspend_follow();
        self.selected_lane = Some(block.lane);
        self.selected_placement = Some(id);
        self.arrange_ui.step = block.start_step().max(0) as u32;
        if let Some(lane) = self.lane(block.lane) {
            self.selected_rack = RackRef::Rack(lane.rack);
        }
        if let Some(p) = block.as_play() {
            self.selected_node = Some(p.node);
            self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Placement(id));
        }
        Ok(())
    }
    pub fn open_rack(&mut self, rack: RackRef) -> Result<()> {
        let rack_obj = self.rack_ref(rack).context("Rack missing")?;
        let name = rack_obj.name.clone();
        let is_voice = rack_obj.role().is_voice();
        let role_label = rack_obj.role().label();
        let prev = match self.detail {
            Detail::Rack(cur) => Some(cur),
            _ => Some(self.selected_rack),
        };
        let switched = prev != Some(rack);
        self.push_back();
        self.selected_rack = rack;
        self.set_rack_chain_focus(rack, RackChainFocus::Overview);
        self.show_detail(Detail::Rack(rack));
        if switched {
            if is_voice {
                self.workspace.rack_ui_mut().panel_slot = 0;
            }
            self.workspace.set_control_cursor(0);
        }
        self.status = if is_voice {
            format!("Rack '{name}' · Drag knobs · V tab · Q/R-Click pie")
        } else {
            format!("{role_label} Rack '{name}' · Drag knobs · + FX · Q/R-Click pie")
        };
        Ok(())
    }
    pub fn open_effect(&mut self, device: Id) -> Result<()> {
        let (owner, eff) = self.effect(device).context("Effect missing")?;
        let name = eff.name.clone();
        self.push_back();
        self.selected_rack = owner;
        self.show_detail(Detail::Effect(device));
        self.workspace.set_control_cursor(0);
        self.status = format!("Effect '{name}' · Drag knobs/plot · W bypass · Q/R-Click pie");
        Ok(())
    }
    pub fn open_lane(&mut self, id: Id) -> Result<()> {
        let (lane_name, rack_id, rack_name, first_node) = {
            let lane = self.lane(id).context("Lane missing")?;
            let node = lane
                .launch
                .first()
                .map(|l| l.node)
                .or_else(|| lane.placements.first().map(|p| p.node));
            let rack_name = self
                .rack(lane.rack)
                .map_or_else(|| "Unassigned".to_string(), |r| r.name.clone());
            (lane.name.clone(), lane.rack, rack_name, node)
        };
        let prev_node = self.selected_node;
        self.suspend_follow();
        self.push_back();
        self.selected_lane = Some(id);
        self.selected_rack = RackRef::Rack(rack_id);
        if let Some(node) = first_node {
            self.selected_node = Some(node);
            self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        }
        self.normalize_arrangement_event();
        self.workspace.score_state_mut().inline_focus = crate::layout::ScoreInlineFocus::Lane(id);
        self.show_detail(Detail::Rack(RackRef::Rack(rack_id)));
        self.workspace.set_control_cursor(0);
        self.status = format!("Lane '{lane_name}' · Sound Rack '{rack_name}'");
        Ok(())
    }
    pub fn open_placement(&mut self, id: Id) -> Result<()> {
        self.select_placement(id)
    }

    // ── Public Deck, Focus, Mode & Overlay View Helpers ──

    pub fn open_deck(&mut self, deck: DeckKind) -> Result<Outcome> {
        let out = self.focus_docked_deck(deck)?;
        if deck == DeckKind::Pattern {
            if let Some(id) = self.selected_node {
                self.sync_kit_octave_for_node(id, self.workspace.pattern_scope(), true);
            }
        }
        Ok(out)
    }

    pub fn set_zoomed(&mut self, zoomed: bool) {
        self.workspace.layout.set_zoom(zoomed);
        self.sync_view();
    }

    pub fn toggle_zoom(&mut self) {
        self.toggle_deck_zoom();
    }

    pub fn set_rack_tab(&mut self, tab: RackTab) {
        self.workspace.rack_ui_mut().tab = tab;
        self.workspace.set_control_cursor(0);
        self.reset_midi_pickup();
        self.status = format!("Rack tab: {}", tab.label());
    }

    pub fn set_rack_panel_slot(&mut self, slot: usize) {
        self.workspace.rack_ui_mut().panel_slot = slot;
        self.workspace.set_control_cursor(0);
        if let Some(patch) = self
            .detail_voice_rack_id()
            .or_else(|| self.selected_voice_rack_id())
            .and_then(|id| self.voice_patch(id))
            .cloned()
        {
            self.clamp_rack_state(&patch);
        }
        self.reset_midi_pickup();
    }

    /// Entity focused in the Graph deck, dispatching Signal Graph vs Composition Graph cleanly.
    pub(crate) fn focused_graph_entity(&self) -> Option<crate::view::GraphTarget> {
        match self.view_state.graph_mode {
            GraphMode::Signal => self.selected_graph_target(),
            GraphMode::Composition => {
                self.selected_composition_target()
                    .map(|target| match target {
                        crate::view::CompositionTarget::Node(id) => {
                            crate::view::GraphTarget::Node(id)
                        }
                        crate::view::CompositionTarget::Lane(id) => {
                            crate::view::GraphTarget::Lane(id)
                        }
                        crate::view::CompositionTarget::Rack(id) => {
                            crate::view::GraphTarget::Rack(RackRef::Rack(id))
                        }
                    })
            }
        }
    }

    pub fn set_graph_mode(&mut self, mode: GraphMode) {
        self.view_state.graph_mode = mode;
        self.status = match mode {
            GraphMode::Signal => "Signal Graph · sound routing".into(),
            GraphMode::Composition => "Composition Graph · material relationships".into(),
        };
    }

    /// True when hover-first Bank targeting resolves to the `MATERIAL` sub-pane (falling back
    /// to `view_state.bank_material_active` when no cursor hovers a Bank sub-pane).
    pub(crate) fn bank_target_is_material(&self) -> bool {
        match self.view_state.hovered.as_ref().and_then(|h| h.entity) {
            Some(
                crate::pointer::HoveredEntity::BankMaterial { .. }
                | crate::pointer::HoveredEntity::BankPane(crate::pointer::BankPane::Material),
            ) => true,
            Some(
                crate::pointer::HoveredEntity::BankSlot { .. }
                | crate::pointer::HoveredEntity::BankSection { .. }
                | crate::pointer::HoveredEntity::BankPane(
                    crate::pointer::BankPane::Launch | crate::pointer::BankPane::Sections,
                ),
            ) => false,
            _ => self.view_state.bank_material_active,
        }
    }

    pub fn open_devices_tab(&mut self, tab: DevicesTab) {
        self.open_devices_deck(tab);
        self.normalize_focus();
    }

    pub fn open_sample_deck_view(&mut self) -> Result<Outcome> {
        self.open_sample_deck()
    }

    pub fn open_settings_view(&mut self) {
        self.open_settings_overlay();
    }

    pub fn open_help_view(&mut self, tab: Option<HelpTab>, scroll: usize) {
        self.help_ui.searching = false;
        self.help_ui.query.clear();
        if let Some(tab) = tab {
            self.help_ui.tab = HelpTab::ALL.iter().position(|&t| t == tab).unwrap_or(0);
        }
        let max_scroll = self.help_entry_count().saturating_sub(1);
        self.help_ui.overlay_scroll = scroll.min(max_scroll);
        self.overlays.open_sheet(crate::state::ActiveOverlay::Help);
    }

    pub fn open_song_properties_view(&mut self, row: SongPropRow, edit_title: bool) {
        self.open_song_properties(row, edit_title);
    }

    pub fn open_preset_browser_view(&mut self) -> Result<Outcome> {
        self.open_preset_browser()
    }

    pub fn open_groove_browser_view(&mut self, device: Id) -> Result<Outcome> {
        self.open_groove_browser_for(device)
    }

    pub fn open_palette_view(&mut self, query: impl Into<String>) {
        self.open_palette(query.into());
    }

    pub fn open_sample_edit_picker_view(&mut self) -> Result<Outcome> {
        let (rack, zone, module) = self
            .focused_sample_target()
            .or_else(|| {
                self.active_voice_rack_id()
                    .and_then(|id| self.sampler_target_for_rack(id))
            })
            .context("Select a Voice Rack with a Sampler module first")?;
        self.open_sample_edit_picker(rack, zone, module)
    }

    pub fn set_compose_halo_active(&mut self, enabled: bool) -> Result<Outcome> {
        if enabled {
            self.toggle_phrase_bloom_halo(Some(true))
        } else {
            self.view_state.pattern_compose.active = false;
            self.view_state.pattern_compose.tuplet_split_prompt = false;
            Ok(Outcome::default())
        }
    }

    pub fn set_jam_mode(&mut self, enabled: bool) -> Outcome {
        if enabled {
            self.enter_jam()
        } else if self.is_jam() {
            self.leave_jam()
        } else {
            Outcome::default()
        }
    }

    pub fn select_control(&mut self, idx: usize) {
        let count = self.control_descriptors().len();
        self.workspace
            .set_control_cursor(idx.min(count.saturating_sub(1)));
    }

    pub fn set_mixer_slot(&mut self, slot: MixerSlot) {
        self.view_state.mixer_slot = slot;
        self.clamp_mixer_slot();
    }

    pub fn set_macro_slot(&mut self, slot: usize) {
        self.view_state.macro_cursor = slot.min(cadence_core::macros::MAX_PROJECT_MACROS - 1);
        self.view_state.macro_binding_cursor = None;
        self.status = self.macro_slot_status(self.view_state.macro_cursor as u8);
    }

    pub fn set_arrange_cursor(&mut self, lane: Option<Id>, step: u32) {
        self.suspend_follow();
        if let Some(lane_id) = lane {
            if self.lane(lane_id).is_some() {
                self.selected_lane = Some(lane_id);
            }
        }
        let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
        self.arrange_ui.step = step.min(max_step);
        self.select_at_cursor();
    }
    pub(super) fn move_selection(&mut self, delta: isize) {
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Bank) => {
                let ids: Vec<_> = self.visible_nodes().iter().map(|n| n.id).collect();
                if let Some(id) = move_id(self.selected_node, &ids, delta) {
                    let idx = ids.iter().position(|&cand| cand == id);
                    self.view_state.bank_material_follow_selection = true;
                    self.view_state.bank_material_scroll = crate::view::mixer_detail_scroll_window(
                        idx,
                        ids.len(),
                        5,
                        self.view_state.bank_material_scroll,
                    );
                    self.select_library_node(Some(id));
                    self.follow_deck();
                }
                return;
            }
            Some(kind) if kind.is_object() => {
                let count = self.control_descriptors().len();
                if count > 0 {
                    self.workspace.set_control_cursor(
                        (self.workspace.control_cursor() as isize + delta)
                            .clamp(0, count as isize - 1) as usize,
                    );
                }
                return;
            }
            Some(layout::DeckKind::Arrange) => {
                self.suspend_follow();
                let groups = self.arrange_visible_groups();
                if !groups.is_empty() {
                    let cur = self
                        .selected_lane
                        .and_then(|sel| groups.iter().position(|g| g.lane_ids.contains(&sel)))
                        .unwrap_or(0) as isize;
                    let next = (cur + delta).clamp(0, groups.len() as isize - 1) as usize;
                    self.selected_lane = Some(groups[next].primary_lane_id);
                }
                self.select_at_cursor();
            }
            Some(layout::DeckKind::Pattern) => {
                self.workspace.pattern_state_mut().cursor =
                    (self.workspace.pattern_state().cursor as isize + delta)
                        .clamp(0, self.current_length().saturating_sub(1) as isize)
                        as usize;
            }
            Some(layout::DeckKind::Mixer) => {
                let ids = self.all_racks();
                if !ids.is_empty() {
                    let at = ids
                        .iter()
                        .position(|&r| r == self.selected_rack)
                        .unwrap_or(0);
                    self.selected_rack =
                        ids[(at as isize + delta).clamp(0, ids.len() as isize - 1) as usize];
                    self.clamp_mixer_slot();
                }
            }
            _ => return,
        }
        self.follow_deck();
    }
    /// Select what plays under the Arrange cursor on the selected lane. Anything that
    /// moves the cursor calls this, so the selection is always the block the cursor is on.
    pub fn select_at_cursor(&mut self) {
        self.arrange_ui.event = None;
        // What plays under the cursor, whichever sheet it is on: a placement of the song,
        // a section's block, or an instance's own.
        let selected = self.selected_lane.and_then(|lane| {
            self.doc
                .project()
                .sheets()
                .at(lane, u64::from(self.arrange_ui.step))
                .map(cadence_core::material::Played::id)
        });
        self.selected_placement = selected;
        if let Some(rack_id) = self.selected_lane_object().map(|l| l.rack) {
            self.selected_rack = RackRef::Rack(rack_id);
        }
        let pattern_deck_node = self
            .workspace
            .layout
            .focused()
            .filter(|d| d.kind == layout::DeckKind::Pattern)
            .and_then(|d| match d.target {
                layout::Target::Node(id) if self.node(id).is_some() => Some(id),
                _ => None,
            });
        let prev_node = self.selected_node;
        if let Some(focused_node) = pattern_deck_node {
            self.selected_node = Some(focused_node);
        } else if let Some(Block {
            kind: BlockKind::Play { placement, .. },
            ..
        }) = selected.and_then(|id| self.block(id))
        {
            self.selected_node = Some(placement.node);
        }
        if self.selected_node != prev_node {
            self.sync_pattern_pitch_for_switched_node(prev_node, self.workspace.pattern_scope());
        }
        self.normalize_arrangement_event();
        if !self.session.follow.active() {
            self.sync_arrange_viewport();
        }
        if self.focused_deck_kind() == Some(DeckKind::Arrange) {
            let anchor = self
                .selected_lane
                .and_then(|id| self.score_material_at(id, self.arrange_ui.step));
            if let Some((at, output, cursor)) = anchor {
                self.selected_node = Some(output);
                let silent = Some(at.placement) != self.selected_placement;
                self.workspace.layout.following_materials_mut(|d| {
                    d.bind_placement(at, output, cursor);
                    if silent {
                        d.state.material.trace_open = true;
                    }
                });
            } else {
                self.workspace.layout.following_materials_mut(|d| {
                    if d.state.material.occurrence.is_some() {
                        d.state.material.reset_for_retarget();
                    }
                });
            }
        }
        self.follow_deck();
    }
    pub(super) fn back(&mut self) -> Result<Outcome> {
        if self.is_any_auditioning() {
            return self.stop_audition();
        }
        if self.deck_focused()
            && matches!(self.detail, Detail::Rack(_))
            && self.workspace.rack_ui().tab == RackTab::Patchbay
            && self.workspace.rack_ui().patchbay_cable_id.is_some()
        {
            self.workspace.rack_ui_mut().patchbay_cable_id = None;
            self.status = "Patchbay · cable deselected".into();
            return Ok(Outcome::default());
        }
        if self.workspace.layout.zoomed() {
            self.workspace.layout.set_zoom(false);
            self.sync_view();
            return Ok(Outcome::default());
        }
        if let Some(navigation) = self.workspace.back.pop() {
            self.restore_navigation(navigation);
        } else {
            self.status = "At the start of the trail".into();
        }
        Ok(Outcome::default())
    }

    pub(super) fn open_current(&mut self) -> Result<Outcome> {
        if self.bank_focused() {
            self.select_node(self.selected_node.context("Create a node first")?)?;
            return Ok(Outcome::default());
        }
        if self.deck_focused() {
            let Some(control) = self
                .control_descriptors()
                .get(self.workspace.control_cursor())
                .cloned()
            else {
                return Ok(Outcome::default());
            };
            match control.target {
                ControlTarget::Node(id)
                | ControlTarget::SongHarmony(id)
                | ControlTarget::Chain { node: id, .. }
                | ControlTarget::ModulationLink { node: id, .. }
                | ControlTarget::ControlStage { curve: id, .. } => self.select_node(id)?,
                ControlTarget::Macro(index) => {
                    self.push_back();
                    self.view_state.macro_cursor =
                        usize::from(index).min(cadence_core::macros::MAX_PROJECT_MACROS - 1);
                    self.view_state.macro_binding_cursor = None;
                    self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
                }
                ControlTarget::MacroBinding { index, binding } => {
                    self.push_back();
                    self.view_state.macro_cursor =
                        usize::from(index).min(cadence_core::macros::MAX_PROJECT_MACROS - 1);
                    self.view_state.macro_binding_cursor = Some(binding);
                    self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
                }
                ControlTarget::Rack(rack_ref) => self.open_rack(rack_ref)?,
                ControlTarget::Effect(id) => self.open_effect(id)?,
                ControlTarget::EffectRack(id) => {
                    return self.open_move_effect_rack_picker(id);
                }
                ControlTarget::Lane(id) => self.open_lane(id)?,
                ControlTarget::Placement(id) => {
                    self.push_back();
                    self.set_placement_context(id)?;
                    self.show_workspace(Workspace::Pattern);
                    self.workspace.set_pattern_scope(EditScope::Placement(id));
                    self.workspace.pattern_state_mut().cursor = 0;
                    self.clamp_note_voice();
                    if let Some(node_id) = self.selected_node {
                        self.sync_kit_octave_for_node(node_id, EditScope::Placement(id), true);
                    }
                }
                ControlTarget::Score(target) => {
                    return match target {
                        ScoreControl::PlacementContext(id) => {
                            self.open_placement_context_picker(id)
                        }
                        ScoreControl::Pin(pin) => self.begin_pin_value_input(pin),
                        ScoreControl::SectionTimeSignature(id) => {
                            self.begin_section_time_signature_value_input(id, String::new())
                        }
                        ScoreControl::PlacementStart(id) => {
                            self.begin_placement_start_value_input(id, String::new())
                        }
                        ScoreControl::PlacementLength(id) => {
                            self.begin_placement_length_value_input(id, String::new())
                        }
                        ScoreControl::PlacementOffset(id) => {
                            self.begin_placement_offset_value_input(id, String::new())
                        }
                        ScoreControl::SectionLength(id) | ScoreControl::SectionKey(id) => {
                            self.begin_workflow(WorkflowKind::EditSection(id))
                        }
                        ScoreControl::PlacementScope(_)
                        | ScoreControl::PlacementPhase(_)
                        | ScoreControl::SectionRepeat(_) => {
                            self.nudge_score_control(target, 1, false, false)
                        }
                    }
                }
                ControlTarget::Duck(id) => {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
                ControlTarget::DuckDepth(id) => {
                    return self.begin_duck_depth_value_input(id, String::new());
                }
                ControlTarget::DuckRecovery(id) => {
                    return self.begin_duck_recovery_value_input(id, String::new());
                }
                ControlTarget::SamplerSource { rack, zone, module } => {
                    return self.begin_sample_browser(browser::BrowserTarget::AssignModule {
                        rack,
                        zone_id: zone,
                        module_id: Some(module),
                    });
                }
                ControlTarget::Param(ParamRef::Effect {
                    device,
                    param: EffectParam::EnvPattern,
                }) => {
                    return self.open_groove_browser_for(device);
                }
                ControlTarget::Param(address) => {
                    return self.begin_param_value_input(address, String::new());
                }
                ControlTarget::Zone { rack, field } => {
                    return match field {
                        ZoneControl::SamplePath | ZoneControl::Name => {
                            self.open_zone_control(rack, field)
                        }
                        _ => self.begin_zone_field_value_input(rack, field, String::new()),
                    };
                }
                ControlTarget::RackOutput(id) => {
                    return self.open_graph_route_rack_picker(id);
                }
                ControlTarget::FilterEnvSource(id) => {
                    return self.open_filter_env_source_picker(id);
                }
                ControlTarget::Mute(_)
                | ControlTarget::Solo(_)
                | ControlTarget::LaneMute(_)
                | ControlTarget::LaneSolo(_)
                | ControlTarget::Bypass(_) => {
                    return self.nudge_control(1, false, false);
                }
                _ => {}
            }
            return Ok(Outcome::default());
        }
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Arrange) if self.evaluated_arrange_canvas() => {
                self.open_arrangement_inspection()
            }
            Some(layout::DeckKind::Arrange) => {
                if let Some(id) = self.selected_placement {
                    self.select_placement(id)?;
                    if let Some(reach) = self.block(id).and_then(|b| self.block_reach(b.home)) {
                        self.status = reach;
                    }
                } else {
                    return self.begin_workflow(WorkflowKind::Place);
                }
                Ok(Outcome::default())
            }
            Some(layout::DeckKind::Pattern) => {
                if self.workspace.pattern_scope() == EditScope::Definition {
                    if let Some(node) = self.selected_node_object() {
                        if matches!(node.body, NodeBody::Apply { .. }) {
                            let sources = node.body.sources();
                            if !sources.is_empty() {
                                let idx = self
                                    .workspace
                                    .pattern_state()
                                    .source_cursor
                                    .min(sources.len() - 1);
                                self.workspace.pattern_state_mut().source_cursor = idx;
                                self.select_node(sources[idx])?;
                                return Ok(Outcome::default());
                            }
                        }
                    }
                }
                if self.value_canvas() {
                    return self.begin_value_input();
                }
                if let Some(node) = self.selected_node_object() {
                    if matches!(node.body, NodeBody::Rhythm { .. }) {
                        return self.toggle_material();
                    }
                }
                self.audition_current()
            }
            Some(layout::DeckKind::Mixer) => {
                self.clamp_mixer_slot();
                match self.view_state.mixer_slot {
                    MixerSlot::Insert(idx) => {
                        if let Some(dev_id) = self.mixer_focused_insert(idx) {
                            self.open_effect(dev_id)?;
                        }
                        Ok(Outcome::default())
                    }
                    MixerSlot::Output => {
                        if let RackRef::Rack(rid) = self.selected_rack {
                            self.open_graph_route_rack_picker(rid)
                        } else {
                            Ok(Outcome::default())
                        }
                    }
                    MixerSlot::Fader => self.begin_param_value_input(
                        ParamRef::Out {
                            rack: self.selected_rack,
                            param: OutParam::Gain,
                        },
                        String::new(),
                    ),
                    MixerSlot::Pan => self.begin_param_value_input(
                        ParamRef::Out {
                            rack: self.selected_rack,
                            param: OutParam::Pan,
                        },
                        String::new(),
                    ),
                    MixerSlot::Send(idx) => {
                        if let Some((rack_id, target)) = self.mixer_focused_send(idx) {
                            self.begin_param_value_input(
                                ParamRef::Send {
                                    rack: RackRef::Rack(rack_id),
                                    target,
                                },
                                String::new(),
                            )
                        } else {
                            Ok(Outcome::default())
                        }
                    }
                    MixerSlot::Duck(idx) => {
                        if let Some(duck_id) = self.mixer_focused_duck(idx) {
                            self.begin_duck_depth_value_input(duck_id, String::new())
                        } else {
                            Ok(Outcome::default())
                        }
                    }
                }
            }
            _ => Ok(Outcome::default()),
        }
    }

    /// Sound Rack associated with the currently focused deck's active lane, node,
    /// Rack, or effect.
    pub(crate) fn active_track_rack(&self) -> Option<RackRef> {
        let voice_id = match self.focused_deck_kind() {
            Some(layout::DeckKind::Rack) => match self.detail {
                Detail::Rack(r) => return Some(r),
                _ => return None,
            },
            Some(layout::DeckKind::Mixer) => return Some(self.selected_rack),
            Some(layout::DeckKind::Effect) => match self.detail {
                Detail::Effect(dev) => return self.effect(dev).map(|(r, _)| r),
                _ => return None,
            },
            Some(layout::DeckKind::Sample) => self
                .focused_sample_target()
                .map(|(rack, _, _)| rack)
                .or_else(|| self.active_voice_rack_id()),
            Some(layout::DeckKind::Pattern) => self
                .selected_node
                .and_then(|node| self.node_rack_id(node, self.workspace.pattern_scope()))
                .or_else(|| self.active_voice_rack_id()),
            Some(layout::DeckKind::Arrange) => self
                .selected_lane_object()
                .map(|l| l.rack)
                .or_else(|| self.active_voice_rack_id()),
            Some(layout::DeckKind::Bank) => {
                if !self.bank_target_is_material() {
                    self.doc
                        .project()
                        .lanes
                        .get(self.view_state.bank_lane_idx)
                        .map(|l| l.rack)
                        .or_else(|| self.active_voice_rack_id())
                } else {
                    self.selected_node
                        .and_then(|node| self.node_rack_id(node, EditScope::Definition))
                        .or_else(|| self.active_voice_rack_id())
                }
            }
            Some(layout::DeckKind::Graph) => match self.focused_graph_entity() {
                Some(crate::view::GraphTarget::Rack(r)) => return Some(r),
                Some(crate::view::GraphTarget::Effect(dev)) => {
                    return self.effect(dev).map(|(r, _)| r);
                }
                Some(crate::view::GraphTarget::Lane(id)) => self.lane(id).map(|l| l.rack),
                Some(crate::view::GraphTarget::Node(id)) => {
                    self.node_rack_id(id, EditScope::Definition)
                }
                _ => self.active_voice_rack_id(),
            },
            _ => self
                .selected_lane_object()
                .map(|l| l.rack)
                .or_else(|| self.active_voice_rack_id()),
        };
        voice_id
            .filter(|&id| self.rack(id).is_some())
            .map(RackRef::Rack)
    }

    /// Resolve the Voice Rack associated with `node_id` in `scope`:
    /// 1. Placement scope -> that placement's lane's Voice Rack.
    /// 2. Currently selected lane if any of its placements/launch slots/section items read `node_id`.
    /// 3. Any lane reading `node_id` (preferring `selected_voice_rack_id` and direct readers).
    /// 4. Unattached node -> active/selected Voice Rack.
    pub(crate) fn node_rack_id(&self, node_id: Id, scope: EditScope) -> Option<Id> {
        if let EditScope::Placement(pid) = scope {
            if let Some((lane, _)) = self.placement(pid) {
                return Some(lane.rack);
            }
        }
        let project = self.doc.project();
        let lane_reads_direct = |lane: &Lane| -> bool {
            lane.placements.iter().any(|p| p.node == node_id)
                || lane.launch.iter().any(|l| l.node == node_id)
                || project.sheet_items().any(|item| {
                    item.lane() == lane.id && item.as_play().is_some_and(|p| p.node == node_id)
                })
        };
        let lane_reads_derived = |lane: &Lane| -> bool {
            lane.placements
                .iter()
                .any(|p| project.derives_from(p.node, node_id))
                || lane
                    .launch
                    .iter()
                    .any(|l| project.derives_from(l.node, node_id))
                || project.sheet_items().any(|item| {
                    item.lane() == lane.id
                        && item
                            .as_play()
                            .is_some_and(|p| project.derives_from(p.node, node_id))
                })
        };
        if let Some(lane) = self.selected_lane_object() {
            if lane_reads_direct(lane) || lane_reads_derived(lane) {
                return Some(lane.rack);
            }
        }
        let sel_voice = self.selected_voice_rack_id();
        let mut direct_first: Option<Id> = None;
        let mut derived_first: Option<Id> = None;
        let mut selected_matches_direct = false;
        let mut selected_matches_derived = false;
        for lane in &project.lanes {
            if lane_reads_direct(lane) {
                if direct_first.is_none() {
                    direct_first = Some(lane.rack);
                }
                if sel_voice == Some(lane.rack) {
                    selected_matches_direct = true;
                }
            } else if lane_reads_derived(lane) {
                if derived_first.is_none() {
                    derived_first = Some(lane.rack);
                }
                if sel_voice == Some(lane.rack) {
                    selected_matches_derived = true;
                }
            }
        }
        if selected_matches_direct {
            return sel_voice;
        }
        if let Some(id) = direct_first {
            return Some(id);
        }
        if selected_matches_derived {
            return sel_voice;
        }
        if let Some(id) = derived_first {
            return Some(id);
        }
        self.active_voice_rack_id()
    }

    /// Snap the keyboard note octave onto a multi-zone Kit's lowest zone octave when opening
    /// an empty Notes node (`require_empty = true`) or entering Step Insert from an octave
    /// outside the Kit's `[min_zone..=max_zone]` span (`require_empty = false`).
    pub(crate) fn sync_kit_octave_for_node(
        &mut self,
        node_id: Id,
        scope: EditScope,
        require_empty: bool,
    ) {
        let project = self.doc.project();
        if !matches!(project.node_type(node_id), Ok(NodeType::Notes)) {
            return;
        }
        let Some(rack_id) = self.node_rack_id(node_id, scope) else {
            return;
        };
        let Some(layout) = kit_zone_layout(project, rack_id) else {
            return;
        };
        let Some((default_octave, _center_midi)) = kit_default_octave_and_center(project, rack_id)
        else {
            return;
        };
        let placement = match scope {
            EditScope::Placement(pid) => self.placement(pid).map(|(_, pl)| pl),
            EditScope::Definition => None,
        };
        if require_empty && !node_notes_empty(project, node_id, placement.as_ref()) {
            return;
        }
        if require_empty
            || !octave_overlaps_range(self.input.octave, layout.raw_min_midi, layout.raw_max_midi)
        {
            self.input.octave = default_octave;
        }
    }
}

/// Active zone pitch bounds and default keyboard octave for a multi-zone Kit (`zones.len() > 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KitZoneLayout {
    pub raw_min_midi: u8,
    pub raw_max_midi: u8,
    pub min_midi: u8,
    pub max_midi: u8,
    pub default_octave: i8,
    pub center_midi: u8,
}

impl KitZoneLayout {
    /// True when the Kit's active zones fit within a drum-kit span (`<= 28` semitones, e.g. `C2..E4`).
    pub(crate) fn is_compact(&self) -> bool {
        self.max_midi.saturating_sub(self.min_midi) <= 28
    }

    /// Visible vertical pitch range for an empty Notes piano roll framing the Kit's active zones.
    pub(crate) fn empty_pitch_range(&self) -> (u8, u8) {
        if self.is_compact() {
            let lo = self.min_midi.saturating_sub(1);
            let hi = self
                .max_midi
                .saturating_add(1)
                .max(lo.saturating_add(13))
                .min(127);
            (lo, hi)
        } else {
            let lo = self
                .center_midi
                .saturating_sub(12)
                .min(self.min_midi.saturating_sub(1));
            let hi = lo.saturating_add(24).min(127);
            (lo, hi)
        }
    }
}

fn zone_anchor_span(zone: &cadence_core::rack::RackZone) -> (u8, u8) {
    if zone.high_midi.saturating_sub(zone.low_midi) > 24 {
        let anchor = zone.root_midi.clamp(zone.low_midi, zone.high_midi);
        (anchor, anchor)
    } else {
        (zone.low_midi, zone.high_midi)
    }
}

/// Compute active zone bounds, default keyboard octave, and vertical center MIDI note
/// for any multi-zone Voice Rack (`zones.len() > 1`). Returns `None` for single-zone Racks.
pub(crate) fn kit_zone_layout(project: &Project, rack_id: Id) -> Option<KitZoneLayout> {
    let patch = project.voice_rack(rack_id)?.voice_patch()?;
    if patch.zones.len() <= 1 {
        return None;
    }
    let mut raw_min_midi = u8::MAX;
    let mut raw_max_midi = 0u8;
    let mut min_midi = u8::MAX;
    let mut max_midi = 0u8;
    for zone in &patch.zones {
        raw_min_midi = raw_min_midi.min(zone.low_midi);
        raw_max_midi = raw_max_midi.max(zone.high_midi);
        let (lo, hi) = zone_anchor_span(zone);
        min_midi = min_midi.min(lo);
        max_midi = max_midi.max(hi);
    }
    if min_midi > max_midi {
        return None;
    }
    let default_octave = ((min_midi / 12) as i8 - 1).clamp(0, 8);
    let center_midi = if max_midi.saturating_sub(min_midi) <= 28 {
        ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8
    } else {
        min_midi.saturating_add(12).min(max_midi)
    };
    Some(KitZoneLayout {
        raw_min_midi,
        raw_max_midi,
        min_midi,
        max_midi,
        default_octave,
        center_midi,
    })
}

/// Return `(default_octave, center_midi)` for a multi-zone Kit (`zones.len() > 1`).
pub(crate) fn kit_default_octave_and_center(project: &Project, rack_id: Id) -> Option<(i8, u8)> {
    let layout = kit_zone_layout(project, rack_id)?;
    Some((layout.default_octave, layout.center_midi))
}

/// Compact per-MIDI zone labels `(midi, zone_name)` for multi-zone Voice Racks (`zones.len() > 1`),
/// sorted ascending and deduplicated by MIDI note.
pub(crate) fn kit_zone_labels(project: &Project, rack_id: Id) -> Vec<(u8, String)> {
    let Some(patch) = project.voice_rack(rack_id).and_then(Rack::voice_patch) else {
        return Vec::new();
    };
    if patch.zones.len() <= 1 {
        return Vec::new();
    }
    let mut entries: Vec<(u8, String)> = Vec::new();
    for zone in &patch.zones {
        let name = zone.name.trim();
        if name.is_empty() {
            continue;
        }
        let (lo, hi) = if zone.high_midi.saturating_sub(zone.low_midi) <= 12 {
            (zone.low_midi, zone.high_midi)
        } else {
            let anchor = zone.root_midi.clamp(zone.low_midi, zone.high_midi);
            (anchor, anchor)
        };
        for midi in lo..=hi {
            if !entries.iter().any(|(m, _)| *m == midi) {
                entries.push((midi, name.to_string()));
            }
        }
    }
    entries.sort_by_key(|(midi, _)| *midi);
    entries
}

pub(crate) fn octave_overlaps_range(octave: i8, min_midi: u8, max_midi: u8) -> bool {
    let oct_lo = crate::input::midi_note(octave, 0);
    let oct_hi = crate::input::midi_note(octave, 11);
    oct_lo <= max_midi && oct_hi >= min_midi
}

fn node_notes_empty(project: &Project, node_id: Id, placement: Option<&Placement>) -> bool {
    if placement.is_some_and(|pl| pl.exceptions.iter().any(|e| !e.events.is_empty())) {
        return false;
    }
    let Some(node) = project.node(node_id) else {
        return true;
    };
    match &node.body {
        NodeBody::Notes { events, .. } => events.is_empty(),
        _ => {
            let len = project.node_period(node_id).unwrap_or(16).min(64) as i64;
            (0..len).all(|t| {
                !matches!(
                    project.evaluate_node(node_id, t),
                    Ok(NodeValue::Notes(events)) if !events.is_empty()
                )
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Lane, Launchable, Node, NodeBody, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::{NoteEvent, Pitch};
    use cadence_core::rack::{RackPatch, RackZone};

    fn make_kit_rack(kit_name: &str, pads: &[(u8, &str)]) -> RackPatch {
        let zones = pads
            .iter()
            .enumerate()
            .map(|(i, &(midi, name))| {
                let mut z = RackZone::blank_sample((i + 1) as u16, name);
                z.low_midi = midi;
                z.high_midi = midi;
                z.root_midi = midi;
                z
            })
            .collect();
        RackPatch {
            kit_name: kit_name.into(),
            zones,
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        }
    }

    #[test]
    fn kit_default_octave_and_center_computes_pad_range_and_ignores_single_zone() {
        let mut project = Project::empty();
        let synth_id = 2;
        let kit_id = 3;
        project
            .racks
            .push(Rack::voice(synth_id, "Lead", RackPatch::default_synth()));
        project.racks.push(Rack::voice(
            kit_id,
            "TR-909 Synth",
            make_kit_rack(
                "TR-909 Synth",
                &[
                    (36, "Kick"),
                    (38, "Snare"),
                    (39, "Clap"),
                    (42, "CH"),
                    (46, "OH"),
                ],
            ),
        ));

        assert_eq!(kit_default_octave_and_center(&project, synth_id), None);
        assert!(kit_zone_labels(&project, synth_id).is_empty());

        let (oct, center) =
            kit_default_octave_and_center(&project, kit_id).expect("multi-zone kit layout");
        assert_eq!(oct, 2, "C2 (MIDI 36) must map to keyboard octave 2");
        assert_eq!(center, 41, "midpoint of 36..=46 must be F2 (41)");

        let layout = kit_zone_layout(&project, kit_id).expect("layout");
        let (lo, hi) = layout.empty_pitch_range();
        assert!(
            lo <= 36 && hi >= 46,
            "empty pitch range ({lo}..={hi}) must show C2 Kick through Bb2 OH"
        );
        assert_eq!(
            kit_zone_labels(&project, kit_id),
            vec![
                (36, "Kick".into()),
                (38, "Snare".into()),
                (39, "Clap".into()),
                (42, "CH".into()),
                (46, "OH".into()),
            ]
        );
    }

    #[test]
    fn empty_kit_node_auto_sets_octave_and_step_insert_snaps_only_when_out_of_range() {
        let mut project = Project::empty();
        let kit_id = 10;
        let wide_kit_id = 11;
        project.racks.push(Rack::voice(
            kit_id,
            "TR-909 Synth",
            make_kit_rack(
                "TR-909 Synth",
                &[
                    (36, "BD"),
                    (37, "SD"),
                    (38, "LT"),
                    (42, "CH"),
                    (43, "CP"),
                    (46, "OH"),
                ],
            ),
        ));
        project.racks.push(Rack::voice(
            wide_kit_id,
            "TR-808",
            make_kit_rack("TR-808", &[(36, "BD"), (42, "CH"), (48, "MC"), (51, "MA")]),
        ));
        let empty_node_id = 20;
        let nonempty_node_id = 21;
        let wide_node_id = 22;
        project.nodes.push(Node::named(
            empty_node_id,
            "Empty Drums",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        let filled = vec![NoteEvent::midi(0, 36)
            .with_velocity(Velocity::new(0.9).unwrap())
            .with_gate(NoteGate::new(0.5).unwrap())];
        project.nodes.push(Node::named(
            nonempty_node_id,
            "Kick Groove",
            NodeBody::Notes {
                length_steps: 16,
                events: filled.clone(),
            },
        ));
        project.nodes.push(Node::named(
            wide_node_id,
            "808 Groove",
            NodeBody::Notes {
                length_steps: 16,
                events: filled,
            },
        ));
        let mut kit_lane = Lane::new(30, "Drums", kit_id);
        kit_lane.launch.push(Launchable::new(empty_node_id));
        kit_lane.launch.push(Launchable::new(nonempty_node_id));
        project.lanes.push(kit_lane);
        let mut wide_lane = Lane::new(31, "808", wide_kit_id);
        wide_lane.launch.push(Launchable::new(wide_node_id));
        project.lanes.push(wide_lane);

        let mut app = App::new_in_memory(project, "kit-octave.json".into()).unwrap();
        app.selected_rack = RackRef::Rack(kit_id);
        assert_eq!(app.note_octave(), 4);

        // Selecting an empty Kit node immediately snaps keyboard octave to 2 (C2 Kick).
        app.apply(Action::SelectNode {
            node: empty_node_id,
        })
        .unwrap();
        assert_eq!(app.note_octave(), 2);

        // Painting a note at MIDI 36 writes C2 Kick immediately in modeless Studio mode.
        app.apply_pointer_op(crate::PointerOp::PaintPatternNote {
            step: 0,
            midi: 36,
            gate: 0.9,
        })
        .unwrap();
        let NodeBody::Notes { events, .. } = &app.node(empty_node_id).unwrap().body else {
            panic!("expected Notes");
        };
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].step, 0);
        assert_eq!(events[0].pitch, Pitch::Midi(36));

        // Selecting a non-empty Kit node preserves existing octave when not empty,
        // while syncing explicitly onto kit range snaps octave 4 down to 2.
        app.input.octave = 4;
        app.apply(Action::SelectNode {
            node: nonempty_node_id,
        })
        .unwrap();
        assert_eq!(app.note_octave(), 4);
        app.sync_kit_octave_for_node(nonempty_node_id, EditScope::Definition, false);
        assert_eq!(app.note_octave(), 2);

        // On TR-808 (36..=51), octave 3 (48..=59) overlaps the kit range and is preserved.
        app.selected_rack = RackRef::Rack(wide_kit_id);
        app.apply(Action::SelectNode { node: wide_node_id })
            .unwrap();
        app.input.octave = 3;
        app.sync_kit_octave_for_node(wide_node_id, EditScope::Definition, false);
        assert_eq!(app.note_octave(), 3);
    }

    #[test]
    fn composition_graph_focus_drives_active_track_rack_and_workflow_context() {
        let mut app = App::new_in_memory(Project::demo(), "comp-graph-focus.json".into()).unwrap();
        app.press_keys(["g", "e", "2", "v", "e"]).unwrap();
        assert_eq!(app.view_state.graph_mode, GraphMode::Composition);

        let target_rack = app.doc.project().voice_racks().nth(1).unwrap().id;
        app.focus_composition_target(crate::view::CompositionTarget::Rack(target_rack));

        assert_eq!(
            app.focused_graph_entity(),
            Some(crate::view::GraphTarget::Rack(RackRef::Rack(target_rack)))
        );
        assert_eq!(app.active_track_rack(), Some(RackRef::Rack(target_rack)));
        assert_eq!(
            app.workflow_context().rack,
            Some(RackRef::Rack(target_rack))
        );
    }

    #[test]
    fn placement_audition_uses_lane_rack_rather_than_selected_rack() {
        let mut app = App::new_in_memory(Project::demo(), "place-audition.json".into()).unwrap();
        let lane0 = &app.doc.project().lanes[0];
        let lane0_rack = lane0.rack;
        let pl0_id = lane0.placements[0].id;
        let other_rack = app
            .doc
            .project()
            .voice_racks()
            .find(|r| r.id != lane0_rack)
            .expect("second demo voice rack")
            .id;

        app.selected_rack = RackRef::Rack(other_rack);
        app.placement_audition(pl0_id).unwrap();
        let aud = app.session.perf.audition.expect("audition started");
        assert_eq!(
            aud.rack, lane0_rack,
            "placement_audition must audition on placement's lane.rack, not selected_rack"
        );
    }
}
