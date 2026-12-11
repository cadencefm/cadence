//! Modeless left-hand workspace key dispatch driven by the declarative [`crate::commands`] table.
//!
//! Single-key left-hand studio verbs (`W`, `S`, `E`, `0`, `R`, `A`, `D`, `F`, `X`, `Q`, `V`, `C`)
//! resolve hover-first against [`crate::pointer::HoveredContext`] before falling back to the
//! focused deck's active selection.
use super::*;
use crate::commands::{self as keymap, NormalScope, NormalVerb};
use crate::pointer::HoveredEntity;

impl App {
    /// Classify the currently focused workspace deck context into one canonical [`NormalScope`].
    pub(crate) fn normal_scope(&self) -> NormalScope {
        if self.take_focused() {
            return NormalScope::Take;
        }
        if self.graph_focused() {
            return match self.view_state.graph_mode {
                GraphMode::Signal => NormalScope::GraphSignal,
                GraphMode::Composition => NormalScope::GraphComposition,
            };
        }
        if self.devices_focused() {
            return match self.devices.tab {
                DevicesTab::Audio => NormalScope::DevicesAudio,
                DevicesTab::Midi => NormalScope::DevicesMidi,
            };
        }
        if self.macros_focused() {
            return NormalScope::Macros;
        }
        if self.bank_focused() {
            return NormalScope::Bank;
        }
        if self.sample_deck_focused() {
            return NormalScope::Sample;
        }
        if self.deck_focused() {
            return match self.detail {
                Detail::Placement(_) => NormalScope::DetailPlacement,
                Detail::Section(_) => NormalScope::DetailSection,
                Detail::Lane(_) => NormalScope::DetailLane,
                Detail::Effect(_) if self.is_filter_effect_detail() => {
                    NormalScope::DetailFilterEffect
                }
                Detail::Effect(_) => NormalScope::DetailEffect,
                Detail::Rack(rack) => {
                    let is_voice =
                        matches!(rack, RackRef::Rack(id) if self.voice_patch(id).is_some());
                    if is_voice {
                        match self.rack_ui.tab {
                            RackTab::Panel => NormalScope::DetailRackPanel,
                            RackTab::Patchbay => NormalScope::DetailRackPatchbay,
                            RackTab::Zones => NormalScope::DetailRackZones,
                        }
                    } else {
                        NormalScope::DetailRackBus
                    }
                }
                Detail::None => NormalScope::Global,
            };
        }
        if self.arrange_canvas_focused() {
            return if self.arrange_ui.view == ArrangeView::Placements {
                NormalScope::ArrangePlacements
            } else {
                NormalScope::ArrangeEvaluated
            };
        }
        if self.mixer_canvas_focused() {
            return NormalScope::Mixer;
        }
        if self.pattern_canvas_focused() {
            if self.value_canvas() {
                return NormalScope::PatternValues;
            }
            if self.can_edit_current_node_notes() {
                return NormalScope::PatternNotes;
            }
            if self.scope == EditScope::Definition {
                if let Some(node) = self.selected_node_object() {
                    return match &node.body {
                        NodeBody::Rhythm { .. } => NormalScope::PatternRhythm,
                        body if !body.sources().is_empty() => NormalScope::PatternDerived,
                        _ => NormalScope::PatternGenerator,
                    };
                }
            }
            return NormalScope::PatternGenerator;
        }
        NormalScope::Global
    }

    /// Focus the hovered tile (without overriding the deck's cursor/selection).
    pub(crate) fn focus_hovered_spot_for_action(&mut self) {
        let Some(hov) = self.view_state.hovered else {
            return;
        };
        let target_tile = hov.tile.or_else(|| {
            let kind = hov.deck?;
            self.layout
                .focusable()
                .into_iter()
                .find(|&id| self.layout.deck(id).is_some_and(|d| d.kind == kind))
        });
        if let Some(tile_id) = target_tile {
            self.focus_tile_if_focusable(tile_id);
        }
    }

    /// Non-destructively focus the hovered pane and select the hovered entity before executing
    /// a hover-first left-hand verb (preserving any active multi-selection on Pattern or Arrange).
    pub(crate) fn sync_hovered_selection_for_action(&mut self) {
        self.focus_hovered_spot_for_action();
        let Some(hov) = self.view_state.hovered else {
            return;
        };
        let Some(entity) = hov.entity else {
            return;
        };
        match entity {
            HoveredEntity::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                if !self.has_arrange_multi_selection() {
                    self.set_arrange_cursor(Some(lane_id), start_step);
                    if self.block(placement_id).is_some() {
                        self.selected_placement = Some(placement_id);
                    }
                }
            }
            HoveredEntity::ArrangeLane { lane_id } => {
                if !self.has_arrange_multi_selection() {
                    self.set_arrange_cursor(Some(lane_id), self.arrange_ui.step);
                }
            }
            HoveredEntity::ArrangeSection { instance_id } => {
                if !self.has_arrange_multi_selection() {
                    if let Some(start) = self
                        .doc
                        .project()
                        .instance(instance_id)
                        .map(|inst| inst.start_step)
                    {
                        self.set_arrange_cursor(None, start);
                    }
                }
            }
            HoveredEntity::ArrangeStep { step } => {
                if !self.has_arrange_multi_selection() {
                    self.set_arrange_cursor(None, step);
                }
            }
            HoveredEntity::PatternNote {
                node_id,
                step,
                voice,
                ..
            } => {
                if self.selected_node == Some(node_id) && !self.has_pattern_multi_selection() {
                    self.cursor = step.min(self.current_length().saturating_sub(1));
                    self.note_voice = voice;
                    self.clamp_note_voice();
                }
            }
            HoveredEntity::PatternStep { node_id, step } => {
                if self.selected_node == Some(node_id) && !self.has_pattern_multi_selection() {
                    self.cursor = step.min(self.current_length().saturating_sub(1));
                    self.clamp_note_voice();
                }
            }
            HoveredEntity::PatternSource { node_id } => {
                if let Some(pos) = self
                    .selected_node_object()
                    .map(|n| n.body.sources())
                    .and_then(|s| s.into_iter().position(|id| id == node_id))
                {
                    self.source_cursor = pos;
                }
            }
            HoveredEntity::RackModule {
                rack_id,
                panel_slot,
                patchbay_pos,
                ..
            } => {
                if self.detail == Detail::Rack(RackRef::Rack(rack_id)) {
                    if let Some(slot) = panel_slot {
                        self.set_rack_panel_slot(slot);
                    } else if let Some((col, row)) = patchbay_pos {
                        self.rack_ui.patchbay_col = col;
                        self.rack_ui.patchbay_row = row;
                        self.rack_ui.patchbay_cable_id = None;
                    }
                }
            }
            HoveredEntity::RackZone {
                rack_id, zone_idx, ..
            } => {
                if self.detail == Detail::Rack(RackRef::Rack(rack_id)) {
                    self.rack_ui.zone_cursor = zone_idx;
                }
            }
            HoveredEntity::RackCable {
                rack_id, cable_id, ..
            } => {
                if self.detail == Detail::Rack(RackRef::Rack(rack_id)) {
                    self.rack_ui.patchbay_cable_id = Some(cable_id);
                }
            }
            HoveredEntity::ControlRow { row, .. } => {
                self.select_control(row);
            }
            HoveredEntity::Effect { device_id, .. } => {
                if let Some(pos) = self
                    .control_descriptors()
                    .iter()
                    .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == device_id))
                {
                    self.control_cursor = pos;
                }
            }
            HoveredEntity::MixerRack { rack, slot } => {
                if self.all_racks().contains(&rack) {
                    self.set_selected_rack(rack);
                    if let Some(s) = slot {
                        self.set_mixer_slot(s);
                    } else {
                        self.clamp_mixer_slot();
                    }
                }
            }
            HoveredEntity::SampleSlice {
                rack_id,
                zone_id,
                module_id,
                slice_index,
            } => {
                if let Some(frame) = self
                    .sampler_module_at(rack_id, zone_id, module_id)
                    .and_then(|smp| smp.slices.get(slice_index).map(|s| s.frame))
                {
                    self.sample_ui.cursor_frame = frame;
                }
            }
            HoveredEntity::SampleWave { frame, .. } => {
                self.sample_ui.cursor_frame = frame;
            }
            HoveredEntity::BankSection { index } => {
                if let Some(section_id) = self.effective_bank_sections().get(index).copied() {
                    self.open_section_detail(section_id, false);
                }
            }
            HoveredEntity::BankSlot { lane_idx, slot_idx } => {
                self.view_state.bank_material_active = false;
                self.view_state.bank_lane_idx = lane_idx;
                self.view_state.bank_launch_idx = slot_idx;
                self.sync_bank_part_selection();
            }
            HoveredEntity::BankMaterial { index } => {
                self.view_state.bank_material_active = true;
                if let Some(id) = self.visible_nodes().get(index).map(|n| n.id) {
                    self.select_library_node(Some(id));
                }
            }
            HoveredEntity::BankPane(pane) => {
                self.view_state.bank_material_active = pane == crate::pointer::BankPane::Material;
            }
            HoveredEntity::MacroSlot { index, binding } => {
                self.view_state.macro_cursor =
                    usize::from(index).min(cadence_core::macros::MAX_PROJECT_MACROS - 1);
                self.view_state.macro_binding_cursor = binding;
            }
            HoveredEntity::GraphSignalNode { col, row }
            | HoveredEntity::GraphCompNode { col, row } => {
                let (c, r) = self.graph_cursor();
                *c = col;
                *r = row;
            }
            HoveredEntity::GraphSignalCable { index } => {
                self.select_signal_graph_cable(index);
            }
            HoveredEntity::TakeBar { bar_index } => {
                let max_bar = self
                    .current_take()
                    .map_or(0, |t| t.bars().saturating_sub(1) as usize);
                self.takes.cursor_bar = bar_index.min(max_bar);
                self.sync_take_visual_marks();
            }
            HoveredEntity::SampleToolbar { field_idx } => {
                if let Some(&field) = crate::state::SampleToolbarField::ALL.get(field_idx) {
                    self.sample_ui.toolbar_field = field;
                }
            }
            HoveredEntity::DevicesRow { row } => match self.devices.tab {
                DevicesTab::Audio => {
                    let total = crate::AudioDeckRow::ALL.len();
                    self.devices.cursor = row.min(total.saturating_sub(1));
                }
                DevicesTab::Midi => {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                    self.midi.cursor = row.min(total.saturating_sub(1));
                }
            },
            HoveredEntity::OrbitPhase { .. } => {}
        }
    }

    pub(super) fn handle_normal_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        self.input.count = None;
        let repeat = key.kind == KeyEventKind::Repeat;

        if self.midi.learn.is_some()
            && !repeat
            && matches!(
                key.code,
                KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Backspace
            )
        {
            return Ok(self.unlearn_midi_target(None));
        }

        if key.modifiers.contains(KeyModifiers::SHIFT) && key.code == KeyCode::Char(' ') {
            if repeat {
                return Ok(Outcome::default());
            }
            self.suspend_follow_for_key(key);
            let res = self.play_from_hovered_or_selected_target();
            self.normalize_focus();
            return res;
        }

        let scope = self.normal_scope();
        self.suspend_follow_for_key(key);
        if let Some(binding) = keymap::resolve_normal_binding(scope, key.code) {
            if repeat && !binding.repeatable {
                return Ok(Outcome::default());
            }
            if let Some(result) = self.execute_normal_verb(binding.verb, repeat, key.modifiers) {
                return result;
            }
        }

        self.normalize_focus();
        Ok(Outcome::default())
    }

    fn execute_normal_verb(
        &mut self,
        verb: NormalVerb,
        repeat: bool,
        modifiers: KeyModifiers,
    ) -> Option<Result<Outcome>> {
        match verb {
            // ── Command Palette, Help & Filter ──
            NormalVerb::OpenPalette => {
                self.open_palette(String::new());
                None
            }
            NormalVerb::OpenHelp => {
                self.open_help_overlay();
                None
            }
            NormalVerb::OpenSearch => {
                let origin = Some(self.navigation());
                self.view_state.bank_material_active = true;
                self.show_deck(layout::Deck::song(layout::DeckKind::Bank));
                self.open_sheet_overlay(crate::state::ActiveOverlay::Search {
                    query: String::new(),
                    origin,
                });
                None
            }

            // ── Direct Deck Row (`1..5`) & Split Pane Cycle (`Tab` / `Shift+Tab`) ──
            NormalVerb::FocusArrange => {
                self.show_workspace(Workspace::Arrange);
                None
            }
            NormalVerb::FocusPattern => {
                if self.selected_node.is_none() {
                    if let Some(first) = self.doc.project().nodes.first().map(|n| n.id) {
                        self.selected_node = Some(first);
                    }
                }
                if let Some(id) = self.selected_node {
                    self.sync_kit_octave_for_node(id, self.scope, true);
                }
                self.show_workspace(Workspace::Pattern);
                None
            }
            NormalVerb::FocusRack => {
                if let Some(rack) = self
                    .detail_rack()
                    .or_else(|| {
                        self.rack_ref(self.selected_rack)
                            .map(|_| self.selected_rack)
                    })
                    .or_else(|| {
                        self.doc
                            .project()
                            .racks
                            .first()
                            .map(|r| RackRef::Rack(r.id))
                    })
                {
                    Some(self.open_rack(rack).map(|()| Outcome::default()))
                } else {
                    Some(self.begin_workflow(WorkflowKind::Rack))
                }
            }
            NormalVerb::FocusMixer => Some(self.focus_docked_deck(layout::DeckKind::Mixer)),
            NormalVerb::FocusSample => {
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Sample));
                None
            }
            NormalVerb::CycleFocusNext => {
                self.cycle_focus();
                None
            }
            NormalVerb::CycleFocusPrev => {
                self.cycle_decks(false);
                None
            }

            // ── Cursor Pie Radials (`Q`, `G`, `T`, `Z`, `V`) ──
            NormalVerb::OpenTargetPie => Some(self.open_radial_from_focus()),
            NormalVerb::OpenGoPie => {
                self.open_leader_radial(crate::RadialLeader::Go);
                None
            }
            NormalVerb::OpenTransportPie => {
                self.open_leader_radial(crate::RadialLeader::Transport);
                None
            }
            NormalVerb::OpenLayoutPie => {
                self.open_leader_radial(crate::RadialLeader::Window);
                None
            }
            NormalVerb::OpenLensPie => {
                self.open_leader_radial(crate::RadialLeader::Lens);
                None
            }

            // ── Transport ──
            NormalVerb::TogglePlay => Some(self.toggle_play_or_stop_preview()),
            NormalVerb::PlayFromTarget => Some(self.play_from_hovered_or_selected_target()),
            NormalVerb::ToggleSongLoop => Some(self.toggle_song_loop()),

            // ── Hover-First Left-Hand Studio Verbs ──
            NormalVerb::MuteOrBypass => self.execute_hover_mute_or_bypass(repeat),
            NormalVerb::SoloTarget => self.execute_hover_solo(),
            NormalVerb::ExactValueEntry => self.execute_hover_exact_value(),
            NormalVerb::ResetDefault => self.execute_hover_reset_default(),
            NormalVerb::RenameOrProperties => self.execute_hover_rename_or_properties(),
            NormalVerb::AuditionTarget => self.execute_hover_audition(),
            NormalVerb::DuplicateOrDerive => self.execute_hover_duplicate_or_derive(false),
            NormalVerb::DeriveTransform => self.execute_hover_duplicate_or_derive(true),
            NormalVerb::FitFrameZoom => {
                self.execute_hover_fit_frame_zoom();
                None
            }
            NormalVerb::DeleteOrClear => {
                self.sync_hovered_selection_for_action();
                let scope = self.normal_scope();
                self.execute_delete_or_unlink(scope)
            }
            NormalVerb::DeleteContainer => self.execute_hover_delete_container(),
            NormalVerb::ComposeOrCreate => self.execute_hover_compose_or_create(),
            NormalVerb::ActivateOrOpen => self.execute_hover_activate_or_open(modifiers),
            NormalVerb::GoBack => {
                if self.pattern_canvas_focused() && self.has_pattern_multi_selection() {
                    return Some(self.delete_pattern_multi_selection());
                }
                if self.arrange_canvas_focused() && self.has_arrange_multi_selection() {
                    return Some(self.delete_arrange_multi_selection());
                }
                let has_pending_live = self
                    .live
                    .pending
                    .iter()
                    .any(|p| !matches!(p.change, cadence_core::live::Change::Song { .. }));
                if has_pending_live {
                    return Some(self.cancel_pending(false));
                }
                Some(self.back())
            }
        }
    }

    fn play_from_hovered_or_selected_target(&mut self) -> Result<Outcome> {
        let hovered_entity = self.view_state.hovered.and_then(|h| h.entity);
        self.sync_hovered_selection_for_action();
        let target_step: u32 = match hovered_entity {
            Some(HoveredEntity::ArrangeStep { step }) => step,
            Some(HoveredEntity::ArrangePlacement { start_step, .. }) => start_step,
            Some(HoveredEntity::ArrangeSection { instance_id }) => self
                .doc
                .project()
                .instance(instance_id)
                .map_or(self.arrange_ui.step, |i| i.start_step),
            Some(HoveredEntity::TakeBar { bar_index }) => {
                self.doc.project().bar_map().bar_start(bar_index) as u32
            }
            _ => match self.detail {
                Detail::Section(id) if self.deck_focused() => self
                    .resolve_placed_section_for_id(id)
                    .map_or(self.arrange_ui.step, |p| p.start_step),
                Detail::Placement(id) if self.deck_focused() => self
                    .block(id)
                    .map_or(self.arrange_ui.step, |b| b.start_step().max(0) as u32),
                _ if self.take_focused() => {
                    self.doc
                        .project()
                        .bar_map()
                        .bar_start(self.takes.cursor_bar) as u32
                }
                _ => self.arrange_ui.step,
            },
        };
        let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
        let step = target_step.min(max_step);
        self.set_arrange_cursor(None, step);
        self.apply(Action::CueSong {
            step: step as usize,
            play: true,
        })
    }

    fn hovered_explicit_lane(&self, hovered_entity: Option<HoveredEntity>) -> Option<Id> {
        let lane_id = match hovered_entity {
            Some(
                HoveredEntity::ArrangePlacement { lane_id, .. }
                | HoveredEntity::ArrangeLane { lane_id },
            ) => Some(lane_id),
            Some(HoveredEntity::OrbitPhase { placement_id }) => {
                self.block(placement_id).map(|b| b.lane)
            }
            _ => None,
        }?;
        self.lane(lane_id).map(|l| l.id)
    }

    fn execute_hover_mute_or_bypass(&mut self, repeat: bool) -> Option<Result<Outcome>> {
        if repeat {
            return Some(Ok(Outcome::default()));
        }
        let hovered_entity = self.view_state.hovered.and_then(|h| h.entity);
        if let Some(HoveredEntity::Effect { device_id, .. }) = hovered_entity {
            return Some(self.toggle_effect_bypass(device_id));
        }
        if let Some(HoveredEntity::RackModule {
            rack_id,
            zone_id,
            module_id,
            ..
        }) = hovered_entity
        {
            if let Some((bypassed, bypassable)) = self.voice_patch(rack_id).and_then(|p| {
                let m = p.zone(zone_id)?.module(module_id)?;
                Some((m.bypassed, m.kind.tag().is_bypassable()))
            }) {
                if bypassable {
                    return Some(self.apply(Action::RackSetModuleBypass {
                        rack: rack_id,
                        zone: zone_id,
                        module: module_id,
                        bypassed: !bypassed,
                    }));
                }
                let rack = RackRef::Rack(rack_id);
                return Some(self.apply(Action::SetRackMuted {
                    rack,
                    muted: !self.doc.flags().rack_muted(rack),
                }));
            }
        }
        if let Some(HoveredEntity::RackZone {
            rack_id, zone_id, ..
        }) = hovered_entity
        {
            if let Some(muted) = self
                .voice_patch(rack_id)
                .and_then(|p| p.zone(zone_id))
                .map(|z| z.muted)
            {
                return Some(self.apply(Action::RackSetZoneMuted {
                    rack: rack_id,
                    zone: zone_id,
                    muted: !muted,
                }));
            }
        }
        self.sync_hovered_selection_for_action();
        if let Some(lane) = self.hovered_explicit_lane(hovered_entity) {
            return Some(self.apply(Action::SetLaneMuted {
                lane,
                muted: !self.effective_lane_muted(lane),
            }));
        }
        let scope = self.normal_scope();
        match scope {
            NormalScope::Bank if !self.bank_target_is_material() => {
                Some(self.bank_parts_toggle_mute())
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                let lane = self.selected_lane?;
                Some(self.apply(Action::SetLaneMuted {
                    lane,
                    muted: !self.effective_lane_muted(lane),
                }))
            }
            NormalScope::DetailSection => {
                if let Some(lane) = self.selected_lane.filter(|&id| self.lane(id).is_some()) {
                    return Some(self.apply(Action::SetLaneMuted {
                        lane,
                        muted: !self.effective_lane_muted(lane),
                    }));
                }
                let rack = self.active_track_rack()?;
                Some(self.apply(Action::SetRackMuted {
                    rack,
                    muted: !self.doc.flags().rack_muted(rack),
                }))
            }
            NormalScope::DetailLane => {
                if matches!(
                    self.selected_control().map(|c| c.target),
                    Some(ControlTarget::Chain { .. })
                ) {
                    return self.detail_toggle_chain_bypass();
                }
                if let Some(ControlTarget::ControlStage { stage, .. }) =
                    self.selected_control().map(|c| c.target)
                {
                    let bypassed = self.node(stage).is_some_and(|n| n.body.is_bypassed());
                    return Some(self.apply(Action::SetNodeBypass {
                        node: stage,
                        bypassed: !bypassed,
                    }));
                }
                let Detail::Lane(lane) = self.detail else {
                    return None;
                };
                Some(self.apply(Action::SetLaneMuted {
                    lane,
                    muted: !self.effective_lane_muted(lane),
                }))
            }
            NormalScope::DetailPlacement => {
                if matches!(
                    self.selected_control().map(|c| c.target),
                    Some(ControlTarget::Chain { .. })
                ) {
                    return self.detail_toggle_chain_bypass();
                }
                if let Some(ControlTarget::ControlStage { stage, .. }) =
                    self.selected_control().map(|c| c.target)
                {
                    let bypassed = self.node(stage).is_some_and(|n| n.body.is_bypassed());
                    return Some(self.apply(Action::SetNodeBypass {
                        node: stage,
                        bypassed: !bypassed,
                    }));
                }
                let Detail::Placement(pid) = self.detail else {
                    return None;
                };
                let lane = self.block(pid)?.lane;
                Some(self.apply(Action::SetLaneMuted {
                    lane,
                    muted: !self.effective_lane_muted(lane),
                }))
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                let Detail::Effect(id) = self.detail else {
                    return None;
                };
                Some(self.toggle_effect_bypass(id))
            }
            NormalScope::DetailRackBus => {
                if let Some(ControlTarget::Effect(device)) =
                    self.selected_control().map(|c| c.target)
                {
                    return Some(self.toggle_effect_bypass(device));
                }
                let Detail::Rack(rack) = self.detail else {
                    return None;
                };
                Some(self.apply(Action::SetRackMuted {
                    rack,
                    muted: !self.doc.flags().rack_muted(rack),
                }))
            }
            NormalScope::Mixer => {
                self.clamp_mixer_slot();
                if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                    if let Some(device) = self.mixer_focused_insert(idx) {
                        return Some(self.toggle_effect_bypass(device));
                    }
                }
                let rack = self.selected_rack;
                Some(self.apply(Action::SetRackMuted {
                    rack,
                    muted: !self.doc.flags().rack_muted(rack),
                }))
            }
            NormalScope::PatternDerived | NormalScope::GraphComposition => {
                if let Some(node) = self.selected_node_object() {
                    if matches!(node.body, NodeBody::Apply { .. }) {
                        let id = node.id;
                        let bypassed = node.body.is_bypassed();
                        return Some(self.apply(Action::SetNodeBypass {
                            node: id,
                            bypassed: !bypassed,
                        }));
                    }
                }
                None
            }
            NormalScope::DevicesMidi => {
                if self.midi.cursor == crate::midi::MidiDeckRow::Pickup.index() {
                    Some(Ok(self.set_midi_pickup_choice(!self.config.midi_pickup)))
                } else {
                    self.toggle_focused_midi_mapping_invert();
                    Some(Ok(Outcome::default()))
                }
            }
            NormalScope::Macros => self.invert_macro_focused(),
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                if let Some(rack_id) = self.detail_voice_rack_id() {
                    if self.rack_ui.tab == RackTab::Panel {
                        if let Some(ctrl) = self.selected_control() {
                            if let ControlTarget::Effect(device) = ctrl.target {
                                return Some(self.toggle_effect_bypass(device));
                            }
                            if matches!(ctrl.group, "OUT" | "ROUTING" | "SENDS" | "CHAIN" | "DUCK")
                            {
                                let rack = RackRef::Rack(rack_id);
                                return Some(self.apply(Action::SetRackMuted {
                                    rack,
                                    muted: !self.doc.flags().rack_muted(rack),
                                }));
                            }
                        }
                    }
                    if self.rack_ui.tab == RackTab::Zones || self.rack_ui.kit_grid {
                        if let Some((zone_id, muted)) = self.voice_patch(rack_id).and_then(|p| {
                            let idx = p.clamp_zone_index(self.rack_ui.zone_cursor);
                            p.zones.get(idx).map(|z| (z.id, z.muted))
                        }) {
                            return Some(self.apply(Action::RackSetZoneMuted {
                                rack: rack_id,
                                zone: zone_id,
                                muted: !muted,
                            }));
                        }
                    } else if let Some((zone_id, module_id, bypassed)) =
                        self.voice_patch(rack_id).and_then(|p| {
                            let idx = p.clamp_zone_index(self.rack_ui.zone_cursor);
                            let zone = p.zones.get(idx)?;
                            let mid = match self.rack_ui.tab {
                                RackTab::Patchbay => self.focused_patchbay_module_in(zone),
                                RackTab::Panel => crate::rack::rack_panel_pills(p, zone)
                                    .get(self.rack_ui.panel_slot)
                                    .and_then(|pill| pill.module_id),
                                RackTab::Zones => None,
                            }?;
                            let m = zone.module(mid)?;
                            m.kind
                                .tag()
                                .is_bypassable()
                                .then_some((zone.id, mid, m.bypassed))
                        })
                    {
                        return Some(self.apply(Action::RackSetModuleBypass {
                            rack: rack_id,
                            zone: zone_id,
                            module: module_id,
                            bypassed: !bypassed,
                        }));
                    }
                }
                let rack = self.active_track_rack()?;
                Some(self.apply(Action::SetRackMuted {
                    rack,
                    muted: !self.doc.flags().rack_muted(rack),
                }))
            }
            _ => {
                let rack = self.active_track_rack()?;
                Some(self.apply(Action::SetRackMuted {
                    rack,
                    muted: !self.doc.flags().rack_muted(rack),
                }))
            }
        }
    }

    fn execute_hover_solo(&mut self) -> Option<Result<Outcome>> {
        let hovered_entity = self.view_state.hovered.and_then(|h| h.entity);
        if let Some(HoveredEntity::RackZone {
            rack_id, zone_id, ..
        }) = hovered_entity
        {
            if let Some(solo) = self
                .voice_patch(rack_id)
                .and_then(|p| p.zone(zone_id))
                .map(|z| z.solo)
            {
                return Some(self.apply(Action::RackSetZoneSolo {
                    rack: rack_id,
                    zone: zone_id,
                    solo: !solo,
                }));
            }
        }
        if let Some(HoveredEntity::RackModule { rack_id, .. }) = hovered_entity {
            if self.rack(rack_id).is_some() {
                let rack = RackRef::Rack(rack_id);
                return Some(self.apply(Action::SetRackSolo {
                    rack,
                    solo: !self.doc.flags().rack_solo(rack),
                }));
            }
        }
        self.sync_hovered_selection_for_action();
        if let Some(lane) = self.hovered_explicit_lane(hovered_entity) {
            return Some(self.apply(Action::SetLaneSolo {
                lane,
                solo: !self.effective_lane_solo(lane),
            }));
        }
        let scope = self.normal_scope();
        match scope {
            NormalScope::Bank if !self.bank_target_is_material() => {
                Some(self.bank_parts_toggle_solo())
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                let lane = self.selected_lane?;
                Some(self.apply(Action::SetLaneSolo {
                    lane,
                    solo: !self.effective_lane_solo(lane),
                }))
            }
            NormalScope::DetailSection => {
                if let Some(lane) = self.selected_lane.filter(|&id| self.lane(id).is_some()) {
                    return Some(self.apply(Action::SetLaneSolo {
                        lane,
                        solo: !self.effective_lane_solo(lane),
                    }));
                }
                let rack = self.active_track_rack()?;
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.apply(Action::SetRackSolo {
                    rack,
                    solo: !self.doc.flags().rack_solo(rack),
                }))
            }
            NormalScope::DetailLane => {
                let Detail::Lane(lane) = self.detail else {
                    return None;
                };
                Some(self.apply(Action::SetLaneSolo {
                    lane,
                    solo: !self.effective_lane_solo(lane),
                }))
            }
            NormalScope::DetailPlacement => {
                let Detail::Placement(pid) = self.detail else {
                    return None;
                };
                let lane = self.block(pid)?.lane;
                Some(self.apply(Action::SetLaneSolo {
                    lane,
                    solo: !self.effective_lane_solo(lane),
                }))
            }
            NormalScope::Mixer => {
                let rack = self.selected_rack;
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.apply(Action::SetRackSolo {
                    rack,
                    solo: !self.doc.flags().rack_solo(rack),
                }))
            }
            NormalScope::DetailRackBus => {
                let Detail::Rack(rack) = self.detail else {
                    return None;
                };
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.apply(Action::SetRackSolo {
                    rack,
                    solo: !self.doc.flags().rack_solo(rack),
                }))
            }
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                if let Some(rack_id) = self.detail_voice_rack_id() {
                    if self.rack_ui.tab == RackTab::Zones || self.rack_ui.kit_grid {
                        if let Some((zone_id, solo)) = self.voice_patch(rack_id).and_then(|p| {
                            let idx = p.clamp_zone_index(self.rack_ui.zone_cursor);
                            p.zones.get(idx).map(|z| (z.id, z.solo))
                        }) {
                            return Some(self.apply(Action::RackSetZoneSolo {
                                rack: rack_id,
                                zone: zone_id,
                                solo: !solo,
                            }));
                        }
                    }
                }
                let rack = self.active_track_rack()?;
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.apply(Action::SetRackSolo {
                    rack,
                    solo: !self.doc.flags().rack_solo(rack),
                }))
            }
            _ => {
                let rack = self.active_track_rack()?;
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.apply(Action::SetRackSolo {
                    rack,
                    solo: !self.doc.flags().rack_solo(rack),
                }))
            }
        }
    }

    fn execute_hover_exact_value(&mut self) -> Option<Result<Outcome>> {
        let hovered_param = self.view_state.hovered.and_then(|h| h.param);
        let hovered_entity = self.view_state.hovered.and_then(|h| h.entity);
        self.sync_hovered_selection_for_action();

        if let Some(address) = hovered_param {
            if let ParamAddress::Effect {
                device,
                param: EffectParam::EnvPattern,
            } = address
            {
                return Some(self.open_groove_browser_for(device));
            }
            return Some(self.begin_param_value_input(address, String::new()));
        }

        let scope = self.normal_scope();
        match scope {
            NormalScope::Macros => {
                self.clamp_macro_binding_cursor();
                if self.view_state.macro_binding_cursor.is_none() {
                    let index = self.view_state.macro_cursor as u8;
                    Some(self.begin_macro_value_input(index, String::new()))
                } else {
                    Some(self.activate_macro_focused())
                }
            }
            NormalScope::PatternValues => Some(self.begin_value_input()),
            NormalScope::PatternNotes => {
                if let Some(node_id) = self.selected_node {
                    if self
                        .notes_at_step_for_edit(self.cursor)
                        .is_ok_and(|ev| !ev.is_empty())
                    {
                        return Some(self.begin_note_sculpt_value_input(
                            node_id,
                            self.cursor,
                            crate::radial::NoteSculptField::Velocity,
                        ));
                    }
                }
                Some(self.edit_selected_node())
            }
            NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => Some(self.edit_selected_node()),
            NormalScope::Bank => {
                if self.bank_target_is_material() {
                    Some(self.edit_selected_node())
                } else {
                    Some(self.bank_parts_edit_part())
                }
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if matches!(hovered_entity, Some(HoveredEntity::ArrangeSection { .. })) {
                    return Some(self.edit_arrange_target());
                }
                if let Some(pid) = self.selected_placement {
                    return Some(self.begin_placement_start_value_input(pid, String::new()));
                }
                Some(self.edit_arrange_target())
            }
            NormalScope::Sample => {
                Some(self.begin_sample_toolbar_value_input(self.sample_ui.toolbar_field))
            }
            NormalScope::DevicesAudio => Some(self.activate_audio_deck_row()),
            NormalScope::DevicesMidi => Some(self.activate_midi_deck_row()),
            NormalScope::GraphSignal => Some(self.edit_signal_graph_cable()),
            NormalScope::GraphComposition => self.comp_graph_edit_node(),
            NormalScope::DetailRackPatchbay => {
                let id = self.detail_voice_rack_id()?;
                self.rack_patchbay_edit_cable_amount(id)
            }
            _ => Some(self.open_current()),
        }
    }

    fn execute_hover_reset_default(&mut self) -> Option<Result<Outcome>> {
        let hovered_param = self.view_state.hovered.and_then(|h| h.param);
        let hovered_entity = self.view_state.hovered.and_then(|h| h.entity);
        self.sync_hovered_selection_for_action();

        if let Some(HoveredEntity::OrbitPhase { placement_id }) = hovered_entity {
            return Some(
                self.apply_pointer_op(crate::pointer::PointerOp::SetPlacementOffset {
                    placement_id,
                    offset_steps: 0,
                }),
            );
        }

        if let Some(address) = hovered_param {
            return Some(self.reset_param_default(address));
        }

        let scope = self.normal_scope();
        match scope {
            NormalScope::Mixer => {
                self.clamp_mixer_slot();
                match self.view_state.mixer_slot {
                    MixerSlot::Fader => Some(self.reset_param_default(ParamAddress::Out {
                        rack: self.selected_rack,
                        param: OutParam::Gain,
                    })),
                    MixerSlot::Pan => Some(self.reset_param_default(ParamAddress::Out {
                        rack: self.selected_rack,
                        param: OutParam::Pan,
                    })),
                    MixerSlot::Send(idx) => {
                        let (rack_id, target) = self.mixer_focused_send(idx)?;
                        Some(self.reset_param_default(ParamAddress::Send {
                            rack: RackRef::Rack(rack_id),
                            target,
                        }))
                    }
                    MixerSlot::Insert(idx) => {
                        let device = self.mixer_focused_insert(idx)?;
                        Some(self.apply(Action::SetEffectBypass {
                            device,
                            bypassed: false,
                        }))
                    }
                    MixerSlot::Duck(idx) => {
                        let id = self.mixer_focused_duck(idx)?;
                        let mut duck = self
                            .doc
                            .project()
                            .ducks
                            .iter()
                            .find(|d| d.id == id)?
                            .clone();
                        duck.depth = 0.0;
                        let label = format!("Reset {} depth → 0%", duck.name);
                        Some(self.commit(vec![Edit::PutDuck { duck }], label))
                    }
                    MixerSlot::Output => {
                        let RackRef::Rack(id) = self.selected_rack else {
                            return None;
                        };
                        Some(self.apply(Action::SetRackOutput {
                            rack: id,
                            output: RackRef::Master,
                        }))
                    }
                }
            }
            NormalScope::Macros
            | NormalScope::Sample
            | NormalScope::DevicesAudio
            | NormalScope::DevicesMidi
            | NormalScope::DetailRackPatchbay => Some(self.handle_reset_focused()),
            s if keymap::ScopeSet::ObjectDeck.matches(s) => Some(self.handle_reset_focused()),
            NormalScope::PatternValues => Some(self.delete_value_point()),
            NormalScope::PatternNotes
                if matches!(self.scope, EditScope::Placement(_))
                    || self
                        .selected_node
                        .and_then(|id| self.node(id))
                        .is_some_and(|n| matches!(n.body, NodeBody::Variation { .. })) =>
            {
                Some(self.clear_placement_step_exception())
            }
            _ => {
                self.zoom_view_reset();
                None
            }
        }
    }

    fn execute_hover_rename_or_properties(&mut self) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action();
        let scope = self.normal_scope();
        match scope {
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                let id = self.detail_voice_rack_id()?;
                Some(self.rename_focused_rack_item(id))
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                let Detail::Effect(id) = self.detail else {
                    return None;
                };
                Some(self.begin_rename_entity(value_editor::RenameEntity::Effect(id)))
            }
            NormalScope::DetailRackBus => Some(self.rename_bus_rack_target()),
            NormalScope::Mixer => Some(self.rename_mixer_target()),
            NormalScope::DetailLane => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.lane_replace_or_rename(id))
            }
            NormalScope::DetailPlacement => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.placement_replace(id))
            }
            NormalScope::DetailSection => {
                let Detail::Section(id) = self.detail else {
                    return None;
                };
                let sec_id = self.resolve_placed_section_for_id(id)?.section;
                Some(self.begin_workflow(WorkflowKind::EditSection(sec_id)))
            }
            NormalScope::Macros => {
                let slot = self.view_state.macro_cursor as u8;
                Some(self.begin_rename_entity(value_editor::RenameEntity::Macro(slot)))
            }
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.begin_rename_active_slice(inst, zone, module))
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                Some(self.edit_arrange_target())
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => Some(self.edit_selected_node()),
            NormalScope::Bank => {
                if self.bank_target_is_material() {
                    Some(self.edit_selected_node())
                } else {
                    Some(self.bank_parts_edit_part())
                }
            }
            NormalScope::GraphSignal => self.signal_graph_route_output(),
            NormalScope::GraphComposition => self.comp_graph_edit_node(),
            NormalScope::DevicesAudio => Some(self.apply(Action::RescanAudio)),
            NormalScope::DevicesMidi => Some(Ok(self.rescan_midi_ports())),
            _ => {
                self.open_song_properties(song_props::SongPropRow::Title, false);
                Some(Ok(Outcome::default()))
            }
        }
    }

    fn execute_hover_audition(&mut self) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action();
        if self.is_any_auditioning() {
            return Some(self.stop_audition());
        }
        let scope = self.normal_scope();
        match scope {
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                let id = self.detail_voice_rack_id()?;
                Some(self.audition_rack_preview(id))
            }
            NormalScope::DetailLane => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.lane_audition(id))
            }
            NormalScope::DetailPlacement => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.placement_audition(id))
            }
            NormalScope::DetailSection => {
                let Detail::Section(id) = self.detail else {
                    return None;
                };
                let placed = self.resolve_placed_section_for_id(id)?;
                Some(self.apply(Action::CueSong {
                    step: placed.start_step as usize,
                    play: true,
                }))
            }
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.audition_active_sample_slice(inst, zone, module))
            }
            NormalScope::Bank => {
                if self.bank_target_is_material() {
                    Some(self.audition_selected_node())
                } else {
                    Some(self.bank_parts_audition_part())
                }
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => Some(self.audition_selected_node()),
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if let Some(pid) = self.selected_placement {
                    Some(self.placement_audition(pid))
                } else {
                    self.selected_lane.map(|lid| self.lane_audition(lid))
                }
            }
            _ => {
                let rack_id = self.active_voice_rack_id()?;
                Some(self.audition_rack_preview(rack_id))
            }
        }
    }

    fn execute_hover_duplicate_or_derive(&mut self, derive: bool) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action();
        let scope = self.normal_scope();
        match scope {
            NormalScope::ArrangePlacements
            | NormalScope::ArrangeEvaluated
            | NormalScope::DetailPlacement => {
                if !derive
                    && !self
                        .view_state
                        .arrange_selection
                        .selected_placements
                        .is_empty()
                {
                    return Some(self.duplicate_arrange_multi_selection());
                }
                Some(self.duplicate_selected_placement())
            }
            NormalScope::DetailSection => {
                let Detail::Section(id) = self.detail else {
                    return None;
                };
                let placed = self.resolve_placed_section_for_id(id)?;
                let next_start = self
                    .doc
                    .project()
                    .instances
                    .iter()
                    .filter(|i| i.section == placed.section)
                    .map(|i| i.start_step.saturating_add(placed.length_steps))
                    .max()
                    .unwrap_or(placed.end_step());
                Some(self.apply(Action::PlaceSection {
                    section: placed.section,
                    start_step: next_start,
                }))
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => {
                if !derive && self.has_pattern_multi_selection() {
                    return Some(self.duplicate_pattern_multi_selection());
                }
                if derive {
                    Some(self.begin_authoring(Draft::derive(self.selected_node)))
                } else {
                    Some(self.fork_selected_node())
                }
            }
            NormalScope::Bank if self.bank_target_is_material() => {
                if derive {
                    Some(self.begin_authoring(Draft::derive(self.selected_node)))
                } else {
                    Some(self.fork_selected_node())
                }
            }
            NormalScope::DetailRackZones => {
                let id = self.detail_voice_rack_id()?;
                Some(self.apply(Action::ZoneDuplicate {
                    rack: Some(id),
                    name: None,
                }))
            }
            NormalScope::DetailRackPatchbay => {
                let id = self.detail_voice_rack_id()?;
                self.rack_patchbay_connect(id)
            }
            NormalScope::DetailFilterEffect => Some(self.fork_active_filter_groove()),
            _ => None,
        }
    }

    fn execute_hover_fit_frame_zoom(&mut self) {
        self.sync_hovered_selection_for_action();
        match self.focused_deck_kind() {
            Some(layout::DeckKind::Arrange) => {
                let song_bars = self.doc.project().bars.max(1);
                let max_visible_bars = self.arrange_max_visible_bars();
                let default_bars = song_bars.min(16).min(max_visible_bars);
                let fit_zoom = default_bars as f32 / max_visible_bars as f32;
                if (self.arrange_ui.zoom - fit_zoom).abs() > 0.02 && song_bars > default_bars {
                    self.arrange_ui.zoom = fit_zoom;
                    self.arrange_ui.page_steps = None;
                    self.sync_arrange_viewport();
                    self.status = format!("Arrange fit · full song ({song_bars} bars)");
                } else {
                    self.reset_deck_zoom(layout::DeckKind::Arrange);
                }
            }
            Some(layout::DeckKind::Pattern) => {
                let length = self.current_length().max(1);
                let default_steps = length.clamp(1, 16);
                if length > default_steps && (self.view_state.pattern_zoom - 1.0).abs() <= 0.02 {
                    let fit_steps = length.min(64);
                    self.view_state.pattern_zoom = default_steps as f32 / fit_steps as f32;
                    self.view_state.pattern_v_zoom = 1.0;
                    self.view_state.pattern_pitch_scroll = 0;
                    self.view_state.pattern_pitch_range_lock = None;
                    self.status = format!("Pattern fit · {fit_steps} steps");
                } else {
                    self.reset_deck_zoom(layout::DeckKind::Pattern);
                }
            }
            Some(
                deck
                @ (layout::DeckKind::Rack | layout::DeckKind::Sample | layout::DeckKind::Graph),
            ) => self.reset_deck_zoom(deck),
            Some(layout::DeckKind::Mixer) => {
                self.view_state.mixer_scroll = 0;
                self.view_state.mixer_detail_scroll = 0;
                self.status = "Mixer scroll reset".into();
            }
            Some(layout::DeckKind::Bank) => {
                self.view_state.bank_section_scroll = 0;
                self.view_state.bank_section_follow_active = true;
                self.view_state.bank_part_scroll = 0;
                self.view_state.bank_part_follow_selection = true;
                self.view_state.bank_material_scroll = 0;
                self.view_state.bank_material_follow_selection = true;
                self.view_state.bank_lane_scroll = 0;
                self.view_state.bank_lane_follow_selection = true;
                self.status = "Bank scroll reset".into();
            }
            _ => {
                self.status = "Zoom fit · 100%".into();
            }
        }
    }

    fn execute_hover_delete_container(&mut self) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action();
        let scope = self.normal_scope();
        match scope {
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                Some(self.delete_arrange_target())
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => {
                let id = self.selected_node?;
                Some(self.request_delete_node(id))
            }
            NormalScope::Bank => {
                if self.bank_target_is_material() {
                    let id = self.selected_node?;
                    Some(self.request_delete_node(id))
                } else {
                    Some(self.bank_parts_drop_part())
                }
            }
            NormalScope::Mixer
            | NormalScope::DetailRackBus
            | NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => Some(self.delete_focused_rack()),
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                let Detail::Effect(id) = self.detail else {
                    return None;
                };
                Some(self.request_delete_effect(id))
            }
            NormalScope::DetailLane => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.request_delete_lane(id))
            }
            NormalScope::DetailPlacement => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.delete_placement(id))
            }
            NormalScope::DetailSection => {
                let Detail::Section(id) = self.detail else {
                    return None;
                };
                let sec_id = self.resolve_placed_section_for_id(id)?.section;
                Some(self.request_delete_section(sec_id))
            }
            NormalScope::Take => Some(self.request_discard_take()),
            NormalScope::Macros => {
                let slot = self.view_state.macro_cursor as u8;
                Some(self.apply(Action::ClearMacro { index: slot }))
            }
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.clear_sample_slices(inst, zone, module))
            }
            NormalScope::DevicesMidi => {
                self.request_clear_midi_mappings();
                Some(Ok(Outcome::default()))
            }
            NormalScope::GraphSignal => self.signal_graph_unlink_all(),
            _ => None,
        }
    }

    fn execute_hover_compose_or_create(&mut self) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action();
        let scope = self.normal_scope();
        match scope {
            NormalScope::PatternNotes => Some(self.toggle_phrase_bloom_halo(None)),
            NormalScope::DetailRackPanel | NormalScope::DetailRackPatchbay => {
                let id = self.detail_voice_rack_id()?;
                Some(self.open_rack_add_module_picker(id))
            }
            NormalScope::DetailRackZones => {
                let id = self.detail_voice_rack_id()?;
                Some(self.open_rack_add_zone_picker(id))
            }
            NormalScope::Mixer | NormalScope::DetailRackBus => {
                let rack = match self.detail {
                    Detail::Rack(r) if self.deck_focused() => r,
                    _ => self.selected_rack,
                };
                Some(self.open_mixer_add_picker(rack))
            }
            NormalScope::DetailLane => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.lane_add_transform(id))
            }
            NormalScope::DetailPlacement => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.placement_add_transform(id))
            }
            NormalScope::Bank if !self.bank_target_is_material() => Some(self.bank_parts_add()),
            NormalScope::Macros => {
                self.clamp_macro_binding_cursor();
                let slot = self.view_state.macro_cursor as u8;
                Some(self.open_macro_bind_picker(slot))
            }
            NormalScope::GraphSignal => Some(self.open_graph_add_picker()),
            NormalScope::GraphComposition => self.comp_graph_add_transform(),
            NormalScope::DevicesMidi => Some(self.open_midi_add_mapping_picker()),
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.split_sample_at_cursor(inst, zone, module))
            }
            _ => Some(self.begin_create()),
        }
    }

    fn execute_hover_activate_or_open(
        &mut self,
        modifiers: KeyModifiers,
    ) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action();
        let scope = self.normal_scope();
        match scope {
            NormalScope::Take => Some(self.keep_take_selection()),
            NormalScope::GraphSignal => self.signal_graph_open_target(),
            NormalScope::GraphComposition => self.comp_graph_open_target(),
            NormalScope::DevicesAudio => Some(self.activate_audio_deck_row()),
            NormalScope::DevicesMidi => Some(self.activate_midi_deck_row()),
            NormalScope::Macros => Some(self.activate_macro_focused()),
            NormalScope::Bank if !self.bank_target_is_material() => {
                Some(self.bank_parts_launch(modifiers.contains(KeyModifiers::SHIFT)))
            }
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.handle_sample_deck_enter(inst, zone, module))
            }
            NormalScope::DetailRackPatchbay => {
                let id = self.detail_voice_rack_id()?;
                self.rack_patchbay_enter(id)
            }
            _ => Some(self.open_current()),
        }
    }

    pub(crate) fn toggle_effect_bypass(&mut self, device: Id) -> Result<Outcome> {
        let bypassed = !self.effect(device).context("Effect missing")?.1.bypassed;
        self.apply(Action::SetEffectBypass { device, bypassed })
    }

    pub(super) fn edit_selected_node(&mut self) -> Result<Outcome> {
        let id = self.selected_node.context("Select a node to edit")?;
        self.begin_authoring(Draft::edit(self.doc.project(), id)?)
    }

    pub(crate) fn freeze_selected_node(&mut self) -> Result<Outcome> {
        let id = self.selected_node.context("Select a node to freeze")?;
        let node = self.node(id).context("Node missing")?;
        if matches!(
            node.body,
            NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. }
        ) {
            self.status = format!("Node '{}' is already literal", node.display_name());
            return Ok(Outcome::default());
        }
        self.begin_workflow(WorkflowKind::FreezeNode(id))
    }

    fn fork_selected_node(&mut self) -> Result<Outcome> {
        let id = self.selected_node.context("Select a node to fork")?;
        let source = self.node(id).context("Node missing")?;
        let name = source.name_str().map(|orig| {
            crate::unique_name_in(
                &format!("{orig} fork"),
                self.doc.project().nodes.iter().filter_map(Node::name_str),
            )
        });
        self.apply(Action::ForkNode { source: id, name })
    }

    pub(super) fn audition_selected_node(&mut self) -> Result<Outcome> {
        if self.is_any_auditioning() {
            return self.stop_audition();
        }
        self.start_audition(self.selected_node.context("Select a note node")?, None)
    }

    pub(crate) fn lane_audition(&mut self, lane_id: Id) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        let rack_id = lane.rack;
        let node = self
            .selected_placement
            .and_then(|pid| self.placement(pid))
            .filter(|(l, _)| l.id == lane_id)
            .map(|(_, p)| p.node)
            .or_else(|| lane.placements.first().map(|p| p.node))
            .or_else(|| lane.launch.first().map(|e| e.node))
            .context("This lane has no placed or launchable node to audition")?;
        if self.audition_node() == Some(node) {
            self.stop_audition()
        } else {
            self.start_audition_on(node, rack_id, None)
        }
    }

    pub(super) fn edit_arrange_target(&mut self) -> Result<Outcome> {
        if let Some(sec) = self.section_at_cursor() {
            return self.begin_workflow(WorkflowKind::EditSection(sec.section));
        }
        if let Some(lane_id) = self.selected_lane {
            return self.begin_rename_entity(value_editor::RenameEntity::Lane(lane_id));
        }
        bail!("No section or lane selected to edit");
    }

    fn delete_arrange_target(&mut self) -> Result<Outcome> {
        if let Some(sec) = self.section_at_cursor() {
            return self.request_delete_section(sec.section);
        }
        if let Some(lane_id) = self.selected_lane {
            return self.request_delete_lane(lane_id);
        }
        bail!("No section or lane selected to delete");
    }

    fn rename_mixer_target(&mut self) -> Result<Outcome> {
        self.clamp_mixer_slot();
        match self.view_state.mixer_slot {
            MixerSlot::Insert(idx) => {
                if let Some(device) = self.mixer_focused_insert(idx) {
                    return self.begin_rename_entity(value_editor::RenameEntity::Effect(device));
                }
            }
            MixerSlot::Duck(idx) => {
                if let Some(id) = self.mixer_focused_duck(idx) {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
            }
            _ => {}
        }
        let RackRef::Rack(id) = self.selected_rack else {
            bail!("Master Rack cannot be renamed");
        };
        self.begin_rename_entity(value_editor::RenameEntity::Rack(id))
    }

    fn rename_bus_rack_target(&mut self) -> Result<Outcome> {
        if let Some(ctrl) = self.control_descriptors().get(self.control_cursor) {
            match ctrl.target {
                ControlTarget::Effect(device) => {
                    return self.begin_rename_entity(value_editor::RenameEntity::Effect(device));
                }
                ControlTarget::Duck(id)
                | ControlTarget::DuckDepth(id)
                | ControlTarget::DuckRecovery(id) => {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
                _ => {}
            }
        }
        let Detail::Rack(RackRef::Rack(id)) = self.detail else {
            bail!("Master Rack cannot be renamed");
        };
        self.begin_rename_entity(value_editor::RenameEntity::Rack(id))
    }

    fn delete_focused_rack(&mut self) -> Result<Outcome> {
        let rack = match self.detail {
            Detail::Rack(r) if self.deck_focused() => r,
            _ => self.selected_rack,
        };
        let RackRef::Rack(id) = rack else {
            bail!("Master Rack cannot be deleted");
        };
        self.request_delete_rack(id)
    }

    pub(crate) fn execute_delete_or_unlink(
        &mut self,
        scope: NormalScope,
    ) -> Option<Result<Outcome>> {
        match scope {
            NormalScope::Take => {
                self.take_clear_marks();
                Some(Ok(Outcome::default()))
            }
            NormalScope::GraphSignal => self.signal_graph_unlink_cable(),
            NormalScope::GraphComposition => self.comp_graph_remove_transform(),
            NormalScope::DevicesAudio => None,
            NormalScope::DevicesMidi => {
                self.delete_focused_midi_mapping();
                Some(Ok(Outcome::default()))
            }
            NormalScope::Macros => Some(self.delete_or_clear_macro_focused()),
            NormalScope::Bank => {
                if self.bank_target_is_material() {
                    let id = self.selected_node?;
                    Some(self.request_delete_node(id))
                } else {
                    Some(self.bank_parts_release_lane())
                }
            }
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.delete_sample_slice_at_cursor(inst, zone, module))
            }
            NormalScope::DetailRackPanel => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                let id = self.detail_voice_rack_id()?;
                Some(self.delete_focused_panel_module(id))
            }
            NormalScope::DetailRackPatchbay => {
                let id = self.detail_voice_rack_id()?;
                self.rack_patchbay_delete_focused(id)
            }
            NormalScope::DetailRackZones => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                let id = self.detail_voice_rack_id()?;
                Some(self.delete_active_rack_zone(id))
            }
            NormalScope::DetailPlacement => {
                if let Some(result) = self.detail_unwrap_selected() {
                    return Some(result);
                }
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.delete_placement(id))
            }
            NormalScope::DetailSection => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                let Detail::Section(id) = self.detail else {
                    return None;
                };
                if let Some(inst) = self.doc.project().instance(id) {
                    let count = self
                        .doc
                        .project()
                        .instances
                        .iter()
                        .filter(|i| i.section == inst.section)
                        .count();
                    if count > 1 {
                        return Some(self.apply(Action::UnplaceSection { instance: id }));
                    }
                }
                let sec_id = self.resolve_placed_section_for_id(id)?.section;
                Some(self.request_delete_section(sec_id))
            }
            NormalScope::DetailLane => {
                if let Some(result) = self.detail_unwrap_selected() {
                    return Some(result);
                }
                self.unlink_focused_control_link()
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                self.status = "Press W to toggle bypass · Shift+X to delete effect".into();
                Some(Ok(Outcome::default()))
            }
            NormalScope::DetailRackBus => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                if let Some(ctrl) = self.control_descriptors().get(self.control_cursor).cloned() {
                    match ctrl.target {
                        ControlTarget::Effect(device) => {
                            return Some(self.apply(Action::DeleteEffect { device }));
                        }
                        ControlTarget::Param(ParamAddress::Send {
                            rack: RackRef::Rack(rack_id),
                            target,
                        }) => {
                            return Some(self.apply(Action::SetRackSend {
                                rack: rack_id,
                                target,
                                amount: None,
                            }));
                        }
                        ControlTarget::Duck(id)
                        | ControlTarget::DuckDepth(id)
                        | ControlTarget::DuckRecovery(id) => {
                            let res = self.apply(Action::Edit {
                                edit: Edit::RemoveDuck { id },
                            });
                            if res.is_ok() {
                                self.status = "Deleted duck · Cmd/Ctrl+Z restores it".into();
                            }
                            return Some(res);
                        }
                        _ => {}
                    }
                }
                None
            }
            NormalScope::Mixer => {
                self.clamp_mixer_slot();
                match self.view_state.mixer_slot {
                    MixerSlot::Insert(idx) => {
                        if let Some(device) = self.mixer_focused_insert(idx) {
                            let res = self.apply(Action::DeleteEffect { device });
                            self.clamp_mixer_slot();
                            return Some(res);
                        }
                    }
                    MixerSlot::Send(idx) => {
                        if let Some((rack_id, target)) = self.mixer_focused_send(idx) {
                            let res = self.apply(Action::SetRackSend {
                                rack: rack_id,
                                target,
                                amount: None,
                            });
                            self.clamp_mixer_slot();
                            return Some(res);
                        }
                    }
                    MixerSlot::Duck(idx) => {
                        if let Some(id) = self.mixer_focused_duck(idx) {
                            let res = self.apply(Action::Edit {
                                edit: Edit::RemoveDuck { id },
                            });
                            self.clamp_mixer_slot();
                            if res.is_ok() {
                                self.status = "Deleted duck · Cmd/Ctrl+Z restores it".into();
                            }
                            return Some(res);
                        }
                    }
                    MixerSlot::Fader | MixerSlot::Pan | MixerSlot::Output => {
                        self.status =
                            "Press Shift+X to delete Rack · hover an FX/Send/Duck and press X to remove"
                                .into();
                    }
                }
                Some(Ok(Outcome::default()))
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if !self
                    .view_state
                    .arrange_selection
                    .selected_placements
                    .is_empty()
                {
                    return Some(self.delete_arrange_multi_selection());
                }
                if let Some(lane) = self.selected_lane {
                    if self.live.lane_state(lane).is_some()
                        || self.live.pending_for_lane(lane).next().is_some()
                        || self.staged_launch_on_lane(lane).is_some()
                    {
                        return Some(self.apply(Action::Release { lane, at: None }));
                    }
                }
                self.selected_placement.map(|id| self.delete_placement(id))
            }
            NormalScope::PatternValues => {
                if self.has_pattern_multi_selection() {
                    return Some(self.delete_pattern_multi_selection());
                }
                Some(self.delete_value_point())
            }
            NormalScope::PatternNotes => {
                if self.has_pattern_multi_selection() {
                    return Some(self.delete_pattern_multi_selection());
                }
                Some(self.delete_selected_voice())
            }
            NormalScope::PatternDerived => {
                self.status = "Derived node · click a source pill to open · Shift+X deletes".into();
                Some(Ok(Outcome::default()))
            }
            NormalScope::PatternRhythm | NormalScope::PatternGenerator => {
                if self.has_pattern_multi_selection() {
                    return Some(self.delete_pattern_multi_selection());
                }
                Some(self.toggle_material())
            }
            _ => {
                if self.deck_focused() {
                    return self.unlink_focused_control_link();
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::mixer::{EffectKind, RackRef};
    use cadence_core::sampler::SampleLibrary;
    use std::collections::HashSet;

    #[test]
    fn normal_scope_classifies_all_27_scopes_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let save_path = dir.path().join("scopes.json");
        let lib = SampleLibrary::from_roots(&[], Some(&save_path));
        let mut app = App::new_with_library(Project::demo(), save_path, lib).unwrap();

        app.apply(Action::CreateNode {
            name: Some("ScopeVal".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.2,
                    },
                    ValuePoint {
                        step: 8,
                        value: 0.8,
                    },
                ],
            },
        })
        .unwrap();
        let scope_val = app.selected_node.unwrap();
        app.apply(Action::CreateNode {
            name: Some("ScopeRhy".into()),
            body: NodeBody::Rhythm {
                steps: (0..16).map(|i| i % 2 == 0).collect(),
            },
        })
        .unwrap();
        let scope_rhy = app.selected_node.unwrap();
        app.apply(Action::CreateNode {
            name: Some("ScopeEuc".into()),
            body: NodeBody::Euclidean {
                pulses: 5,
                steps: 16,
                rotation: 0,
            },
        })
        .unwrap();
        let scope_euc = app.selected_node.unwrap();
        app.apply(Action::CreateRack {
            name: "ScopeKit".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Kit)),
        })
        .unwrap();
        let scope_kit = app
            .project()
            .racks
            .iter()
            .find(|r| r.name == "ScopeKit")
            .unwrap()
            .id;
        app.apply(Action::AddEffect {
            rack: RackRef::Master,
            kind: "filter".into(),
        })
        .unwrap();
        app.apply(Action::AddEffect {
            rack: RackRef::Master,
            kind: "delay".into(),
        })
        .unwrap();
        let section_instance_id = app.project().instances[0].id;

        let mut observed = HashSet::new();
        let mut record = |app: &App, expected: NormalScope| {
            let actual = app.normal_scope();
            assert_eq!(
                actual, expected,
                "Expected scope {expected:?}, got {actual:?}"
            );
            observed.insert(actual);
        };

        // 1-2. ArrangePlacements & ArrangeEvaluated
        app.press_keys(["1"]).unwrap();
        app.arrange_ui.view = ArrangeView::Placements;
        record(&app, NormalScope::ArrangePlacements);
        app.arrange_ui.view = ArrangeView::Overview;
        record(&app, NormalScope::ArrangeEvaluated);
        app.arrange_ui.view = ArrangeView::Placements;

        // 3-7. All 5 Pattern scopes
        let motif_id = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .expect("literal notes node")
            .id;
        app.apply(Action::SelectNode { node: motif_id }).unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternNotes);

        app.apply(Action::SelectNode { node: scope_val }).unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternValues);

        app.apply(Action::SelectNode { node: scope_rhy }).unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternRhythm);

        let derived_id = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Apply { .. }))
            .expect("derived node")
            .id;
        app.apply(Action::SelectNode { node: derived_id }).unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternDerived);

        app.apply(Action::SelectNode { node: scope_euc }).unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternGenerator);

        // 8. Mixer
        app.press_keys(["4"]).unwrap();
        record(&app, NormalScope::Mixer);

        // 9. Bank
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Bank));
        record(&app, NormalScope::Bank);

        // 11. Take
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Take));
        record(&app, NormalScope::Take);

        // 12-13. GraphSignal & GraphComposition
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Graph));
        app.view_state.graph_mode = GraphMode::Signal;
        record(&app, NormalScope::GraphSignal);
        app.view_state.graph_mode = GraphMode::Composition;
        record(&app, NormalScope::GraphComposition);

        // 14. Sample
        app.open_rack(RackRef::Rack(scope_kit)).unwrap();
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Sample));
        record(&app, NormalScope::Sample);

        // 15. Macros
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
        record(&app, NormalScope::Macros);

        // 16-17. DevicesAudio & DevicesMidi
        app.open_devices_deck(DevicesTab::Audio);
        record(&app, NormalScope::DevicesAudio);
        app.open_devices_deck(DevicesTab::Midi);
        record(&app, NormalScope::DevicesMidi);

        // 18. DetailPlacement
        let placement_id = app
            .project()
            .lanes
            .iter()
            .flat_map(|l| l.placements.iter())
            .next()
            .expect("placement")
            .id;
        app.show_detail(Detail::Placement(placement_id));
        record(&app, NormalScope::DetailPlacement);

        // 19. DetailSection
        app.open_section_detail(section_instance_id, true);
        record(&app, NormalScope::DetailSection);

        // 20. DetailLane
        let lane_id = app.project().lanes[0].id;
        app.show_detail(Detail::Lane(lane_id));
        record(&app, NormalScope::DetailLane);

        // 21. DetailRackBus
        app.open_rack(RackRef::Master).unwrap();
        record(&app, NormalScope::DetailRackBus);

        // 22-23. DetailEffect & DetailFilterEffect
        let filter_id = app
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(app.project().master.chain.iter())
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
            .expect("filter effect")
            .id;
        let delay_id = app
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(app.project().master.chain.iter())
            .find(|d| matches!(d.kind, EffectKind::Delay(_)))
            .expect("delay effect")
            .id;
        app.show_detail(Detail::Effect(delay_id));
        record(&app, NormalScope::DetailEffect);
        app.show_detail(Detail::Effect(filter_id));
        record(&app, NormalScope::DetailFilterEffect);

        // 24-26. DetailRackPanel, DetailRackPatchbay, DetailRackZones
        let voice_rack_id = app
            .project()
            .racks
            .iter()
            .find(|r| r.voice.is_some())
            .unwrap()
            .id;
        app.open_rack(RackRef::Rack(voice_rack_id)).unwrap();
        app.rack_ui.tab = RackTab::Panel;
        record(&app, NormalScope::DetailRackPanel);
        app.rack_ui.tab = RackTab::Patchbay;
        record(&app, NormalScope::DetailRackPatchbay);
        app.rack_ui.tab = RackTab::Zones;
        record(&app, NormalScope::DetailRackZones);

        // 27. Global (Output monitor)
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Output));
        record(&app, NormalScope::Global);

        assert_eq!(
            observed.len(),
            NormalScope::ALL.len(),
            "Every single one of the 27 NormalScopes must be reachable; missing: {:?}",
            NormalScope::ALL
                .iter()
                .filter(|s| !observed.contains(s))
                .collect::<Vec<_>>()
        );
    }
}
