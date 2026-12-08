//! Selection, focus, the context deck and back navigation.
use super::*;

impl App {
    pub(super) fn navigation(&self) -> Navigation {
        Navigation {
            layout: self.layout.clone(),
            arrange: ArrangeNav {
                view: self.arrange_ui.view,
                step: self.arrange_ui.step,
                event: self.arrange_ui.event,
                pitch_anchor: self.arrange_ui.pitch_anchor,
                source_cursor: self.arrange_ui.source_cursor,
                inspecting: self.is_arrangement_inspection(),
            },
            selection: SelectionNav {
                scope: self.scope,
                node: self.selected_node,
                lane: self.selected_lane,
                placement: self.selected_placement,
                instrument: self.selected_instrument,
                channel: self.selected_channel,
            },
            cursors: CursorNav {
                step: self.cursor,
                note_voice: self.note_voice,
                control: self.control_cursor,
                source: self.source_cursor,
                mixer_slot: self.view_state.mixer_slot,
                macro_binding: self.view_state.macro_binding_cursor,
            },
            rack_ui: self.rack_ui,
            query: self.query.clone(),
        }
    }
    pub(super) fn restore_navigation(&mut self, n: Navigation) {
        if self.selected_node != n.selection.node
            || self.scope != n.selection.scope
            || self.cursor != n.cursors.step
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
        self.scope = n.selection.scope;
        self.selected_node = n.selection.node;
        self.selected_lane = n.selection.lane;
        self.selected_placement = n.selection.placement;
        self.selected_instrument = n.selection.instrument;
        self.selected_channel = n.selection.channel;
        self.cursor = n.cursors.step;
        self.note_voice = n.cursors.note_voice;
        self.control_cursor = n.cursors.control;
        self.source_cursor = n.cursors.source;
        self.view_state.mixer_slot = n.cursors.mixer_slot;
        self.view_state.macro_binding_cursor = n.cursors.macro_binding;
        self.rack_ui = n.rack_ui;
        self.query = n.query;
        self.layout = n.layout;
        // Derive the view first, so selection repair sees the restored decks.
        self.sync_view();
        self.normalize_focus();
    }
    pub(super) fn push_back(&mut self) {
        self.back.push(self.navigation());
        if self.back.len() > 32 {
            self.back.remove(0);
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
        if matches!(self.scope, EditScope::Placement(_)) && !self.overlays.has_search_origin() {
            self.push_back();
        }
        self.selected_node = node;
        self.scope = EditScope::Definition;
        self.cursor = 0;
        self.source_cursor = 0;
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
            let layout = &self.layout;
            let shown = (0..layout.pinned().len())
                .map(layout::Spot::Pinned)
                .chain([layout::Spot::Working])
                .find(|spot| layout.deck(*spot).is_some_and(|d| d.kind.is_object()));
            if let Some(spot) = shown {
                if let Some(deck) = layout.deck(spot).copied() {
                    self.show_deck(deck);
                }
                return Ok(());
            }
            let target = if self.workspace() == Workspace::Mixer {
                Detail::Channel(self.selected_channel)
            } else if let Some(id) = self.selected_instrument {
                Detail::Instrument(id)
            } else if let Some(id) = self.selected_lane {
                Detail::Lane(id)
            } else {
                bail!("Select a sound, lane or channel before opening a deck");
            };
            self.push_back();
            self.show_detail(target);
            self.status = "Deck open".into();
        } else if self.layout.focused().is_some_and(|d| d.kind.is_object()) {
            self.close_deck()?;
        }
        Ok(())
    }
    pub(super) fn pin_deck(&mut self, pinned: bool) -> Result<()> {
        let focused = self.layout.focus();
        if self.layout.is_pinned(focused) != pinned {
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

    pub(crate) fn step_pattern_source(&mut self, delta: isize) {
        let sources = self
            .selected_node_object()
            .map(|n| n.body.sources())
            .unwrap_or_default();
        if sources.is_empty() {
            return;
        }
        let next =
            (self.source_cursor as isize + delta).clamp(0, sources.len() as isize - 1) as usize;
        self.source_cursor = next;
        if let Some(src) = self.node(sources[next]) {
            self.status = format!(
                "Source {}/{}: {} ({}) · Enter/gs opens",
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
                if self.view_state.bank_mode == BankMode::Launch {
                    let count = self.doc.project().lanes.len();
                    if count > 0 {
                        self.view_state.bank_lane_idx = if end { count - 1 } else { 0 };
                        self.sync_bank_part_selection();
                    }
                } else {
                    let nodes = self.visible_nodes();
                    let node = if end { nodes.last() } else { nodes.first() }.map(|n| n.id);
                    self.select_library_node(node);
                }
            }
            Some(kind) if kind.is_object() => {
                if matches!(self.detail, Detail::Instrument(_))
                    && self.rack_ui.tab == RackTab::Patchbay
                {
                    if let Some(inst_id) = self.detail_instrument() {
                        if let Some(inst) = self.instrument(inst_id) {
                            let zone_idx = self.active_zone_index(&inst.rack);
                            if let Some(zone) = inst.rack.zones.get(zone_idx).cloned() {
                                self.rack_patchbay_navigate_edge(&zone, end);
                            }
                        }
                    }
                    return;
                }
                self.control_cursor = if end {
                    self.control_descriptors().len().saturating_sub(1)
                } else {
                    0
                };
            }
            Some(layout::DeckKind::Pattern) => {
                self.cursor = if end {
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
                        project.bar_map().bar_start(project.bars.saturating_sub(1)) as u32
                    } else {
                        project.arrangement_steps().saturating_sub(1) as u32
                    }
                } else {
                    0
                };
                self.select_at_cursor();
            }
            Some(layout::DeckKind::Mixer) => {
                let channels = self.channels();
                if let Some(&channel) = if end {
                    channels.last()
                } else {
                    channels.first()
                } {
                    self.selected_channel = channel;
                    self.clamp_mixer_slot();
                }
            }
            Some(layout::DeckKind::Midi) => {
                if self.devices.tab == DevicesTab::Audio {
                    let total = AudioDeckRow::ALL.len();
                    self.devices.cursor = if end { total.saturating_sub(1) } else { 0 };
                } else {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                    self.midi.cursor = if end { total.saturating_sub(1) } else { 0 };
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
                self.takes.cursor_bar = if end { total_bars.saturating_sub(1) } else { 0 };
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

    /// Unified `PgUp` / `PgDn` paging across every focused deck.
    pub(super) fn navigate_page(&mut self, forward: bool, count: usize) -> Result<Outcome> {
        let step_count = count.max(1);
        let signed = |base: usize| -> isize {
            let mag = base.saturating_mul(step_count).min(isize::MAX as usize) as isize;
            if forward {
                mag
            } else {
                -mag
            }
        };
        if matches!(
            self.focused_canvas(),
            Some(Workspace::Arrange | Workspace::Pattern)
        ) {
            self.suspend_follow();
        }
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Arrange) if self.evaluated_arrange_canvas() => {
                return self.move_arrangement_page(forward, step_count);
            }
            Some(layout::DeckKind::Arrange) => {
                self.move_selection(signed(6));
            }
            Some(layout::DeckKind::Pattern) => {
                let bar_steps = self.editing_time_signature().steps_per_bar();
                let stride = bar_steps.saturating_mul(step_count);
                self.cursor = if forward {
                    self.cursor
                        .saturating_add(stride)
                        .min(self.current_length().saturating_sub(1))
                } else {
                    self.cursor.saturating_sub(stride)
                };
                self.clamp_note_voice();
            }
            Some(layout::DeckKind::Mixer) => {
                let page = self.view_state.mixer_page_size.max(1);
                self.move_selection(signed(page));
            }
            Some(layout::DeckKind::Bank) => {
                if self.view_state.bank_mode == BankMode::Launch {
                    let lane_count = self.doc.project().lanes.len();
                    let stride = 6usize.saturating_mul(step_count);
                    if lane_count > 0 {
                        self.view_state.bank_lane_idx = if forward {
                            self.view_state
                                .bank_lane_idx
                                .saturating_add(stride)
                                .min(lane_count - 1)
                        } else {
                            self.view_state.bank_lane_idx.saturating_sub(stride)
                        };
                        self.sync_bank_part_selection();
                    }
                } else {
                    self.move_selection(signed(6));
                }
            }
            Some(kind) if kind.is_object() => {
                if matches!(self.detail, Detail::Instrument(_))
                    && self.rack_ui.tab == RackTab::Patchbay
                {
                    if let Some(inst_id) = self.detail_instrument() {
                        if let Some(inst) = self.instrument(inst_id) {
                            let zone_idx = self.active_zone_index(&inst.rack);
                            if let Some(zone) = inst.rack.zones.get(zone_idx).cloned() {
                                self.rack_patchbay_navigate_page(&zone, forward, step_count);
                            }
                        }
                    }
                    return Ok(Outcome::default());
                }
                self.move_selection(signed(6));
            }
            Some(layout::DeckKind::Graph) => {
                let lengths = self.graph_column_lengths();
                let stride = 6usize.saturating_mul(step_count);
                let (col, row) = self.graph_cursor();
                let len = lengths.get(*col).copied().unwrap_or(0);
                *row = if forward {
                    row.saturating_add(stride).min(len.saturating_sub(1))
                } else {
                    row.saturating_sub(stride)
                };
            }
            Some(layout::DeckKind::Take) => {
                let total_bars = self.current_take().map_or(0, |t| t.bars() as usize);
                let stride = 4usize.saturating_mul(step_count);
                self.takes.cursor_bar = if forward {
                    self.takes
                        .cursor_bar
                        .saturating_add(stride)
                        .min(total_bars.saturating_sub(1))
                } else {
                    self.takes.cursor_bar.saturating_sub(stride)
                };
                self.sync_take_visual_marks();
            }
            Some(layout::DeckKind::Sample) => {
                self.navigate_sample_deck_page(forward, step_count);
                return Ok(Outcome::default());
            }
            Some(layout::DeckKind::Macros) => {
                self.step_macro_vertical(signed(6), false);
            }
            Some(layout::DeckKind::Midi) => {
                let stride = 6usize.saturating_mul(step_count);
                if self.devices.tab == DevicesTab::Audio {
                    let total = AudioDeckRow::ALL.len();
                    self.devices.cursor = if forward {
                        self.devices
                            .cursor
                            .saturating_add(stride)
                            .min(total.saturating_sub(1))
                    } else {
                        self.devices.cursor.saturating_sub(stride)
                    };
                } else {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                    self.midi.cursor = if forward {
                        self.midi
                            .cursor
                            .saturating_add(stride)
                            .min(total.saturating_sub(1))
                    } else {
                        self.midi.cursor.saturating_sub(stride)
                    };
                }
            }
            _ => return Ok(Outcome::default()),
        }
        self.follow_deck();
        Ok(Outcome::default())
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
            self.scope = EditScope::Definition;
        }
        if self
            .selected_instrument
            .is_some_and(|id| self.instrument(id).is_none())
        {
            self.selected_instrument = self.doc.project().instruments.first().map(|i| i.id);
        }
        self.retain_decks();
        if matches!(self.selected_channel, ChannelRef::Channel(id) if self.channel(id).is_none()) {
            self.selected_channel = ChannelRef::Master;
        }
        let placement_context = match self.scope {
            EditScope::Placement(id) => self.placement(id).map(|(l, p)| (p.node, l.instrument)),
            EditScope::Definition if self.arrange_canvas_focused() => self
                .selected_placement
                .and_then(|id| self.placement(id).map(|(l, p)| (p.node, l.instrument))),
            _ => None,
        };
        if let Some((node, instrument)) = placement_context {
            self.selected_node = Some(node);
            self.selected_instrument = Some(instrument);
        } else if self.arrange_canvas_focused() {
            if let Some(inst) = self.selected_lane_object().map(|l| l.instrument) {
                self.selected_instrument = Some(inst);
            }
        }
        self.sync_view();
        if matches!(self.scope, EditScope::Placement(id) if self.placement(id).is_none()) {
            self.scope = EditScope::Definition;
        }
        self.cursor = self.cursor.min(self.current_length().saturating_sub(1));
        self.clamp_note_voice();
        self.clamp_mixer_slot();
        self.clamp_macro_binding_cursor();
        self.arrange_ui.step = self
            .arrange_ui
            .step
            .min(self.doc.project().arrangement_steps().saturating_sub(1) as u32);
        self.normalize_arrangement_event();
        if let Some(rack) = self
            .detail_instrument()
            .or(self.selected_instrument)
            .and_then(|id| self.instrument(id))
            .map(|i| i.rack.clone())
        {
            self.clamp_rack_state(&rack);
        }
        let count = self.control_descriptors().len();
        self.control_cursor = self.control_cursor.min(count.saturating_sub(1));
    }
    pub(super) fn select_node(&mut self, id: Id) -> Result<()> {
        ensure!(self.node(id).is_some(), "Node missing");
        self.suspend_follow();
        self.push_back();
        self.selected_node = Some(id);
        self.show_workspace(Workspace::Pattern);
        self.scope = EditScope::Definition;
        self.cursor = 0;
        self.query.clear();
        self.sync_kit_octave_for_node(id, EditScope::Definition, true);
        Ok(())
    }
    pub(super) fn select_placement(&mut self, id: Id) -> Result<()> {
        ensure!(self.block(id).is_some(), "Placement missing");
        self.push_back();
        self.set_placement_context(id)?;
        self.show_detail(Detail::Placement(id));
        Ok(())
    }
    pub(super) fn set_placement_context(&mut self, id: Id) -> Result<()> {
        let block = self.block(id).context("Placement missing")?;
        self.suspend_follow();
        self.selected_lane = Some(block.lane);
        self.selected_placement = Some(id);
        self.arrange_ui.step = block.start_step().max(0) as u32;
        if let Some(lane) = self.lane(block.lane) {
            self.selected_instrument = Some(lane.instrument);
        }
        if let Some(p) = block.as_play() {
            self.selected_node = Some(p.node);
        }
        Ok(())
    }
    pub fn open_instrument(&mut self, id: Id) -> Result<()> {
        let name = self
            .instrument(id)
            .context("Instrument missing")?
            .name
            .clone();
        let prev = match self.detail {
            Detail::Instrument(cur) => Some(cur),
            _ => self.selected_instrument,
        };
        let switched = prev != Some(id);
        self.push_back();
        self.selected_instrument = Some(id);
        self.show_detail(Detail::Instrument(id));
        if switched {
            self.rack_ui.panel_slot = 0;
            self.control_cursor = 0;
        }
        self.status = format!("Instrument '{name}' · e edit");
        Ok(())
    }
    pub fn open_channel(&mut self, channel: ChannelRef) -> Result<()> {
        ensure!(self.strip(channel).is_some(), "Channel missing");
        let name = match channel {
            ChannelRef::Master => "Master".to_string(),
            ChannelRef::Channel(id) => self
                .project()
                .mixer
                .channels
                .iter()
                .find(|c| c.id == id)
                .map_or_else(|| format!("Channel {id}"), |c| c.name.clone()),
        };
        self.push_back();
        self.selected_channel = channel;
        self.show_detail(Detail::Channel(channel));
        self.status = format!("Channel '{name}' · e edit");
        Ok(())
    }
    pub fn open_effect(&mut self, device: Id) -> Result<()> {
        let (owner, eff) = self.effect(device).context("Effect missing")?;
        let name = eff.name.clone();
        self.push_back();
        self.selected_channel = owner;
        self.show_detail(Detail::Effect(device));
        self.control_cursor = 0;
        self.status = format!("Effect '{name}' · e edit");
        Ok(())
    }
    pub fn open_lane(&mut self, id: Id) -> Result<()> {
        let (lane_name, instrument, inst_name, first_node) = {
            let lane = self.lane(id).context("Lane missing")?;
            let node = lane
                .launch
                .first()
                .map(|l| l.node)
                .or_else(|| lane.placements.first().map(|p| p.node));
            let inst_name = self
                .instrument(lane.instrument)
                .map_or_else(|| "Unassigned".to_string(), |i| i.name.clone());
            (lane.name.clone(), lane.instrument, inst_name, node)
        };
        self.suspend_follow();
        self.push_back();
        self.selected_lane = Some(id);
        self.selected_instrument = Some(instrument);
        if let Some(node) = first_node {
            self.selected_node = Some(node);
        }
        self.normalize_arrangement_event();
        self.show_detail(Detail::Lane(id));
        self.control_cursor = 0;
        self.status = format!("Lane '{lane_name}' · {inst_name} · e edit");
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
                self.sync_kit_octave_for_node(id, self.scope, true);
            }
        }
        Ok(out)
    }

    pub fn set_zoomed(&mut self, zoomed: bool) {
        self.layout.set_zoom(zoomed);
        self.sync_view();
    }

    pub fn toggle_zoom(&mut self) {
        self.toggle_deck_zoom();
    }

    pub fn set_rack_tab(&mut self, tab: RackTab) {
        self.rack_ui.tab = tab;
        self.control_cursor = 0;
        self.reset_midi_pickup();
        self.status = format!("Rack tab: {}", tab.label());
    }

    pub fn set_rack_panel_slot(&mut self, slot: usize) {
        self.rack_ui.panel_slot = slot;
        self.control_cursor = 0;
        if let Some(rack) = self
            .detail_instrument()
            .or(self.selected_instrument)
            .and_then(|id| self.instrument(id))
            .map(|i| i.rack.clone())
        {
            self.clamp_rack_state(&rack);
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
                        crate::view::CompositionTarget::Instrument(id) => {
                            crate::view::GraphTarget::Instrument(id)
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

    pub fn set_bank_mode(&mut self, mode: BankMode) {
        self.view_state.bank_mode = mode;
        if mode == BankMode::Launch {
            self.sync_bank_part_selection();
        }
        self.status = match mode {
            BankMode::Launch => "Bank · Launch".into(),
            BankMode::Material => "Bank · Material".into(),
        };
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
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| {
                self.active_instrument()
                    .or(self.selected_instrument)
                    .and_then(|id| self.sampler_target_for_instrument(id))
            })
            .context("Select an instrument with a Sampler module first")?;
        self.open_sample_edit_picker(inst, zone, module)
    }

    pub fn set_edit_mode(&mut self, enabled: bool) -> Result<Outcome> {
        if enabled {
            match self.overlays.top_mut() {
                Some(crate::state::ActiveOverlay::Settings) => {
                    self.settings_ui.editing_values = true;
                    Ok(Outcome::default())
                }
                Some(crate::state::ActiveOverlay::SongProperties(sp)) => {
                    sp.editing_values = true;
                    Ok(Outcome::default())
                }
                Some(_) => Ok(Outcome::default()),
                None if self.input.workspace_mode == crate::state::WorkspaceMode::Edit => {
                    Ok(Outcome::default())
                }
                None => {
                    let scope = self.normal_scope();
                    self.enter_edit_mode(scope)
                }
            }
        } else {
            match self.overlays.top_mut() {
                Some(crate::state::ActiveOverlay::Settings) => {
                    self.settings_ui.editing_values = false;
                }
                Some(crate::state::ActiveOverlay::SongProperties(sp)) => {
                    sp.editing_values = false;
                }
                Some(_) => {}
                None if self.input.workspace_mode == crate::state::WorkspaceMode::Edit => {
                    self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
                    self.view_state.pattern_compose.active = false;
                    self.view_state.pattern_compose.tuplet_split_prompt = false;
                    self.input.count = None;
                    self.status = "Normal mode".into();
                }
                None if self.view_state.pattern_compose.active => {
                    self.view_state.pattern_compose.active = false;
                    self.view_state.pattern_compose.tuplet_split_prompt = false;
                    self.status = "Normal mode".into();
                }
                None => {}
            }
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

    pub fn set_step_insert_mode(&mut self) -> Result<Outcome> {
        self.enter_step_insert()
    }

    pub fn select_control(&mut self, idx: usize) {
        let count = self.control_descriptors().len();
        self.control_cursor = idx.min(count.saturating_sub(1));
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
                    self.select_library_node(Some(id));
                }
                return;
            }
            Some(kind) if kind.is_object() => {
                let count = self.control_descriptors().len();
                if count > 0 {
                    self.control_cursor = (self.control_cursor as isize + delta)
                        .clamp(0, count as isize - 1)
                        as usize;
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
                self.cursor = (self.cursor as isize + delta)
                    .clamp(0, self.current_length().saturating_sub(1) as isize)
                    as usize;
            }
            Some(layout::DeckKind::Mixer) => {
                let ids = self.channels();
                if !ids.is_empty() {
                    let at = ids
                        .iter()
                        .position(|&c| c == self.selected_channel)
                        .unwrap_or(0);
                    self.selected_channel =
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
        if let Some(inst_id) = self.selected_lane_object().map(|l| l.instrument) {
            self.selected_instrument = Some(inst_id);
        }
        let pattern_deck_node = self
            .layout
            .focused()
            .filter(|d| d.kind == layout::DeckKind::Pattern)
            .and_then(|d| match d.target {
                layout::Target::Node(id) if self.node(id).is_some() => Some(id),
                _ => None,
            });
        if let Some(focused_node) = pattern_deck_node {
            self.selected_node = Some(focused_node);
        } else if let Some(Block {
            kind: BlockKind::Play { placement, .. },
            ..
        }) = selected.and_then(|id| self.block(id))
        {
            self.selected_node = Some(placement.node);
        }
        self.normalize_arrangement_event();
        if !self.follow.active() {
            self.sync_arrange_viewport();
        }
        self.follow_deck();
    }
    pub(super) fn back(&mut self) -> Result<Outcome> {
        if self.is_any_auditioning() {
            return self.stop_audition();
        }
        if self.deck_focused()
            && matches!(self.detail, Detail::Instrument(_))
            && self.rack_ui.tab == RackTab::Patchbay
            && self.rack_ui.patchbay_cable_id.is_some()
        {
            self.rack_ui.patchbay_cable_id = None;
            self.status = "Patchbay · cable deselected".into();
            return Ok(Outcome::default());
        }
        if self.layout.zoomed() {
            self.layout.set_zoom(false);
            self.sync_view();
            return Ok(Outcome::default());
        }
        if let Some(navigation) = self.back.pop() {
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
            let Some(control) = self.control_descriptors().get(self.control_cursor).cloned() else {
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
                ControlTarget::Instrument(id) => self.open_instrument(id)?,
                ControlTarget::Output(id) => self.open_channel(ChannelRef::Channel(id))?,
                ControlTarget::Effect(id) => self.open_effect(id)?,
                ControlTarget::EffectChannel(id) => {
                    return self.begin_workflow(WorkflowKind::MoveEffect(id));
                }
                ControlTarget::Lane(id) => self.open_lane(id)?,
                ControlTarget::Placement(id) => {
                    self.push_back();
                    self.set_placement_context(id)?;
                    self.show_workspace(Workspace::Pattern);
                    self.scope = EditScope::Placement(id);
                    self.cursor = 0;
                    self.clamp_note_voice();
                    if let Some(node_id) = self.selected_node {
                        self.sync_kit_octave_for_node(node_id, EditScope::Placement(id), true);
                    }
                }
                ControlTarget::PlacementContext(id) => {
                    return self.open_placement_context_picker(id);
                }
                ControlTarget::SectionValue { section, address } => {
                    return self.begin_section_value_input(section, address, String::new());
                }
                ControlTarget::SectionTimeSignature(section) => {
                    return self.begin_section_time_signature_value_input(section, String::new());
                }
                ControlTarget::InstanceValue { instance, address } => {
                    return self.begin_instance_value_input(instance, address, String::new());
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
                ControlTarget::SamplerSource {
                    instrument,
                    zone,
                    module,
                } => {
                    return self.begin_sample_browser(browser::BrowserTarget::AssignModule {
                        instrument,
                        zone_id: zone,
                        module_id: Some(module),
                    });
                }
                ControlTarget::Param(ParamAddress::Effect {
                    device,
                    param: EffectParam::EnvPattern,
                }) => {
                    return self.open_groove_browser_for(device);
                }
                ControlTarget::Param(address) => {
                    return self.begin_param_value_input(address, String::new());
                }
                ControlTarget::Zone { instrument, field } => {
                    return match field {
                        ZoneControl::SamplePath | ZoneControl::Name => {
                            self.open_zone_control(instrument, field)
                        }
                        _ => self.begin_zone_field_value_input(instrument, field, String::new()),
                    };
                }
                ControlTarget::PlacementStart(id) => {
                    return self.begin_placement_start_value_input(id, String::new());
                }
                ControlTarget::PlacementLength(id) => {
                    return self.begin_placement_length_value_input(id, String::new());
                }
                ControlTarget::PlacementOffset(id) => {
                    return self.begin_placement_offset_value_input(id, String::new());
                }
                ControlTarget::ChannelOutput(id) => {
                    return self.open_graph_route_channel_picker(id);
                }
                ControlTarget::FilterEnvSource(id) => {
                    return self.open_filter_env_source_picker(id);
                }
                ControlTarget::Mute(_)
                | ControlTarget::Solo(_)
                | ControlTarget::Bypass(_)
                | ControlTarget::PlacementScope(_)
                | ControlTarget::PlacementPhase(_) => {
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
                if self.scope == EditScope::Definition {
                    if let Some(node) = self.selected_node_object() {
                        if matches!(node.body, NodeBody::Apply { .. }) {
                            let sources = node.body.sources();
                            if !sources.is_empty() {
                                let idx = self.source_cursor.min(sources.len() - 1);
                                self.source_cursor = idx;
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
                        if let ChannelRef::Channel(cid) = self.selected_channel {
                            self.open_graph_route_channel_picker(cid)
                        } else {
                            Ok(Outcome::default())
                        }
                    }
                    MixerSlot::Fader => self.begin_param_value_input(
                        ParamAddress::Channel {
                            channel: self.selected_channel,
                            param: ChannelParam::Gain,
                        },
                        String::new(),
                    ),
                    MixerSlot::Pan => self.begin_param_value_input(
                        ParamAddress::Channel {
                            channel: self.selected_channel,
                            param: ChannelParam::Pan,
                        },
                        String::new(),
                    ),
                    MixerSlot::Send(idx) => {
                        if let Some((ch, target)) = self.mixer_focused_send(idx) {
                            self.begin_param_value_input(
                                ParamAddress::Send {
                                    channel: ChannelRef::Channel(ch),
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

    /// Channel associated with the currently focused deck's active lane, node,
    /// instrument, effect, or channel.
    pub(crate) fn active_track_channel(&self) -> Option<ChannelRef> {
        let instrument = match self.focused_deck_kind() {
            Some(layout::DeckKind::Channel) => match self.detail {
                Detail::Channel(ch) => return Some(ch),
                _ => return None,
            },
            Some(layout::DeckKind::Effect) => match self.detail {
                Detail::Effect(dev) => return self.effect(dev).map(|(ch, _)| ch),
                _ => return None,
            },
            Some(layout::DeckKind::Instrument) => self.detail_instrument(),
            Some(layout::DeckKind::Lane) => match self.detail {
                Detail::Lane(id) => self.lane(id).map(|l| l.instrument),
                _ => None,
            },
            Some(layout::DeckKind::Placement) => match self.detail {
                Detail::Placement(id) => self
                    .block(id)
                    .and_then(|b| self.lane(b.lane))
                    .map(|l| l.instrument),
                _ => None,
            },
            Some(layout::DeckKind::Sample) => self
                .focused_sample_target()
                .map(|(inst, _, _)| inst)
                .or_else(|| self.active_instrument()),
            Some(layout::DeckKind::Pattern) => self
                .selected_node
                .and_then(|node| self.node_instrument_id(node, self.scope))
                .or_else(|| self.active_instrument()),
            Some(layout::DeckKind::Arrange) => self
                .selected_lane_object()
                .map(|l| l.instrument)
                .or_else(|| self.active_instrument()),
            Some(layout::DeckKind::Bank) => {
                if self.view_state.bank_mode == BankMode::Launch {
                    self.doc
                        .project()
                        .lanes
                        .get(self.view_state.bank_lane_idx)
                        .map(|l| l.instrument)
                        .or_else(|| self.active_instrument())
                } else {
                    self.selected_node
                        .and_then(|node| self.node_instrument_id(node, EditScope::Definition))
                        .or_else(|| self.active_instrument())
                }
            }
            Some(layout::DeckKind::Graph) => match self.focused_graph_entity() {
                Some(crate::view::GraphTarget::Channel(ch)) => return Some(ch),
                Some(crate::view::GraphTarget::Effect(dev)) => {
                    return self.effect(dev).map(|(ch, _)| ch);
                }
                Some(crate::view::GraphTarget::Instrument(id)) => Some(id),
                Some(crate::view::GraphTarget::Lane(id)) => self.lane(id).map(|l| l.instrument),
                Some(crate::view::GraphTarget::Node(id)) => {
                    self.node_instrument_id(id, EditScope::Definition)
                }
                _ => self.active_instrument(),
            },
            _ => self
                .selected_lane_object()
                .map(|l| l.instrument)
                .or_else(|| self.active_instrument()),
        };
        let inst = instrument.and_then(|id| self.instrument(id))?;
        Some(ChannelRef::Channel(inst.channel))
    }

    /// Resolve the instrument associated with `node_id` in `scope`:
    /// 1. Placement scope -> that placement's lane's instrument.
    /// 2. Currently selected lane if any of its placements/launch slots/section items read `node_id`.
    /// 3. Any lane reading `node_id` (preferring `selected_instrument` and direct readers).
    /// 4. Unattached node -> active/selected instrument.
    pub(crate) fn node_instrument_id(&self, node_id: Id, scope: EditScope) -> Option<Id> {
        if let EditScope::Placement(pid) = scope {
            if let Some((lane, _)) = self.placement(pid) {
                return Some(lane.instrument);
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
                return Some(lane.instrument);
            }
        }
        let mut direct_first: Option<Id> = None;
        let mut derived_first: Option<Id> = None;
        let mut selected_matches_direct = false;
        let mut selected_matches_derived = false;
        for lane in &project.lanes {
            if lane_reads_direct(lane) {
                if direct_first.is_none() {
                    direct_first = Some(lane.instrument);
                }
                if self.selected_instrument == Some(lane.instrument) {
                    selected_matches_direct = true;
                }
            } else if lane_reads_derived(lane) {
                if derived_first.is_none() {
                    derived_first = Some(lane.instrument);
                }
                if self.selected_instrument == Some(lane.instrument) {
                    selected_matches_derived = true;
                }
            }
        }
        if selected_matches_direct {
            return self.selected_instrument;
        }
        if let Some(id) = direct_first {
            return Some(id);
        }
        if selected_matches_derived {
            return self.selected_instrument;
        }
        if let Some(id) = derived_first {
            return Some(id);
        }
        self.active_instrument().or(self.selected_instrument)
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
        let Some(inst_id) = self.node_instrument_id(node_id, scope) else {
            return;
        };
        let Some(layout) = kit_zone_layout(project, inst_id) else {
            return;
        };
        let Some((default_octave, _center_midi)) = kit_default_octave_and_center(project, inst_id)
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
    /// True when the Kit's active zones fit within a compact drum-kit span (<= 18 semitones).
    pub(crate) fn is_compact(&self) -> bool {
        self.max_midi.saturating_sub(self.min_midi) <= 18
    }

    /// Visible vertical pitch range for an empty Notes piano roll centered on the Kit's zones,
    /// biased around `center_midi` so the lowest octave of pads (`C2` through `Bb2`/`C3`) is
    /// immediately visible.
    pub(crate) fn empty_pitch_range(&self) -> (u8, u8) {
        if self.is_compact() {
            let half_below = self
                .center_midi
                .saturating_sub(self.min_midi)
                .saturating_add(1);
            let lo = self.center_midi.saturating_sub(half_below);
            let hi = self
                .max_midi
                .saturating_add(2)
                .max(lo.saturating_add(13))
                .min(127);
            (lo, hi)
        } else {
            let lo = self
                .center_midi
                .saturating_sub(10)
                .min(self.min_midi.saturating_sub(1));
            let hi = lo.saturating_add(19).min(127);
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
/// for any multi-zone instrument (`zones.len() > 1`). Returns `None` for single-zone instruments.
pub(crate) fn kit_zone_layout(project: &Project, instrument_id: Id) -> Option<KitZoneLayout> {
    let inst = project.instrument(instrument_id)?;
    if inst.rack.zones.len() <= 1 {
        return None;
    }
    let mut raw_min_midi = u8::MAX;
    let mut raw_max_midi = 0u8;
    let mut min_midi = u8::MAX;
    let mut max_midi = 0u8;
    for zone in &inst.rack.zones {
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
    let center_midi = if max_midi.saturating_sub(min_midi) <= 18 {
        ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8
    } else {
        min_midi.saturating_add(9).min(max_midi)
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
pub(crate) fn kit_default_octave_and_center(
    project: &Project,
    instrument_id: Id,
) -> Option<(i8, u8)> {
    let layout = kit_zone_layout(project, instrument_id)?;
    Some((layout.default_octave, layout.center_midi))
}

/// Compact per-MIDI zone labels `(midi, zone_name)` for multi-zone instruments (`zones.len() > 1`),
/// sorted ascending and deduplicated by MIDI note.
pub(crate) fn kit_zone_labels(project: &Project, instrument_id: Id) -> Vec<(u8, String)> {
    let Some(inst) = project.instrument(instrument_id) else {
        return Vec::new();
    };
    if inst.rack.zones.len() <= 1 {
        return Vec::new();
    }
    let mut entries: Vec<(u8, String)> = Vec::new();
    for zone in &inst.rack.zones {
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
    use cadence_core::material::{InstrumentInstance, Lane, Launchable, Node, NodeBody, Project};
    use cadence_core::music::{NoteEvent, Pitch};
    use cadence_core::rack::{RackPatch, RackZone};

    fn make_drum_kit_rack(kit_name: &str, pads: &[(u8, &str)]) -> RackPatch {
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
        let ch_id = 1;
        project
            .mixer
            .channels
            .push(cadence_core::mixer::Channel::new(
                ch_id,
                cadence_core::mixer::ChannelKind::Audio,
                "Main",
            ));
        let synth_id = 2;
        let kit_id = 3;
        project.instruments.push(InstrumentInstance {
            id: synth_id,
            name: "Lead".into(),
            channel: ch_id,
            rack: RackPatch::default_synth(),
        });
        project.instruments.push(InstrumentInstance {
            id: kit_id,
            name: "TR-909 Synth".into(),
            channel: ch_id,
            rack: make_drum_kit_rack(
                "TR-909 Synth",
                &[
                    (36, "Kick"),
                    (38, "Snare"),
                    (39, "Clap"),
                    (42, "CH"),
                    (46, "OH"),
                ],
            ),
        });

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
        let ch_id = 1;
        project
            .mixer
            .channels
            .push(cadence_core::mixer::Channel::new(
                ch_id,
                cadence_core::mixer::ChannelKind::Audio,
                "Main",
            ));
        let kit_id = 10;
        let wide_kit_id = 11;
        project.instruments.push(InstrumentInstance {
            id: kit_id,
            name: "TR-909 Synth".into(),
            channel: ch_id,
            rack: make_drum_kit_rack(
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
        });
        project.instruments.push(InstrumentInstance {
            id: wide_kit_id,
            name: "TR-808".into(),
            channel: ch_id,
            rack: make_drum_kit_rack("TR-808", &[(36, "BD"), (42, "CH"), (48, "MC"), (51, "MA")]),
        });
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
        let filled = vec![NoteEvent::midi(0, 36).with_velocity(0.9).with_gate(0.5)];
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
        app.selected_instrument = Some(kit_id);
        assert_eq!(app.note_octave(), 4);

        // Selecting an empty Kit node immediately snaps keyboard octave to 2 (C2 Kick).
        app.apply(Action::SelectNode {
            node: empty_node_id,
        })
        .unwrap();
        assert_eq!(app.note_octave(), 2);

        // Entering Step Insert and pressing `z` writes MIDI 36 (C2 Kick) immediately.
        app.set_step_insert_mode().unwrap();
        app.press_keys(["z"]).unwrap();
        let NodeBody::Notes { events, .. } = &app.node(empty_node_id).unwrap().body else {
            panic!("expected Notes");
        };
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].step, 0);
        assert_eq!(events[0].pitch, Pitch::Midi(36));
        app.press_keys(["Esc"]).unwrap();

        // Opening a non-empty Kit node while octave is 4 (outside 36..=46), then entering
        // Step Insert snaps octave to 2.
        app.input.octave = 4;
        app.apply(Action::SelectNode {
            node: nonempty_node_id,
        })
        .unwrap();
        assert_eq!(app.note_octave(), 4);
        app.set_step_insert_mode().unwrap();
        assert_eq!(app.note_octave(), 2);
        app.press_keys(["Esc"]).unwrap();

        // On TR-808 (36..=51), octave 3 (48..=59) overlaps the kit range and is preserved on Step Insert.
        app.selected_instrument = Some(wide_kit_id);
        app.apply(Action::SelectNode { node: wide_node_id })
            .unwrap();
        app.input.octave = 3;
        app.set_step_insert_mode().unwrap();
        assert_eq!(app.note_octave(), 3);
    }

    #[test]
    fn composition_graph_focus_drives_active_track_channel_and_workflow_context() {
        let mut app = App::new_in_memory(Project::demo(), "comp-graph-focus.json".into()).unwrap();
        app.press_keys(["g", "G", "v"]).unwrap();
        assert_eq!(app.view_state.graph_mode, GraphMode::Composition);

        let target_inst = app.doc.project().instruments[1].id;
        let target_ch = app.instrument(target_inst).unwrap().channel;
        app.focus_composition_target(crate::view::CompositionTarget::Instrument(target_inst));

        assert_eq!(
            app.focused_graph_entity(),
            Some(crate::view::GraphTarget::Instrument(target_inst))
        );
        assert_eq!(
            app.active_track_channel(),
            Some(ChannelRef::Channel(target_ch))
        );
        assert_eq!(app.workflow_context().instrument, Some(target_inst));
    }

    #[test]
    fn placement_audition_uses_lane_instrument_rather_than_selected_instrument() {
        let mut app = App::new_in_memory(Project::demo(), "place-audition.json".into()).unwrap();
        let lane0 = &app.doc.project().lanes[0];
        let lane0_inst = lane0.instrument;
        let pl0_id = lane0.placements[0].id;
        let other_inst = app
            .doc
            .project()
            .instruments
            .iter()
            .find(|i| i.id != lane0_inst)
            .expect("second demo instrument")
            .id;

        app.selected_instrument = Some(other_inst);
        app.placement_audition(pl0_id).unwrap();
        let aud = app.live.audition.expect("audition started");
        assert_eq!(
            aud.instrument, lane0_inst,
            "placement_audition must audition on placement's lane.instrument, not selected_instrument"
        );
    }
}
