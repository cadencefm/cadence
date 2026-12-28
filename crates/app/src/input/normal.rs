//! Modeless left-hand workspace key dispatch driven by the declarative [`crate::commands`] table.
//!
//! Single-key left-hand studio verbs (`W`, `S`, `E`, `0`, `R`, `A`, `D`, `F`, `X`, `Q`, `V`, `C`)
//! resolve hover-first against [`crate::pointer::HoveredContext`] before falling back to the
//! focused deck's active selection.
use super::*;
use crate::commands::{self as keymap, NormalScope, NormalVerb};
use crate::layout::ScoreInlineFocus;
use crate::pointer::HoveredEntity;

impl App {
    fn delete_container_status(&self, message: &str, target: &str) -> String {
        let mut message = message.to_owned();
        if let Some(key) = self.shortcut_hint(NormalVerb::DeleteContainer) {
            message.push_str(&format!(" · {key} deletes the {target}"));
        }
        message
    }

    /// Classify the currently focused workspace deck context into one canonical [`NormalScope`].
    pub(crate) fn normal_scope(&self) -> NormalScope {
        if self.take_focused() {
            return NormalScope::Take;
        }
        if self.graph_focused() {
            return match self.workspace().graph().mode() {
                GraphMode::Signal => NormalScope::GraphSignal,
                GraphMode::Composition => NormalScope::GraphComposition,
            };
        }
        if self.devices_focused() {
            return match self.capture().devices().tab {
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
            return match self.detail() {
                Detail::Orbit(_) => NormalScope::Orbit,
                Detail::Effect(_) if self.is_filter_effect_detail() => {
                    NormalScope::DetailFilterEffect
                }
                Detail::Effect(_) => NormalScope::DetailEffect,
                Detail::Rack(rack) => {
                    let is_voice =
                        matches!(rack, RackRef::Rack(id) if self.voice_patch(id).is_some());
                    if is_voice {
                        match self.workspace().rack_ui().tab {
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
            return if self.workspace().arrange().view == ArrangeView::Placements {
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
            if self.workspace().pattern_scope() == EditScope::Definition {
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
        let Some(hov) = self.hovered_context() else {
            return;
        };
        let target_tile = hov.tile.or_else(|| self.layout().find_kind(hov.deck?));
        if let Some(tile_id) = target_tile {
            self.focus_tile(tile_id);
        }
    }

    /// Non-destructively focus the hovered pane and select the hovered entity before executing
    /// a hover-first left-hand verb (preserving any active multi-selection on Pattern or Arrange).
    /// Return `None` when a stale projected hit must consume the command,
    /// preventing a fallback to an unrelated selection.
    pub(crate) fn sync_hovered_selection_for_action(&mut self) -> Option<()> {
        let Some(hov) = self.hovered_context() else {
            return Some(());
        };
        if !matches!(hov.entity, Some(HoveredEntity::Lens(_))) {
            self.focus_hovered_spot_for_action();
        }
        let Some(entity) = hov.entity else {
            return Some(());
        };
        match entity {
            HoveredEntity::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }
            | HoveredEntity::OrbitPlacement(crate::layout::MaterialOccurrence {
                lane: lane_id,
                placement: placement_id,
                song_step: start_step,
                ..
            }) => {
                if !self.has_arrange_multi_selection() {
                    self.select_arrange_placement(lane_id, placement_id, start_step);
                }
            }
            HoveredEntity::ArrangeLane { lane_id } => {
                if !self.has_arrange_multi_selection() && self.selected_lane() != Some(lane_id) {
                    self.set_arrange_cursor(Some(lane_id), self.workspace().arrange().step);
                    self.workspace_mut()
                        .set_score_inline(ScoreInlineFocus::Lane(lane_id));
                }
            }
            HoveredEntity::ArrangeSection { instance_id } => {
                if !self.has_arrange_multi_selection() {
                    if let Some((section, start)) = self
                        .doc()
                        .project()
                        .instance(instance_id)
                        .map(|visit| (visit.section, visit.start_step))
                    {
                        self.address_section(section, start);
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
                if self.selected_node() == Some(node_id) && !self.has_pattern_multi_selection() {
                    self.focus_material_voice(step, voice);
                }
            }
            HoveredEntity::PatternStep { node_id, step } => {
                if self.selected_node() == Some(node_id) && !self.has_pattern_multi_selection() {
                    self.set_cursor(step);
                }
            }
            HoveredEntity::PatternSource { node_id } => {
                if let Some(pos) = self
                    .selected_node_object()
                    .map(|n| n.body.sources())
                    .and_then(|s| s.into_iter().position(|id| id == node_id))
                {
                    self.set_source_cursor(pos);
                }
            }
            HoveredEntity::RackModule {
                rack_id,
                zone_id,
                module_id,
                panel_slot,
                patchbay_pos,
            } => {
                if self.detail() == Detail::Rack(RackRef::Rack(rack_id)) {
                    if let Some(zone) = self.active_rack_zone(rack_id).filter(|z| z.id == zone_id) {
                        if panel_slot.is_some() {
                            if let Some(index) = zone.modules.iter().position(|m| m.id == module_id)
                            {
                                self.set_rack_panel_slot(index + 1);
                            }
                        } else if patchbay_pos.is_some() {
                            let owners = self.owners();
                            owners.workspace.reveal_patchbay_module(
                                owners.doc.project(),
                                rack_id,
                                zone_id,
                                module_id,
                            );
                        }
                    }
                }
            }
            HoveredEntity::RackZone {
                rack_id, zone_id, ..
            } => {
                if self.detail() == Detail::Rack(RackRef::Rack(rack_id)) {
                    let owners = self.owners();
                    owners.workspace.select_zone(
                        owners.doc.project(),
                        rack_id,
                        crate::workspace::ZoneChoice::Id(zone_id),
                        None,
                    );
                }
            }
            HoveredEntity::RackCable {
                rack_id,
                zone_id,
                cable_id,
            } => {
                if self.detail() == Detail::Rack(RackRef::Rack(rack_id)) {
                    let owners = self.owners();
                    owners.workspace.select_patchbay_cable(
                        owners.doc.project(),
                        rack_id,
                        zone_id,
                        cable_id,
                    );
                }
            }
            HoveredEntity::ControlRow { row, .. } => {
                self.set_control_cursor(row);
            }
            HoveredEntity::Effect { device_id, .. } => {
                if let Some(pos) = self
                    .control_descriptors()
                    .iter()
                    .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == device_id))
                {
                    self.set_control_cursor(pos);
                }
            }
            HoveredEntity::BankSection { index } => {
                if let Some(section_id) = self.effective_bank_sections().get(index).copied() {
                    self.open_section_detail(section_id, false);
                }
            }
            HoveredEntity::BankSlot { lane_idx, slot_idx } => {
                self.select_bank_slot(lane_idx, slot_idx);
            }
            HoveredEntity::BankMaterial { index } => {
                self.workspace_mut()
                    .focus_bank_pane(crate::BankPane::Material);
                if let Some(id) = self.visible_nodes().get(index).map(|n| n.id) {
                    self.select_library_node(Some(id));
                }
            }
            HoveredEntity::BankPane(pane) => {
                self.workspace_mut().focus_bank_pane(pane);
            }
            HoveredEntity::MacroSlot { index, binding } => {
                let owners = self.owners();
                owners
                    .workspace
                    .focus_macro(owners.doc.project(), usize::from(index), binding);
            }
            HoveredEntity::Lens(hit) => return hit.reveal(self, hov.tile),
            HoveredEntity::TakeBar { bar_index } => {
                let max_bar = self.take_bar_count().saturating_sub(1);
                self.session_mut().move_take_cursor(bar_index.min(max_bar));
            }
            HoveredEntity::DevicesRow { row } => match self.capture().devices().tab {
                DevicesTab::Audio => {
                    self.capture_mut().select_audio_row(row);
                }
                DevicesTab::Midi => {
                    let mappings = self.effective_midi_mappings().len();
                    self.capture_mut().select_midi_row(row, mappings);
                }
            },
        }
        Some(())
    }

    pub(super) fn handle_normal_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        let repeat = key.kind == KeyEventKind::Repeat;

        if keymap::unlearns_midi(self.midi().learn_target().is_some(), key) {
            return Ok(self.unlearn_midi_target(None));
        }

        let scope = self.normal_scope();
        self.suspend_follow_for_key(key);
        if let Some(binding) = keymap::resolve_normal_binding(scope, key) {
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
                let origin = self.navigation();
                self.show_deck(layout::Deck::song(layout::DeckKind::Bank));
                self.workspace_mut()
                    .focus_bank_pane(crate::BankPane::Material);
                self.open_sheet_overlay(crate::state::ActiveOverlay::Search {
                    query: MaterialQuery::default(),
                    origin,
                });
                None
            }

            NormalVerb::FocusDeck(kind) => Some(self.open_deck(kind)),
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
            NormalVerb::OpenLeader(leader) => {
                self.open_leader_radial(leader);
                None
            }

            NormalVerb::TogglePlay => Some(self.toggle_play_or_stop_preview()),
            NormalVerb::PlayFromTarget => {
                let result = self.play_from_hovered_or_selected_target();
                self.normalize_focus();
                Some(result)
            }
            NormalVerb::ToggleSongLoop => Some(self.toggle_song_loop()),

            // ── Hover-First Left-Hand Studio Verbs ──
            // Output is a monitor. Only the Master strip owns a mute switch.
            NormalVerb::MuteOrBypass | NormalVerb::SoloTarget
                if self
                    .hovered_context()
                    .and_then(|hit| hit.deck)
                    .or_else(|| self.focused_deck_kind())
                    == Some(DeckKind::Output) =>
            {
                self.set_status("Output monitor · point at a Mixer strip or Score lane");
                Some(Ok(Outcome::default()))
            }
            NormalVerb::MuteOrBypass => self.execute_hover_mute_or_bypass(repeat),
            NormalVerb::SoloTarget => self.execute_hover_solo(),
            NormalVerb::ExactValueEntry => self.execute_hover_exact_value(),
            NormalVerb::ResetDefault => self.execute_hover_reset_default(),
            NormalVerb::RenameOrProperties => self.execute_hover_rename_or_properties(),
            NormalVerb::MidiLearn => {
                if self.midi().learn_target().is_none() {
                    let hovered = self.hovered_context().and_then(|h| h.param);
                    self.sync_hovered_selection_for_action()?;
                    if let Some(address) = hovered {
                        return Some(self.arm_midi_learn_param(address));
                    }
                }
                Some(Ok(self.toggle_midi_learn()))
            }
            NormalVerb::AuditionTarget => self.execute_hover_audition(),
            NormalVerb::DuplicateOrDerive => self.execute_hover_duplicate_or_derive(false),
            NormalVerb::DeriveTransform => self.execute_hover_duplicate_or_derive(true),
            NormalVerb::FitFrameZoom => {
                self.execute_hover_fit_frame_zoom();
                None
            }
            NormalVerb::DeleteOrClear => {
                self.sync_hovered_selection_for_action()?;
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
                    .session()
                    .performance()
                    .pending()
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
        let hovered_entity = self.hovered_context().and_then(|h| h.entity);
        if self.sync_hovered_selection_for_action().is_none() {
            return Ok(Outcome::default());
        }
        let target_step: u32 = match hovered_entity {
            Some(HoveredEntity::ArrangeStep { step }) => step,
            Some(HoveredEntity::ArrangePlacement { start_step, .. }) => start_step,
            Some(HoveredEntity::OrbitPlacement(at)) => at.song_step,
            Some(HoveredEntity::ArrangeSection { instance_id }) => self
                .doc()
                .project()
                .instance(instance_id)
                .map_or(self.workspace().arrange().step, |i| i.start_step),
            Some(HoveredEntity::TakeBar { bar_index }) => {
                self.doc().project().bar_map().bar_start(bar_index) as u32
            }
            _ if self.take_focused() => {
                self.doc()
                    .project()
                    .bar_map()
                    .bar_start(self.session().takes().cursor_bar) as u32
            }
            _ => self.workspace().arrange().step,
        };
        let max_step = self.doc().project().arrangement_steps().saturating_sub(1) as u32;
        let step = target_step.min(max_step);
        self.set_arrange_cursor(None, step);
        self.cue_song(step as usize, true)
    }

    /// The addressed lane, or the one an addressed clip plays on. Says so when `verb`
    /// needs a lane and the Score or Orbit addresses something else.
    fn addressed_lane_to(&mut self, verb: &str) -> Option<Id> {
        let lane = match self.addressed_object() {
            Some(EntityRef::Lane(id)) => Some(id),
            Some(EntityRef::Placement(id)) => self.block(id).map(|block| block.lane),
            _ => None,
        };
        if lane.is_none() {
            self.set_status(format!("Choose a placement or lane to {verb}"));
        }
        lane
    }

    fn execute_hover_mute_or_bypass(&mut self, repeat: bool) -> Option<Result<Outcome>> {
        if repeat {
            return Some(Ok(Outcome::default()));
        }
        if let Some(point) = self.mixer_point() {
            return Some(self.mute_at_mixer(point));
        }
        let hovered_entity = self.hovered_context().and_then(|h| h.entity);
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
                    return Some(
                        self.apply_rack_set_module_bypass(rack_id, zone_id, module_id, !bypassed),
                    );
                }
                let rack = RackRef::Rack(rack_id);
                return Some(self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack)));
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
                return Some(self.apply_rack_set_zone_muted(rack_id, zone_id, !muted));
            }
        }
        self.sync_hovered_selection_for_action()?;
        let scope = self.normal_scope();
        match scope {
            NormalScope::Bank if !self.bank_target_is_material() => {
                Some(self.bank_parts_toggle_mute())
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated | NormalScope::Orbit => {
                let lane = self.addressed_lane_to("mute")?;
                Some(self.set_lane_muted(lane, !self.effective_lane_muted(lane)))
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                let Detail::Effect(id) = self.detail() else {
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
                let Detail::Rack(rack) = self.detail() else {
                    return None;
                };
                Some(self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack)))
            }
            NormalScope::Mixer => {
                self.clamp_mixer_slot();
                if let MixerSlot::Insert(idx) = self.mixer_ui().slot() {
                    if let Some(device) = self.mixer_focused_insert(idx) {
                        return Some(self.toggle_effect_bypass(device));
                    }
                }
                let rack = self.selected_rack();
                Some(self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack)))
            }
            NormalScope::PatternDerived | NormalScope::GraphComposition => {
                if let Some(node) = self.selected_node_object() {
                    if matches!(node.body, NodeBody::Apply { .. }) {
                        let id = node.id;
                        let bypassed = node.body.is_bypassed();
                        return Some(self.apply_set_node_bypass(id, !bypassed));
                    }
                }
                None
            }
            NormalScope::DevicesMidi => {
                if self.midi().cursor() == crate::midi::MidiDeckRow::Pickup.index() {
                    Some(Ok(self.set_midi_pickup_choice(!self.config().midi_pickup)))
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
                    if self.workspace().rack_ui().tab == RackTab::Panel {
                        if let Some(ctrl) = self.selected_control() {
                            if let ControlTarget::Effect(device) = ctrl.target {
                                return Some(self.toggle_effect_bypass(device));
                            }
                            if matches!(ctrl.group, "OUT" | "ROUTING" | "SENDS" | "CHAIN" | "DUCK")
                            {
                                let rack = RackRef::Rack(rack_id);
                                return Some(
                                    self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack)),
                                );
                            }
                        }
                    }
                    if self.workspace().rack_ui().tab == RackTab::Zones
                        || self.workspace().rack_ui().kit_grid
                    {
                        if let Some((zone_id, muted)) = self.voice_patch(rack_id).and_then(|p| {
                            let idx = self.active_zone_index(rack_id, p);
                            p.zones.get(idx).map(|z| (z.id, z.muted))
                        }) {
                            return Some(self.apply_rack_set_zone_muted(rack_id, zone_id, !muted));
                        }
                    } else if let Some((zone_id, module_id, bypassed)) =
                        self.voice_patch(rack_id).and_then(|p| {
                            let idx = self.active_zone_index(rack_id, p);
                            let zone = p.zones.get(idx)?;
                            let mid = self.rack_ui_for(rack_id).focused_module(zone)?;
                            let m = zone.module(mid)?;
                            m.kind
                                .tag()
                                .is_bypassable()
                                .then_some((zone.id, mid, m.bypassed))
                        })
                    {
                        return Some(
                            self.apply_rack_set_module_bypass(
                                rack_id, zone_id, module_id, !bypassed,
                            ),
                        );
                    }
                }
                let rack = self.active_track_rack()?;
                Some(self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack)))
            }
            _ => {
                let rack = self.active_track_rack()?;
                Some(self.set_rack_muted(rack, !self.doc().flags().rack_muted(rack)))
            }
        }
    }

    fn execute_hover_solo(&mut self) -> Option<Result<Outcome>> {
        if let Some(point) = self.mixer_point() {
            return Some(self.solo_at_mixer(point));
        }
        let hovered_entity = self.hovered_context().and_then(|h| h.entity);
        if let Some(HoveredEntity::RackZone {
            rack_id, zone_id, ..
        }) = hovered_entity
        {
            if let Some(solo) = self
                .voice_patch(rack_id)
                .and_then(|p| p.zone(zone_id))
                .map(|z| z.solo)
            {
                return Some(self.apply_rack_set_zone_solo(rack_id, zone_id, !solo));
            }
        }
        if let Some(HoveredEntity::RackModule { rack_id, .. }) = hovered_entity {
            if self.rack(rack_id).is_some() {
                let rack = RackRef::Rack(rack_id);
                return Some(self.set_rack_solo(rack, !self.doc().flags().rack_solo(rack)));
            }
        }
        self.sync_hovered_selection_for_action()?;
        let scope = self.normal_scope();
        match scope {
            NormalScope::Bank if !self.bank_target_is_material() => {
                Some(self.bank_parts_toggle_solo())
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated | NormalScope::Orbit => {
                let lane = self.addressed_lane_to("solo")?;
                Some(self.set_lane_solo(lane, !self.effective_lane_solo(lane)))
            }
            NormalScope::Mixer => {
                let rack = self.selected_rack();
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.set_rack_solo(rack, !self.doc().flags().rack_solo(rack)))
            }
            NormalScope::DetailRackBus => {
                let Detail::Rack(rack) = self.detail() else {
                    return None;
                };
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.set_rack_solo(rack, !self.doc().flags().rack_solo(rack)))
            }
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                if let Some(rack_id) = self.detail_voice_rack_id() {
                    if self.workspace().rack_ui().tab == RackTab::Zones
                        || self.workspace().rack_ui().kit_grid
                    {
                        if let Some((zone_id, solo)) = self.voice_patch(rack_id).and_then(|p| {
                            let idx = self.active_zone_index(rack_id, p);
                            p.zones.get(idx).map(|z| (z.id, z.solo))
                        }) {
                            return Some(self.apply_rack_set_zone_solo(rack_id, zone_id, !solo));
                        }
                    }
                }
                let rack = self.active_track_rack()?;
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.set_rack_solo(rack, !self.doc().flags().rack_solo(rack)))
            }
            _ => {
                let rack = self.active_track_rack()?;
                if rack == RackRef::Master {
                    return None;
                }
                Some(self.set_rack_solo(rack, !self.doc().flags().rack_solo(rack)))
            }
        }
    }

    fn execute_hover_exact_value(&mut self) -> Option<Result<Outcome>> {
        let hovered_param = self.hovered_context().and_then(|h| h.param);
        self.sync_hovered_selection_for_action()?;

        if let Some(address) = hovered_param {
            if let ParamRef::Effect {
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
            NormalScope::Macros => Some(self.activate_macro_focused()),
            NormalScope::PatternValues => Some(self.begin_value_input()),
            NormalScope::PatternNotes => {
                if let Some(node_id) = self.selected_node() {
                    if self
                        .notes_at_step_for_edit(self.cursor())
                        .is_ok_and(|ev| !ev.is_empty())
                    {
                        return Some(self.begin_note_sculpt_value_input(
                            node_id,
                            self.cursor(),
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
                Some(match self.addressed_object()? {
                    EntityRef::Placement(id) => {
                        self.begin_placement_start_value_input(id, String::new())
                    }
                    object => self.request_rename_entity(object),
                })
            }
            NormalScope::Sample => Some(
                self.begin_sample_toolbar_value_input(self.workspace().sample().toolbar_field()),
            ),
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
        let hovered_param = self.hovered_context().and_then(|h| h.param);
        self.sync_hovered_selection_for_action()?;

        if let Some(address) = hovered_param {
            return Some(self.reset_param_default(address));
        }

        let scope = self.normal_scope();
        match scope {
            NormalScope::Mixer => {
                self.clamp_mixer_slot();
                match self.mixer_ui().slot() {
                    MixerSlot::Fader => Some(self.reset_param_default(ParamRef::Out {
                        rack: self.selected_rack(),
                        param: OutParam::Gain,
                    })),
                    MixerSlot::Pan => Some(self.reset_param_default(ParamRef::Out {
                        rack: self.selected_rack(),
                        param: OutParam::Pan,
                    })),
                    MixerSlot::Send(idx) => {
                        let (rack_id, target) = self.mixer_focused_send(idx)?;
                        Some(self.reset_param_default(ParamRef::Send {
                            rack: RackRef::Rack(rack_id),
                            target,
                        }))
                    }
                    MixerSlot::Insert(idx) => {
                        let device = self.mixer_focused_insert(idx)?;
                        Some(self.apply_set_effect_bypass(device, false))
                    }
                    MixerSlot::Duck(idx) => {
                        let id = self.mixer_focused_duck(idx)?;
                        let mut duck = self
                            .doc()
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
                        let RackRef::Rack(id) = self.selected_rack() else {
                            return None;
                        };
                        Some(self.apply_set_rack_output(id, RackRef::Master))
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
                if matches!(self.workspace().pattern_scope(), EditScope::Placement(_))
                    || self
                        .selected_node()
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
        self.sync_hovered_selection_for_action()?;
        let hovered = match self.hovered_context().and_then(|h| h.entity) {
            Some(HoveredEntity::RackZone {
                rack_id, zone_id, ..
            }) => Some(EntityRef::Zone {
                rack: rack_id,
                zone: zone_id,
            }),
            Some(HoveredEntity::RackModule {
                rack_id,
                zone_id,
                module_id,
                ..
            }) => Some(EntityRef::Module {
                rack: rack_id,
                zone: zone_id,
                module: module_id,
            }),
            Some(HoveredEntity::Effect { device_id, .. }) => Some(EntityRef::Effect(device_id)),
            Some(HoveredEntity::MacroSlot { index, .. }) => Some(EntityRef::Macro(index)),
            Some(HoveredEntity::PatternSource { node_id }) => Some(EntityRef::Node(node_id)),
            Some(HoveredEntity::BankMaterial { index }) => self
                .visible_nodes()
                .get(index)
                .map(|node| EntityRef::Node(node.id)),
            _ => None,
        };
        if let Some(entity) = hovered {
            return Some(self.begin_rename_entity(entity));
        }
        let scope = self.normal_scope();
        match scope {
            NormalScope::DetailRackPanel
            | NormalScope::DetailRackPatchbay
            | NormalScope::DetailRackZones => {
                let id = self.detail_voice_rack_id()?;
                Some(self.rename_focused_rack_item(id))
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                let Detail::Effect(id) = self.detail() else {
                    return None;
                };
                Some(self.begin_rename_entity(EntityRef::Effect(id)))
            }
            NormalScope::DetailRackBus => Some(self.rename_bus_rack_target()),
            NormalScope::Mixer => Some(self.rename_mixer_target()),
            NormalScope::Macros => {
                let slot = self.macro_ui().slot();
                Some(self.begin_rename_entity(EntityRef::Macro(slot)))
            }
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.begin_rename_active_slice(inst, zone, module))
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                let object = self.addressed_object()?;
                Some(self.request_rename_entity(object))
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
            NormalScope::DevicesAudio => Some(self.apply_rescan_audio()),
            NormalScope::DevicesMidi => Some(Ok(self.rescan_midi_ports())),
            _ => {
                self.open_song_properties(song_props::SongPropRow::Title, false);
                Some(Ok(Outcome::default()))
            }
        }
    }

    fn execute_hover_audition(&mut self) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action()?;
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
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated | NormalScope::Orbit => {
                if let Some(EntityRef::Placement(id)) = self.addressed_object() {
                    return Some(self.placement_audition(id));
                }
                let lane = self.addressed_lane_to("audition")?;
                Some(self.lane_audition(lane))
            }
            _ => {
                let rack_id = self.active_voice_rack_id()?;
                Some(self.audition_rack_preview(rack_id))
            }
        }
    }

    fn execute_hover_duplicate_or_derive(&mut self, derive: bool) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action()?;
        let scope = self.normal_scope();
        match scope {
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if !derive && self.arrange_selection().has_placements() {
                    return Some(self.duplicate_arrange_multi_selection());
                }
                let Some(EntityRef::Placement(id)) = self.addressed_object() else {
                    self.set_status("Choose a placement to duplicate");
                    return None;
                };
                Some(self.duplicate_placement_to(id, None, None))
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
                    Some(self.begin_authoring(Draft::derive(self.selected_node())))
                } else {
                    Some(self.fork_selected_node())
                }
            }
            NormalScope::Bank if self.bank_target_is_material() => {
                if derive {
                    Some(self.begin_authoring(Draft::derive(self.selected_node())))
                } else {
                    Some(self.fork_selected_node())
                }
            }
            NormalScope::DetailRackZones => {
                let id = self.detail_voice_rack_id()?;
                Some(self.apply_zone_duplicate(Some(id), None))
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
        if let Some(target) = self.mixer_point() {
            if let Some(tile) = target.tile {
                self.fit_mixer(tile);
            }
            return;
        }
        self.focus_hovered_spot_for_action();
        match self.focused_deck_kind() {
            Some(deck @ (layout::DeckKind::Arrange | layout::DeckKind::Pattern)) => {
                self.fit_time_view(deck)
            }
            Some(
                deck @ (layout::DeckKind::Rack
                | layout::DeckKind::Sample
                | layout::DeckKind::Graph
                | layout::DeckKind::Macros),
            ) => self.reset_deck_zoom(deck),
            Some(layout::DeckKind::Mixer) => self.fit_mixer(self.layout().focus()),
            Some(layout::DeckKind::Bank) => {
                self.workspace_mut().reset_bank_pan();
                self.reset_deck_zoom(layout::DeckKind::Bank);
            }
            _ => {
                self.set_status("Zoom fit · 100%");
            }
        }
    }

    fn execute_hover_delete_container(&mut self) -> Option<Result<Outcome>> {
        self.sync_hovered_selection_for_action()?;
        let scope = self.normal_scope();
        match scope {
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                let object = self.addressed_object()?;
                Some(self.request_delete_container(object))
            }
            NormalScope::PatternNotes
            | NormalScope::PatternValues
            | NormalScope::PatternRhythm
            | NormalScope::PatternDerived
            | NormalScope::PatternGenerator => {
                let id = self.selected_node()?;
                Some(self.request_delete_node(id))
            }
            NormalScope::Bank => {
                if self.bank_target_is_material() {
                    let id = self.selected_node()?;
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
                let Detail::Effect(id) = self.detail() else {
                    return None;
                };
                Some(self.request_delete_effect(id))
            }
            NormalScope::Take => Some(self.request_discard_take()),
            NormalScope::Macros => {
                let slot = self.macro_ui().slot();
                Some(self.apply_clear_macro(slot))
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
        self.sync_hovered_selection_for_action()?;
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
                let rack = match self.detail() {
                    Detail::Rack(r) if self.deck_focused() => r,
                    _ => self.selected_rack(),
                };
                Some(self.open_mixer_add_picker(rack))
            }
            NormalScope::Bank if !self.bank_target_is_material() => Some(self.bank_parts_add()),
            NormalScope::Bank => {
                let origin = self
                    .hovered_context()
                    .map_or(RadialOrigin::Keyboard, |hover| RadialOrigin::Pointer {
                        x: hover.cursor_pos[0],
                        y: hover.cursor_pos[1],
                    });
                self.open_radial(RadialTarget::NewMaterial { tile: None }, origin);
                Some(Ok(Outcome::default()))
            }
            NormalScope::ArrangePlacements if self.doc().project().lanes.is_empty() => {
                Some(self.quick_add_lane())
            }
            NormalScope::Macros => {
                self.clamp_macro_binding_cursor();
                let slot = self.macro_ui().slot();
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
        self.sync_hovered_selection_for_action()?;
        let scope = self.normal_scope();
        match scope {
            NormalScope::Take => Some(self.keep_take_selection()),
            NormalScope::GraphSignal | NormalScope::GraphComposition => {
                let target = self.focused_graph_entity()?;
                Some(self.open_graph_target(target))
            }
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
        self.apply_set_effect_bypass(device, bypassed)
    }

    pub(super) fn edit_selected_node(&mut self) -> Result<Outcome> {
        if self.focused_deck_kind() == Some(DeckKind::Pattern) {
            self.workspace()
                .material_state()
                .edit_scope
                .ensure_stage_editable()?;
        }
        let id = self.selected_node().context("Select a node to edit")?;
        self.begin_authoring(Draft::edit(self.doc().project(), id)?)
    }

    pub(crate) fn freeze_selected_node(&mut self) -> Result<Outcome> {
        let id = self.selected_node().context("Select a node to freeze")?;
        let node = self.node(id).context("Node missing")?;
        if matches!(
            node.body,
            NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. }
        ) {
            self.set_status(format!("Node '{}' is already literal", node.display_name()));
            return Ok(Outcome::default());
        }
        self.begin_workflow(WorkflowKind::FreezeNode(id))
    }

    fn fork_selected_node(&mut self) -> Result<Outcome> {
        let id = self.selected_node().context("Select a node to fork")?;
        let source = self.node(id).context("Node missing")?;
        let name = source.name_str().map(|orig| {
            crate::unique_name_in(
                &format!("{orig} fork"),
                self.doc().project().nodes.iter().filter_map(Node::name_str),
            )
        });
        self.apply_fork_node(id, name, None)
    }

    pub(super) fn audition_selected_node(&mut self) -> Result<Outcome> {
        if self.is_any_auditioning() {
            return self.stop_audition();
        }
        self.start_audition(self.selected_node().context("Select a note node")?, None)
    }

    pub(crate) fn lane_audition(&mut self, lane_id: Id) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        let rack_id = lane.rack;
        let node = self
            .selected_placement()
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

    fn rename_mixer_target(&mut self) -> Result<Outcome> {
        self.clamp_mixer_slot();
        match self.mixer_ui().slot() {
            MixerSlot::Insert(idx) => {
                if let Some(device) = self.mixer_focused_insert(idx) {
                    return self.begin_rename_entity(EntityRef::Effect(device));
                }
            }
            MixerSlot::Duck(idx) => {
                if let Some(id) = self.mixer_focused_duck(idx) {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
            }
            _ => {}
        }
        let RackRef::Rack(id) = self.selected_rack() else {
            bail!("Master Rack cannot be renamed");
        };
        self.begin_rename_entity(EntityRef::Rack(RackRef::Rack(id)))
    }

    fn rename_bus_rack_target(&mut self) -> Result<Outcome> {
        if let Some(rack) = self.detail_rack() {
            if let RackChainFocus::Modulator(modulator) = self.rack_chain_focus(rack) {
                return self.begin_rename_entity(EntityRef::RackMod { rack, modulator });
            }
        }
        if let Some(ctrl) = self
            .control_descriptors()
            .get(self.workspace().control_cursor())
        {
            match ctrl.target {
                ControlTarget::Effect(device) => {
                    return self.begin_rename_entity(EntityRef::Effect(device));
                }
                ControlTarget::Duck(id)
                | ControlTarget::DuckDepth(id)
                | ControlTarget::DuckRecovery(id) => {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
                _ => {}
            }
        }
        let Detail::Rack(RackRef::Rack(id)) = self.detail() else {
            bail!("Master Rack cannot be renamed");
        };
        self.begin_rename_entity(EntityRef::Rack(RackRef::Rack(id)))
    }

    fn delete_focused_rack(&mut self) -> Result<Outcome> {
        let rack = match self.detail() {
            Detail::Rack(r) if self.deck_focused() => r,
            _ => self.selected_rack(),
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
                    let id = self.selected_node()?;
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
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                self.set_status(
                    self.delete_container_status("Choose Bypass to silence this effect", "effect"),
                );
                Some(Ok(Outcome::default()))
            }
            NormalScope::DetailRackBus => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                if let Some(ctrl) = self
                    .control_descriptors()
                    .get(self.workspace().control_cursor())
                    .cloned()
                {
                    match ctrl.target {
                        ControlTarget::Effect(device) => {
                            return Some(self.apply_delete_effect(device));
                        }
                        ControlTarget::Param(ParamRef::Send {
                            rack: RackRef::Rack(rack_id),
                            target,
                        }) => {
                            return Some(self.apply_set_rack_send(rack_id, target, None));
                        }
                        ControlTarget::Duck(id)
                        | ControlTarget::DuckDepth(id)
                        | ControlTarget::DuckRecovery(id) => {
                            return Some(self.apply_delete_duck(id));
                        }
                        _ => {}
                    }
                }
                None
            }
            NormalScope::Mixer => {
                self.clamp_mixer_slot();
                match self.mixer_ui().slot() {
                    MixerSlot::Insert(idx) => {
                        if let Some(device) = self.mixer_focused_insert(idx) {
                            let res = self.apply_delete_effect(device);
                            self.clamp_mixer_slot();
                            return Some(res);
                        }
                    }
                    MixerSlot::Send(idx) => {
                        if let Some((rack_id, target)) = self.mixer_focused_send(idx) {
                            let res = self.apply_set_rack_send(rack_id, target, None);
                            self.clamp_mixer_slot();
                            return Some(res);
                        }
                    }
                    MixerSlot::Duck(idx) => {
                        if let Some(id) = self.mixer_focused_duck(idx) {
                            let res = self.apply_delete_duck(id);
                            self.clamp_mixer_slot();
                            return Some(res);
                        }
                    }
                    MixerSlot::Fader | MixerSlot::Pan | MixerSlot::Output => {
                        self.set_status(self.delete_container_status(
                            "Select an insert, send or duck to remove it",
                            "rack",
                        ));
                    }
                }
                Some(Ok(Outcome::default()))
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                if self.arrange_selection().has_placements() {
                    return Some(self.delete_arrange_multi_selection());
                }
                let object = self.addressed_object()?;
                let (lane, container) = match object {
                    EntityRef::Placement(id) => (Some(self.block(id)?.lane), "lane"),
                    EntityRef::Lane(id) => (Some(id), "lane"),
                    EntityRef::Section(_) => (None, "section"),
                    _ => return None,
                };
                if let Some(lane) = lane {
                    let live = self.session().performance();
                    if live.lane_state(lane).is_some()
                        || live.pending_for_lane(lane).next().is_some()
                        || self.staged_launch_on_lane(lane).is_some()
                    {
                        return Some(self.release_lane(lane, None));
                    }
                }
                if let EntityRef::Placement(id) = object {
                    return Some(self.delete_placement(id));
                }
                self.set_status(
                    self.delete_container_status("No placement here to remove", container),
                );
                Some(Ok(Outcome::default()))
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
                self.set_status("Derived node · choose a source to edit");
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
    use std::collections::HashSet;

    #[test]
    fn rename_prefers_the_hovered_lane_to_the_section_at_the_cursor() {
        let mut app = App::new_in_memory(Project::demo(), "rename.json".into()).unwrap();
        app.open_deck(DeckKind::Arrange).unwrap();
        let lane_id = app.project().lanes[0].id;
        let sections = app.project().sections.clone();
        app.set_hovered_context(Some(crate::pointer::HoveredContext {
            cursor_pos: [0.0, 0.0],
            tile: app.layout().find_kind(DeckKind::Arrange),
            deck: Some(DeckKind::Arrange),
            entity: Some(HoveredEntity::ArrangeLane { lane_id }),
            param: None,
            radial_target: None,
        }));
        app.press_keys(["r"]).unwrap();
        assert_eq!(app.value_input_view().unwrap().title, "RENAME · Lane");
        app.press_keys([KeyStep::text("Lead take"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.lane(lane_id).unwrap().name, "Lead take");
        assert_eq!(app.project().sections, sections);
    }

    /// A song with a four-bar Verse. The first lane plays a phrase written in the Verse.
    /// The second plays the same phrase, written on the song.
    fn verse_song() -> (App, Id, [Id; 2], [Id; 2]) {
        let mut project = Project::demo();
        let phrase = project
            .nodes
            .iter()
            .find(|node| matches!(node.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        project.sections.clear();
        project.instances.clear();
        for lane in &mut project.lanes {
            lane.placements.clear();
        }
        let lanes = [project.lanes[0].id, project.lanes[1].id];
        let mut app = App::new_in_memory(project, "verse.json".into()).unwrap();
        let place = |app: &mut App, lane: Id| {
            app.apply(Action::PlaceNode {
                lane,
                node: phrase,
                start_step: 0,
                length_steps: 64,
                phase: PhaseMode::Song,
                offset_steps: 0,
                context: ContextMode::default(),
                voice: VoiceSlots::default(),
            })
            .unwrap();
            app.project().sheets().at(lane, 0).unwrap().id()
        };
        place(&mut app, lanes[0]);
        app.apply(Action::CreateSection {
            name: "Verse".into(),
            start_step: 0,
            length_steps: 64,
        })
        .unwrap();
        let verse = app.project().sections[0].id;
        app.capture_section(verse, Some(0)).unwrap();
        let in_verse = app.project().sheets().at(lanes[0], 0).unwrap().id();
        let on_song = place(&mut app, lanes[1]);
        assert!(app.block(in_verse).unwrap().home.instance().is_some());
        assert!(app.block(on_song).unwrap().home.instance().is_none());
        app.open_deck(DeckKind::Arrange).unwrap();
        (app, verse, lanes, [in_verse, on_song])
    }

    fn click(app: &mut App, op: crate::pointer::ScoreOp) {
        app.apply_pointer_op(op).unwrap();
    }

    fn click_clip(app: &mut App, lane_id: Id, placement_id: Id) {
        click(
            app,
            crate::pointer::ScoreOp::SelectArrangePlacement {
                lane_id,
                placement_id,
                start_step: 0,
            },
        );
    }

    #[test]
    fn a_clicked_lane_is_what_every_score_verb_addresses() {
        let (mut app, _, lanes, clips) = verse_song();
        click(
            &mut app,
            crate::pointer::ScoreOp::SelectArrangeLane { lane_id: lanes[0] },
        );
        assert!(matches!(
            app.radial_target_from_hover_or_focus().0,
            crate::radial::RadialTarget::ArrangeLane { lane_id } if lane_id == lanes[0]
        ));

        app.press_keys(["x"]).unwrap();
        assert!(app.block(clips[0]).is_some());
        assert!(
            app.status().contains("deletes the lane"),
            "{}",
            app.status()
        );

        app.press_keys(["r"]).unwrap();
        assert_eq!(app.value_input_view().unwrap().title, "RENAME · Lane");
        app.press_keys(["Esc", "X"]).unwrap();
        assert_eq!(app.confirm_prompt().unwrap().0, "DELETE LANE");
    }

    #[test]
    fn a_clicked_section_is_what_every_score_verb_addresses() {
        let (mut app, verse, _, clips) = verse_song();
        let visit = app.project().instances_of(verse)[0].id;
        click(
            &mut app,
            crate::pointer::ScoreOp::SelectArrangeSection { instance_id: visit },
        );
        assert!(app.selected_placement().is_some(), "a clip plays here too");
        assert!(matches!(
            app.radial_target_from_hover_or_focus().0,
            crate::radial::RadialTarget::ArrangeSection { instance_id } if instance_id == visit
        ));

        app.press_keys(["x"]).unwrap();
        assert!(app.block(clips[0]).is_some());
        assert!(
            app.status().contains("deletes the section"),
            "{}",
            app.status()
        );

        app.press_keys(["r"]).unwrap();
        assert_eq!(app.authoring_view().unwrap().title, "EDIT SECTION");
        app.press_keys(["Esc", "X", "y"]).unwrap();
        assert!(app.project().section(verse).is_none());

        app.press_keys(["X"]).unwrap();
        assert_eq!(app.confirm_prompt().unwrap().0, "DELETE LANE");
    }

    #[test]
    fn lane_and_clip_verbs_leave_the_music_alone_when_a_section_is_addressed() {
        let (mut app, verse, lanes, _) = verse_song();
        let instance_id = app.project().instances_of(verse)[0].id;
        click(
            &mut app,
            crate::pointer::ScoreOp::SelectArrangeSection { instance_id },
        );
        let (project, flags) = (app.project().clone(), app.flags().clone());
        for (key, verb) in [
            ("w", "mute"),
            ("s", "solo"),
            ("a", "audition"),
            ("d", "duplicate"),
        ] {
            app.press_keys([key]).unwrap();
            assert!(app.status().contains(verb), "{key}: {}", app.status());
            assert_eq!(app.project(), &project, "{key}");
            assert_eq!(app.flags(), &flags, "{key}");
            assert!(!app.is_any_auditioning(), "{key}");
        }

        click(
            &mut app,
            crate::pointer::ScoreOp::SelectArrangeLane { lane_id: lanes[1] },
        );
        app.press_keys(["w"]).unwrap();
        assert!(app.effective_lane_muted(lanes[1]));
        assert!(!app.effective_lane_muted(lanes[0]));
    }

    #[test]
    fn deleting_the_container_of_a_clip_names_what_owns_it() {
        let (mut app, _, lanes, clips) = verse_song();
        for (lane, clip, title) in [
            (lanes[0], clips[0], "DELETE SECTION"),
            (lanes[1], clips[1], "DELETE LANE"),
        ] {
            click_clip(&mut app, lane, clip);
            app.press_keys(["X"]).unwrap();
            assert_eq!(app.confirm_prompt().unwrap().0, title);
            app.press_keys(["Esc"]).unwrap();
            assert!(app.block(clip).is_some());
        }
        click_clip(&mut app, lanes[1], clips[1]);
        app.press_keys(["x"]).unwrap();
        assert!(app.block(clips[1]).is_none());
        assert!(app.block(clips[0]).is_some());
    }

    #[test]
    fn renaming_a_clip_renames_its_phrase_and_says_how_many_uses_share_it() {
        let (mut app, _, lanes, clips) = verse_song();
        let phrase = app.block(clips[0]).unwrap().as_play().unwrap().node;
        let uses = app.project().pointer_counts()[&phrase];
        assert!(uses > 1);
        click_clip(&mut app, lanes[0], clips[0]);
        app.press_keys(["r"]).unwrap();
        let entry = app.value_input_view().unwrap();
        assert!(
            entry.subtitle.contains(&format!("{uses} uses")),
            "{}",
            entry.subtitle
        );
        app.press_keys([KeyStep::text("Hook"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.project().node_name(phrase), "Hook");
        for clip in clips {
            assert_eq!(app.block(clip).unwrap().as_play().unwrap().node, phrase);
        }
    }

    #[test]
    fn learn_key_prefers_the_hovered_parameter_and_rejects_key_repeat() {
        let mut app = App::new_in_memory(Project::demo(), "learn.json".into()).unwrap();
        let hovered = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        app.set_hovered_context(Some(crate::pointer::HoveredContext {
            cursor_pos: [0.0, 0.0],
            tile: None,
            deck: None,
            entity: None,
            param: Some(hovered),
            radial_target: None,
        }));
        app.press_keys(["m"]).unwrap();
        assert!(app.is_param_learning(hovered));
        let mut repeat = KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE);
        repeat.kind = KeyEventKind::Repeat;
        app.handle_key(repeat).unwrap();
        assert!(app.is_param_learning(hovered));
        app.press_keys(["M"]).unwrap();
        assert!(app.midi().learn_target().is_none());

        app.set_hovered_context(None);
        app.open_deck(DeckKind::Macros).unwrap();
        app.press_keys(["m"]).unwrap();
        assert!(app.is_macro_learning(0));
        app.press_keys(["Esc"]).unwrap();
        assert!(app.midi().learn_target().is_none());
    }

    #[test]
    fn midi_record_palette_action_is_independent_of_audio_and_take_recording() {
        let mut app = App::new_in_memory(Project::demo(), "midi-record.json".into()).unwrap();
        let armed = app.session().takes().armed;
        for expected in [true, false] {
            app.open_palette_view("Toggle MIDI Note + CC Recording");
            app.press_keys(["Enter"]).unwrap();
            assert_eq!(app.midi().recording(), expected);
            assert_eq!(app.session().takes().armed, armed);
            assert!(!app.capture().recording().is_active());
        }
    }

    #[test]
    fn normal_scope_classifies_all_27_scopes_cleanly() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("scopes.json")).unwrap();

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
        let scope_val = app.selected_node().unwrap();
        app.apply(Action::CreateNode {
            name: Some("ScopeRhy".into()),
            body: NodeBody::Rhythm {
                steps: (0..16).map(|i| i % 2 == 0).collect(),
            },
        })
        .unwrap();
        let scope_rhy = app.selected_node().unwrap();
        app.apply(Action::CreateNode {
            name: Some("ScopeEuc".into()),
            body: NodeBody::Euclidean {
                pulses: 5,
                steps: 16,
                rotation: 0,
            },
        })
        .unwrap();
        let scope_euc = app.selected_node().unwrap();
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
        let _section_instance_id = app.project().instances[0].id;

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
        app.workspace_mut()
            .set_score_view(ArrangeView::Placements, None);
        record(&app, NormalScope::ArrangePlacements);
        app.workspace_mut()
            .set_score_view(ArrangeView::Overview, None);
        record(&app, NormalScope::ArrangeEvaluated);
        app.workspace_mut()
            .set_score_view(ArrangeView::Placements, None);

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
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Bank))
            .unwrap();
        record(&app, NormalScope::Bank);

        // 11. Take
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Take))
            .unwrap();
        record(&app, NormalScope::Take);

        // 12-13. GraphSignal & GraphComposition
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Graph))
            .unwrap();
        app.set_graph_mode(GraphMode::Signal);
        record(&app, NormalScope::GraphSignal);
        app.set_graph_mode(GraphMode::Composition);
        record(&app, NormalScope::GraphComposition);

        // 14. Sample
        app.open_rack(RackRef::Rack(scope_kit)).unwrap();
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Sample))
            .unwrap();
        record(&app, NormalScope::Sample);

        // 15. Macros
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Macros))
            .unwrap();
        record(&app, NormalScope::Macros);

        // 16-17. DevicesAudio & DevicesMidi
        app.open_devices_deck(DevicesTab::Audio);
        record(&app, NormalScope::DevicesAudio);
        app.open_devices_deck(DevicesTab::Midi);
        record(&app, NormalScope::DevicesMidi);

        // 18. DetailRackBus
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
            .find(|r| r.is_voice())
            .unwrap()
            .id;
        app.open_rack(RackRef::Rack(voice_rack_id)).unwrap();
        app.set_rack_tab(RackTab::Panel);
        record(&app, NormalScope::DetailRackPanel);
        app.set_rack_tab(RackTab::Patchbay);
        record(&app, NormalScope::DetailRackPatchbay);
        app.set_rack_tab(RackTab::Zones);
        record(&app, NormalScope::DetailRackZones);

        // Orbit Lens (opened by activating a section)
        let first_inst = app.project().instances[0].id;
        app.open_section_detail(first_inst, true);
        record(&app, NormalScope::Orbit);

        // Global (Output monitor)
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Output))
            .unwrap();
        record(&app, NormalScope::Global);

        assert_eq!(
            observed.len(),
            NormalScope::ALL.len(),
            "Every single NormalScope must be reachable; missing: {:?}",
            NormalScope::ALL
                .iter()
                .filter(|s| !observed.contains(s))
                .collect::<Vec<_>>()
        );
    }
}
