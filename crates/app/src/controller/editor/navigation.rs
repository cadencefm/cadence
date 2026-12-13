//! Selection, focus, the context deck and back navigation.
use super::*;
#[cfg(test)]
use cadence_core::domain::{NoteGate, Velocity};

impl App {
    /// Route a new definition directly into the invoking lens. Creation
    /// detaches inspection from the previous placement, including in a pin.
    pub(in crate::controller) fn focus_new_material(
        &mut self,
        id: Id,
        tile: Option<crate::layout::TileId>,
    ) -> Result<()> {
        if let Some(tile) = tile {
            self.editor.workspace.detach_material(Some(tile), id)?;
            self.select_material_stage_in_tile(tile, id, None, true)
        } else {
            self.select_node(id)?;
            self.editor.workspace.detach_material(None, id)
        }
    }

    /// Keep the Composition Graph's cursor on `target` after a chain change alters columns.
    pub(crate) fn focus_composition_target(&mut self, target: crate::view::CompositionTarget) {
        self.editor
            .workspace
            .reveal_composition_target(self.playback.project(), target);
    }

    pub(in crate::controller) fn inspect_local_placement(
        &mut self,
        placement: Option<Id>,
    ) -> Result<Outcome> {
        let held = self
            .pattern_canvas_focused()
            .then(|| self.lenses().material_state().occurrence)
            .flatten();
        let id = placement
            .or_else(|| held.map(|at| at.placement))
            .or(self.selected_placement())
            .context("Select a placement")?;
        ensure!(self.placement(id).is_some(), "Placement missing");
        if held.is_some_and(|at| at.placement == id) {
            self.material_context().check()?;
            let origin = self.navigation();
            self.select_material_scope(
                self.layout().focus(),
                MaterialEditScope::PlacementLocal(id),
            )?;
            self.editor.workspace.push_navigation(origin);
        } else {
            self.push_back();
            self.set_placement_context(id)?;
            self.show_workspace(Workspace::Pattern);
            self.editor
                .workspace
                .begin_material(EditScope::Placement(id));
        }
        if let Some(node_id) = self.selected_node() {
            self.sync_kit_octave_for_node(node_id, EditScope::Placement(id), true);
        }
        self.set_status("Placement-relative exceptions · shared sources remain linked");
        Ok(Outcome::default())
    }

    pub(crate) fn navigation(&self) -> Navigation {
        self.editor
            .workspace
            .navigation(self.is_arrangement_inspection())
    }
    pub(crate) fn restore_navigation(&mut self, n: Navigation) {
        let restored = self
            .editor
            .workspace
            .restore_navigation(n, self.playback.project());
        self.editor.workspace.suppress_cross_deck_hover();
        if restored.moved {
            self.suspend_follow();
        }
        if restored.inspecting {
            self.open_sheet_overlay(crate::state::ActiveOverlay::ArrangementInspect);
        }
        self.sync_view();
        self.normalize_focus();
    }
    pub(crate) fn push_back(&mut self) {
        self.editor.workspace.push_navigation(self.navigation());
    }
    /// Open an object's deck in the working spot, or focus it where it is.
    pub(crate) fn show_detail(&mut self, detail: Detail) {
        if let Some(deck) = Self::object_deck(detail) {
            self.show_deck(deck);
        }
    }
    pub(crate) fn select_library_node(&mut self, node: Option<Id>) {
        if self.selected_node() == node {
            return;
        }
        self.suspend_follow();
        if matches!(self.scope(), EditScope::Placement(_))
            && self.overlays().search_query().is_none()
        {
            self.push_back();
        }
        self.editor.workspace.select_library_material(node);
        if let Some(id) = node {
            self.sync_kit_octave_for_node(id, EditScope::Definition, true);
        }
    }
    pub(crate) fn follow_deck(&mut self) {
        self.sync_view();
    }
    /// Open the selection's sound, lane or channel in a deck, or close the
    /// object deck that has focus.
    pub(crate) fn set_deck_visible(&mut self, visible: bool) -> Result<()> {
        if visible {
            // An object deck already on screen takes focus, pinned ones first.
            let tiles = self.layout().tiles();
            let shown = tiles
                .iter()
                .find(|t| t.pinned && t.deck.kind.is_object())
                .or_else(|| tiles.iter().find(|t| t.deck.kind.is_object()))
                .map(|t| t.deck.clone());
            if let Some(deck) = shown {
                self.show_deck(deck);
                return Ok(());
            }
            let target = if self.workspace() == Workspace::Mixer {
                Detail::Rack(self.selected_rack())
            } else if let Some(id) = self.selected_voice_rack_id() {
                Detail::Rack(RackRef::Rack(id))
            } else {
                Detail::Rack(self.selected_rack())
            };
            self.push_back();
            self.show_detail(target);
            self.set_status("Deck open");
        } else if self.layout().focused().is_some_and(|d| d.kind.is_object()) {
            self.close_deck()?;
        }
        Ok(())
    }
    pub(crate) fn pin_deck(&mut self, pinned: bool) -> Result<()> {
        let focused = self.layout().focus();
        if self.layout().is_pinned(focused) != pinned {
            self.toggle_deck_pin()?;
        }
        Ok(())
    }
    pub(crate) fn cycle_focus(&mut self) {
        self.cycle_decks(true);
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
        let next =
            (self.source_cursor() as isize + delta).clamp(0, sources.len() as isize - 1) as usize;
        self.set_source_cursor(next);
        if let Some(src) = self.node(sources[next]) {
            self.set_status(format!(
                "Source {}/{}: {} ({})",
                next + 1,
                sources.len(),
                src.display_name(),
                kind_label(&src.body),
            ));
        }
    }
    pub(crate) fn navigate_edge(&mut self, end: bool) {
        if matches!(
            self.focused_canvas(),
            Some(Workspace::Arrange | Workspace::Pattern)
        ) {
            self.suspend_follow();
        }
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Bank) => {
                if !self.bank_target_is_material() {
                    self.focus_bank_part(crate::workspace::BankTarget::Edge { end });
                } else {
                    let (node, total) = {
                        let nodes = self.visible_nodes();
                        let picked = if end { nodes.last() } else { nodes.first() }.map(|n| n.id);
                        (picked, nodes.len())
                    };
                    self.editor.workspace.bank_material_edge(total, end);
                    self.select_library_node(node);
                }
            }
            Some(kind) if kind.is_object() => {
                if matches!(self.detail(), Detail::Rack(_))
                    && self.rack_ui().tab == RackTab::Patchbay
                {
                    if let Some(rack) = self.detail_voice_rack_id() {
                        self.editor.workspace.select_patchbay_edge(
                            self.playback.project(),
                            rack,
                            end,
                        );
                        self.update_patchbay_status(rack);
                    }
                    return;
                }
                self.set_control_cursor(if end { usize::MAX } else { 0 });
            }
            Some(layout::DeckKind::Pattern) => {
                self.set_cursor(if end { usize::MAX } else { 0 });
            }
            Some(layout::DeckKind::Sample) => {
                self.navigate_sample_deck_edge(end);
                return;
            }
            Some(layout::DeckKind::Arrange) => {
                let target = if end {
                    let project = self.project();
                    if self.arrange_ui().view == ArrangeView::Placements {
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
                self.move_score_cursor(None, target);
            }
            Some(layout::DeckKind::Mixer) => {
                let racks = self.all_racks();
                if let Some(&rack) = if end { racks.last() } else { racks.first() } {
                    self.editor
                        .workspace
                        .select_mixer_strip(self.playback.project(), rack);
                }
            }
            Some(layout::DeckKind::Midi) => {
                use crate::devices::Row;
                let _ = self.select_device_row(if end { Row::Last } else { Row::First });
            }
            Some(layout::DeckKind::Graph) => {
                self.editor
                    .workspace
                    .graph_edge(self.playback.project(), end);
            }
            Some(layout::DeckKind::Take) => {
                self.move_take_cursor(if end { usize::MAX } else { 0 });
            }
            Some(layout::DeckKind::Macros) => {
                self.set_macro_slot(if end { usize::MAX } else { 0 });
            }
            _ => return,
        }
        self.follow_deck();
    }

    pub(crate) fn normalize_focus(&mut self) {
        self.editor.workspace.repair_focus(self.playback.document());
        self.set_control_cursor(self.control_cursor());
    }
    /// Reset `pattern_pitch_scroll` and align keyboard octave onto a multi-zone Kit's pad span
    /// whenever the session's active `selected_node` switches to a different node (SPOT).
    pub(crate) fn sync_pattern_pitch_for_switched_node(
        &mut self,
        prev_node: Option<Id>,
        scope: EditScope,
    ) {
        if self.selected_node() != prev_node {
            self.editor.workspace.reset_pitch_viewport();
        }
        if let Some(id) = self.selected_node() {
            self.sync_kit_octave_for_node(id, scope, true);
        }
    }
    pub(crate) fn select_node(&mut self, id: Id) -> Result<()> {
        ensure!(self.node(id).is_some(), "Node missing");
        let prev_node = self.selected_node();
        self.suspend_follow();
        self.push_back();
        self.choose_node(Some(id));
        self.show_workspace(Workspace::Pattern);
        self.editor.workspace.begin_definition();
        self.editor.workspace.clear_material_query();
        self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        Ok(())
    }
    pub(crate) fn select_placement(&mut self, id: Id) -> Result<()> {
        let block = self.block(id).context("Placement missing")?;
        self.push_back();
        self.set_placement_context(id)?;
        self.set_score_inline(crate::layout::ScoreInlineFocus::Placement(id));
        self.focus_score_material(block.lane, self.arrange_ui().step)
    }

    pub(crate) fn open_score_material(&mut self, lane: Id, step: u32) -> Result<()> {
        let origin = self.navigation();
        self.focus_score_material(lane, step)?;
        self.editor.workspace.push_navigation(origin);
        Ok(())
    }

    fn focus_score_material(&mut self, lane: Id, step: u32) -> Result<()> {
        let Some((at, output, cursor)) =
            crate::workspace::Workspace::score_material_at(self.project(), lane, step)
        else {
            self.show_workspace(Workspace::Arrange);
            return Ok(());
        };
        self.focus_material_occurrence(at, output, cursor)
    }

    pub(crate) fn set_placement_context(&mut self, id: Id) -> Result<()> {
        let block = self.block(id).context("Placement missing")?;
        let prev_node = self.selected_node();
        self.suspend_follow();
        self.focus_score_block(id, block.start_step().max(0) as u32)?;
        if block.as_play().is_some() {
            self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Placement(id));
        }
        Ok(())
    }
    pub fn open_rack(&mut self, rack: RackRef) -> Result<()> {
        let rack_obj = self.rack_ref(rack).context("Rack missing")?;
        let name = rack_obj.name.clone();
        let is_voice = rack_obj.role().is_voice();
        let role_label = rack_obj.role().label();
        let prev = match self.detail() {
            Detail::Rack(cur) => Some(cur),
            _ => Some(self.selected_rack()),
        };
        let switched = prev != Some(rack);
        self.push_back();
        self.set_selected_rack(rack);
        self.show_detail(Detail::Rack(rack));
        self.set_rack_chain_focus(rack, RackChainFocus::Overview);
        if switched {
            self.set_control_cursor(0);
        }
        self.set_status(if is_voice {
            format!("Rack '{name}'")
        } else {
            format!("{role_label} Rack '{name}'")
        });
        Ok(())
    }
    pub fn open_effect(&mut self, device: Id) -> Result<()> {
        let (owner, eff) = self.effect(device).context("Effect missing")?;
        let name = eff.name.clone();
        self.push_back();
        self.set_selected_rack(owner);
        self.show_detail(Detail::Effect(device));
        self.set_control_cursor(0);
        self.set_status(format!("Effect '{name}'"));
        Ok(())
    }
    pub(in crate::controller) fn open_lane_in_score(&mut self, lane: Id) -> Result<Outcome> {
        self.lane(lane).context("Lane missing")?;
        self.push_back();
        self.select_lane(Some(lane));
        self.go_to_deck(self.workspace_deck(Workspace::Arrange))?;
        self.select_at_cursor();
        Ok(Outcome::default())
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
        let prev_node = self.selected_node();
        self.suspend_follow();
        self.push_back();
        self.select_lane(Some(id));
        self.set_selected_rack(RackRef::Rack(rack_id));
        if let Some(node) = first_node {
            self.choose_node(Some(node));
            self.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        }
        self.editor
            .workspace
            .repair_score_event(self.playback.document());
        self.set_score_inline(crate::layout::ScoreInlineFocus::Lane(id));
        self.show_detail(Detail::Rack(RackRef::Rack(rack_id)));
        self.set_control_cursor(0);
        self.set_status(format!("Lane '{lane_name}' · Sound Rack '{rack_name}'"));
        Ok(())
    }
    pub fn open_placement(&mut self, id: Id) -> Result<()> {
        self.select_placement(id)
    }

    // ── Public Deck, Focus, Mode & Overlay View Helpers ──

    pub fn set_rack_tab(&mut self, tab: RackTab) {
        self.editor
            .workspace
            .show_rack_tab(self.playback.project(), tab);
        self.reset_midi_pickup();
        self.set_status(format!("Rack tab: {}", tab.label()));
    }

    pub fn set_rack_panel_slot(&mut self, slot: usize) {
        if let Some(rack) = self
            .detail_voice_rack_id()
            .or_else(|| self.selected_voice_rack_id())
        {
            self.editor
                .workspace
                .select_panel_slot(self.playback.project(), rack, slot);
        }
        self.reset_midi_pickup();
    }

    /// Entity focused in the Graph deck, dispatching Signal Graph vs Composition Graph cleanly.
    pub(crate) fn focused_graph_entity(&self) -> Option<crate::view::GraphTarget> {
        match self.lenses().graph().mode() {
            GraphMode::Signal => self.selected_graph_target(),
            GraphMode::Composition => self.selected_composition_target().map(Into::into),
        }
    }

    pub fn graph_mode(&self) -> GraphMode {
        self.lenses().graph().mode()
    }

    pub fn graph_position(&self) -> (usize, usize) {
        self.lenses().graph().current().position()
    }

    pub fn set_graph_mode(&mut self, mode: GraphMode) {
        self.editor.workspace.change_graph_mode(mode);
        self.set_status(match mode {
            GraphMode::Signal => "Signal Graph · sound routing",
            GraphMode::Composition => "Composition Graph · material relationships",
        });
    }

    pub fn open_devices_tab(&mut self, tab: DevicesTab) {
        self.open_devices_deck(tab);
        self.normalize_focus();
    }

    pub fn open_settings_view(&mut self) {
        self.open_settings_overlay();
    }

    pub fn open_help_view(&mut self, tab: Option<HelpTab>, scroll: usize) {
        let entries = self.studio_shortcuts().help_entries();
        let scroll = self.editor.overlays.prepare_help(entries, tab, scroll);
        self.open_card_overlay(OverlayCard::Help, scroll);
    }

    pub fn open_song_properties_view(&mut self, row: SongPropRow, edit_title: bool) {
        self.open_song_properties(row, edit_title);
    }

    pub fn open_preset_browser_view(&mut self) -> Result<Outcome> {
        self.apply(StudioCommand::BrowsePresets(self.active_voice_rack_id()))
    }

    pub fn open_groove_browser_view(&mut self, device: Id) -> Result<Outcome> {
        self.apply(StudioCommand::BrowseFilterGrooves(Some(device)))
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
            self.editor.workspace.set_bloom_active(false);
            Ok(Outcome::default())
        }
    }

    pub fn set_mixer_slot(&mut self, slot: MixerSlot) {
        self.editor
            .workspace
            .select_mixer_slot(self.playback.project(), slot);
    }

    pub fn set_macro_slot(&mut self, slot: usize) {
        self.editor
            .workspace
            .focus_macro(self.playback.project(), slot, None);
        self.set_status(self.macro_slot_status(self.macro_ui().slot()));
    }

    pub fn set_arrange_cursor(&mut self, lane: Option<Id>, step: u32) {
        self.suspend_follow();
        self.move_score_cursor(lane, step);
    }
    pub(crate) fn move_score_cursor(&mut self, lane: Option<Id>, step: u32) {
        let previous = self.selected_node();
        self.editor
            .workspace
            .set_score_cursor(self.playback.project(), lane, step);
        self.finish_score_selection(previous);
    }
    pub(crate) fn move_selection(&mut self, delta: isize) {
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Bank) => {
                let ids: Vec<_> = self.visible_nodes().iter().map(|n| n.id).collect();
                if let Some(id) = self.editor.workspace.step_bank_material(&ids, delta) {
                    self.select_library_node(Some(id));
                    self.follow_deck();
                }
                return;
            }
            Some(kind) if kind.is_object() => {
                self.set_control_cursor(self.control_cursor().saturating_add_signed(delta));
                return;
            }
            Some(layout::DeckKind::Arrange) => {
                self.suspend_follow();
                let groups = self.arrange_visible_groups();
                if !groups.is_empty() {
                    let cur = self
                        .selected_lane()
                        .and_then(|sel| groups.iter().position(|g| g.lane_ids.contains(&sel)))
                        .unwrap_or(0) as isize;
                    let next = (cur + delta).clamp(0, groups.len() as isize - 1) as usize;
                    self.select_lane(Some(groups[next].primary_lane_id));
                }
                self.select_at_cursor();
            }
            Some(layout::DeckKind::Pattern) => {
                self.set_cursor(self.cursor().saturating_add_signed(delta));
            }
            Some(layout::DeckKind::Mixer) => {
                let ids = self.all_racks();
                if !ids.is_empty() {
                    let at = ids
                        .iter()
                        .position(|&r| r == self.selected_rack())
                        .unwrap_or(0);
                    let index = at.saturating_add_signed(delta).min(ids.len() - 1);
                    self.editor
                        .workspace
                        .select_mixer_strip(self.playback.project(), ids[index]);
                }
            }
            _ => return,
        }
        self.follow_deck();
    }
    /// Select what plays under the Arrange cursor on the selected lane. Anything that
    /// moves the cursor calls this, so the selection is always the block the cursor is on.
    pub fn select_at_cursor(&mut self) {
        let prev_node = self.selected_node();
        self.editor
            .workspace
            .select_at_cursor(self.playback.project());
        self.finish_score_selection(prev_node);
    }

    pub(crate) fn finish_score_selection(&mut self, prev_node: Option<Id>) {
        if self.selected_node() != prev_node {
            self.sync_pattern_pitch_for_switched_node(prev_node, self.scope());
        }
        self.editor
            .workspace
            .repair_score_event(self.playback.document());
        if !self.session().follow().active() {
            self.sync_arrange_viewport();
        }
        self.follow_deck();
    }
    pub(crate) fn back(&mut self) -> Result<Outcome> {
        if self.is_any_auditioning() {
            return self.apply(Action::StopAudition);
        }
        if self.editor.workspace.dismiss_patchbay_cable() {
            self.set_status("Patchbay · cable deselected");
            return Ok(Outcome::default());
        }
        if self.layout().zoomed() {
            self.set_zoomed(false);
            return Ok(Outcome::default());
        }
        if let Some(navigation) = self.editor.workspace.pop_navigation() {
            self.clear_status();
            self.restore_navigation(navigation);
        } else {
            self.set_status("At the start of the trail");
        }
        Ok(Outcome::default())
    }

    pub(crate) fn open_current(&mut self) -> Result<Outcome> {
        if self.bank_focused() {
            self.select_node(self.selected_node().context("Create a node first")?)?;
            return Ok(Outcome::default());
        }
        if self.deck_focused() {
            let Some(control) = self
                .control_descriptors()
                .get(self.control_cursor())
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
                    self.editor.workspace.focus_macro(
                        self.playback.project(),
                        usize::from(index),
                        None,
                    );
                    self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros))?;
                }
                ControlTarget::MacroBinding { index, binding } => {
                    self.push_back();
                    self.editor.workspace.focus_macro(
                        self.playback.project(),
                        usize::from(index),
                        Some(binding),
                    );
                    self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros))?;
                }
                ControlTarget::Rack(rack_ref) => self.open_rack(rack_ref)?,
                ControlTarget::Effect(id) => self.open_effect(id)?,
                ControlTarget::EffectRack(id) => {
                    return self.open_move_effect_rack_picker(id);
                }
                ControlTarget::Lane(id) => self.open_lane(id)?,
                ControlTarget::Placement(id) => {
                    return self.apply(Action::OpenLocalScope {
                        placement: Some(id),
                    })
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
                ControlTarget::Duck { id, field: None } => {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
                ControlTarget::Duck {
                    id,
                    field: Some(field),
                } => {
                    return self.begin_duck_value_input(id, field);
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
                    return self.apply(StudioCommand::BrowseFilterGrooves(Some(device)));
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
                if let Some(id) = self.selected_placement() {
                    self.select_placement(id)?;
                    if let Some(reach) = self.block(id).and_then(|b| self.block_reach(b.home)) {
                        self.set_status(reach);
                    }
                } else if let Some(lane) = self.selected_lane() {
                    return self.open_place_existing_on_lane_picker(lane, self.arrange_ui().step);
                } else {
                    return self.quick_add_lane();
                }
                Ok(Outcome::default())
            }
            Some(layout::DeckKind::Pattern) => {
                if self.scope() == EditScope::Definition {
                    if let Some(node) = self.selected_node_object() {
                        if matches!(node.body, NodeBody::Apply { .. }) {
                            let sources = node.body.sources();
                            if !sources.is_empty() {
                                let idx = self.source_cursor().min(sources.len() - 1);
                                self.set_source_cursor(idx);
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
                self.apply(AuditionRequest::CurrentNote)
            }
            Some(layout::DeckKind::Mixer) => {
                self.clamp_mixer_slot();
                match self.mixer_ui().slot() {
                    MixerSlot::Insert(idx) => {
                        if let Some(dev_id) = self.mixer_focused_insert(idx) {
                            self.open_effect(dev_id)?;
                        }
                        Ok(Outcome::default())
                    }
                    MixerSlot::Output => {
                        if let RackRef::Rack(rid) = self.selected_rack() {
                            self.open_graph_route_rack_picker(rid)
                        } else {
                            Ok(Outcome::default())
                        }
                    }
                    MixerSlot::Fader => self.begin_param_value_input(
                        ParamRef::Out {
                            rack: self.selected_rack(),
                            param: OutParam::Gain,
                        },
                        String::new(),
                    ),
                    MixerSlot::Pan => self.begin_param_value_input(
                        ParamRef::Out {
                            rack: self.selected_rack(),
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
                            self.begin_duck_value_input(duck_id, DuckField::Depth)
                        } else {
                            Ok(Outcome::default())
                        }
                    }
                }
            }
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn active_track_rack(&self) -> Option<RackRef> {
        self.editor
            .workspace
            .track_rack(self.project(), || self.focused_graph_entity())
    }

    pub(crate) fn rack_for_navigation(&self) -> Result<RackRef> {
        let target = match self.focused_material_context() {
            Some(context) => context.destination()?.map(RackRef::Rack),
            None => self.active_track_rack(),
        };
        Ok(target.unwrap_or_else(|| self.selected_rack()))
    }

    pub(crate) fn node_rack_id(&self, node: Id, scope: EditScope) -> Option<Id> {
        let material = self
            .pattern_canvas_focused()
            .then(|| self.lenses().material_state())
            .filter(|_| self.selected_node() == Some(node));
        self.editor
            .workspace
            .material_context_for(self.project(), Some(node), scope, material)
            .destination()
            .ok()
            .flatten()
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
        let project = self.project();
        if !matches!(project.node_type(node_id), Ok(NodeType::Notes)) {
            return;
        }
        let Some(rack_id) = self.node_rack_id(node_id, scope) else {
            return;
        };
        let Some(layout) = kit_zone_layout(project, rack_id) else {
            return;
        };
        let placement = match scope {
            EditScope::Placement(pid) => self.placement(pid).map(|(_, pl)| pl),
            EditScope::Definition => None,
        };
        if require_empty && !node_notes_empty(project, node_id, placement.as_ref()) {
            return;
        }
        self.editor.input.align_kit_octave(layout, require_empty);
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

/// Only force the octave when the entire phrase is known to be empty.
/// A chance-based phrase or a derived cycle beyond the editor's bounded
/// preview can be silent at the cursor and still contain a later hit.
fn node_notes_empty(project: &Project, node_id: Id, placement: Option<&Placement>) -> bool {
    if placement.is_some_and(|pl| pl.exceptions.iter().any(|e| !e.events.is_empty())) {
        return false;
    }
    if let Some(NodeBody::Notes { events, .. }) = project.node(node_id).map(|node| &node.body) {
        return events.is_empty();
    }
    let Some(period) = project
        .strictly_periodic_period(node_id)
        .filter(|&n| n <= material::MAX_LITERAL_STEPS as u64)
    else {
        return false;
    };
    let mut events = Vec::new();
    (0..period).all(|step| {
        cadence_core::evaluate::evaluate_notes_into(project, node_id, step as i64, &mut events)
            .is_ok()
            && events.is_empty()
    })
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

        assert_eq!(kit_zone_layout(&project, synth_id), None);
        assert!(kit_zone_labels(&project, synth_id).is_empty());

        let layout = kit_zone_layout(&project, kit_id).unwrap();
        let (oct, center) = (layout.default_octave, layout.center_midi);
        assert_eq!(oct, 2, "C2 (MIDI 36) must map to keyboard octave 2");
        assert_eq!(center, 41, "midpoint of 36..=46 must be F2 (41)");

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
        app.set_selected_rack(RackRef::Rack(kit_id));
        assert_eq!(app.note_octave(), 4);

        // Selecting an empty Kit node immediately snaps keyboard octave to 2 (C2 Kick).
        app.apply(Action::SelectNode {
            node: empty_node_id,
        })
        .unwrap();
        assert_eq!(app.note_octave(), 2);

        // Painting a note at MIDI 36 writes C2 Kick immediately in modeless Studio mode.
        app.apply_pointer_op(crate::pointer::DragOp::PaintPatternNote {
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
        app.editor.input.shift_octave(4 - app.note_octave());
        app.apply(Action::SelectNode {
            node: nonempty_node_id,
        })
        .unwrap();
        assert_eq!(app.note_octave(), 4);
        app.sync_kit_octave_for_node(nonempty_node_id, EditScope::Definition, false);
        assert_eq!(app.note_octave(), 2);

        // On TR-808 (36..=51), octave 3 (48..=59) overlaps the kit range and is preserved.
        app.set_selected_rack(RackRef::Rack(wide_kit_id));
        app.apply(Action::SelectNode { node: wide_node_id })
            .unwrap();
        app.editor.input.shift_octave(3 - app.note_octave());
        app.sync_kit_octave_for_node(wide_node_id, EditScope::Definition, false);
        assert_eq!(app.note_octave(), 3);
    }

    #[test]
    fn late_derived_kit_hits_keep_the_current_octave() {
        let mut project = Project::empty();
        project.racks.push(Rack::voice(
            1,
            "Kit",
            make_kit_rack("Kit", &[(36, "Kick"), (38, "Snare")]),
        ));
        let mut lane = Lane::new(2, "Drums", 1);
        for (id, events) in [(3, vec![NoteEvent::midi(95, 38)]), (5, vec![])] {
            project.nodes.push(Node::named(
                id,
                format!("Notes {id}"),
                NodeBody::Notes {
                    length_steps: 96,
                    events,
                },
            ));
            project.nodes.push(Node::named(
                id + 1,
                format!("Derived {id}"),
                NodeBody::Apply {
                    op: TransformOp::Velocity { scale: 0.9 },
                    bypassed: false,
                    main: id,
                    side: Vec::new(),
                },
            ));
            lane.launch.push(Launchable::new(id + 1));
        }
        for (id, op) in [
            (
                7,
                TransformOp::Chance {
                    probability: 0.3,
                    seed: 5,
                },
            ),
            (8, TransformOp::TimeScale { num: 1, den: 16 }),
        ] {
            project.nodes.push(Node::named(
                id,
                format!("Uncertain {id}"),
                NodeBody::Apply {
                    op,
                    main: 3,
                    bypassed: false,
                    side: Vec::new(),
                },
            ));
            lane.launch.push(Launchable::new(id));
        }
        project.lanes.push(lane);
        let mut app = App::new_in_memory(project, "kit-clock.json".into()).unwrap();
        app.editor.input.shift_octave(4 - app.note_octave());
        for node in [4, 7, 8] {
            app.apply(Action::SelectNode { node }).unwrap();
            assert_eq!(app.note_octave(), 4);
        }
        app.apply(Action::SelectNode { node: 6 }).unwrap();
        assert_eq!(app.note_octave(), 2);
    }

    #[test]
    fn composition_graph_focus_drives_active_track_rack_and_workflow_context() {
        let mut app = App::new_in_memory(Project::demo(), "comp-graph-focus.json".into()).unwrap();
        app.press_keys(["g", "e", "2", "v", "e"]).unwrap();
        assert_eq!(app.lenses().graph().mode(), GraphMode::Composition);

        let target_rack = app.project().voice_racks().nth(1).unwrap().id;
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
        let lane0 = &app.project().lanes[0];
        let lane0_rack = lane0.rack;
        let pl0_id = lane0.placements[0].id;
        let other_rack = app
            .project()
            .voice_racks()
            .find(|r| r.id != lane0_rack)
            .expect("second demo voice rack")
            .id;

        app.set_selected_rack(RackRef::Rack(other_rack));
        app.apply(AuditionRequest::Placement(pl0_id)).unwrap();
        let aud = app.live().audition.expect("audition started");
        assert_eq!(
            aud.rack, lane0_rack,
            "placement_audition must audition on placement's lane.rack, not selected_rack"
        );
    }
}
