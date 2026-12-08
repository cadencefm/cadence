//! `Mode::Edit` key dispatch driven by the declarative [`crate::keymap::EDIT_BINDINGS`] table.
//!
//! Entered via `e` on any editable deck and exited via `Esc`. Home-row `h/j/k/l` (`H/J/K/L`
//! coarse) sculpt parameters, notes, values, placements, cables, and samples directly without
//! `Alt` modifiers, while `Space` (play/pause), `u`/`U` (undo/redo), and the `Alt` live layer
//! remain active.
use super::*;
use crate::commands::{self as keymap, EditVerb, MacrosEditKey, NormalScope};

impl App {
    /// Enter `Mode::Edit` from `Mode::Normal` (or open the scope's dedicated editor).
    pub(crate) fn enter_edit_mode(&mut self, scope: NormalScope) -> Result<Outcome> {
        match scope {
            NormalScope::GraphSignal => return self.edit_signal_graph_cable(),
            NormalScope::ArrangeEvaluated => {
                self.status =
                    "Evaluated view is read-only · vp switches to Placements to edit".into();
                return Ok(Outcome::default());
            }
            NormalScope::BankMaterial => {
                self.status = "Bank Material · Enter opens node · r edits definition".into();
                return Ok(Outcome::default());
            }
            NormalScope::Take => {
                self.status = "Take deck · v marks range · Enter keeps range".into();
                return Ok(Outcome::default());
            }
            NormalScope::Global => {
                self.status = "Focus an editable deck first".into();
                return Ok(Outcome::default());
            }
            _ => {}
        }
        if scope == NormalScope::DetailInstrumentPatchbay {
            if let Detail::Instrument(inst_id) = self.detail {
                if self.rack_ui.patchbay_cable_id.is_none() {
                    self.cycle_patchbay_cable(inst_id, 1);
                }
            }
        }
        self.input.count = None;
        self.input.workspace_mode = crate::state::WorkspaceMode::Edit;
        if scope == NormalScope::PatternNotes {
            self.view_state.pattern_compose.active = true;
            self.view_state.pattern_compose.tuplet_split_prompt = false;
        }
        self.status = match scope {
            NormalScope::ArrangePlacements => {
                "EDIT Arrange · h/l move · j/k lane · ,/. resize · s silence · o/c/D sec · w wrap · Esc normal".into()
            }
            NormalScope::DetailLane => {
                "EDIT Lane · h/l adjust (H/L coarse) · j/k row · J/K reorder chain · b bypass · Enter exact · Esc normal".into()
            }
            NormalScope::DetailPlacement => {
                "EDIT Placement · h/l adjust (H/L coarse) · j/k row · J/K reorder chain · b bypass · Enter exact · Esc normal".into()
            }
            NormalScope::PatternNotes => {
                "COMPOSE Notes · uiopymnbr write · 1..4 dur · . dot · /2..5 split · = tie · c chord · P/L/R triad · j/k pitch · Esc normal"
                    .into()
            }
            NormalScope::PatternValues => {
                "EDIT Values · j/k value · h/l slide · m mode · w/b point · Esc normal".into()
            }
            NormalScope::PatternRhythm => {
                "EDIT Rhythm · h/l step · j/k/Enter toggle hit · w/b hit · Esc normal".into()
            }
            NormalScope::PatternDerived | NormalScope::PatternGenerator => {
                "EDIT Pattern · h/l parameter (H/L coarse) · r edit · Esc normal".into()
            }
            NormalScope::GraphComposition => {
                "EDIT Composition · h/l parameter · j/k node · d/x transform · Esc normal".into()
            }
            NormalScope::DetailInstrumentPatchbay => {
                "EDIT Patchbay · h/l cable amt · j/k cable · c patch · x cut · Bksp reset · Esc normal"
                    .into()
            }
            NormalScope::BankLaunch => {
                "EDIT Bank · j/k reorder lane · Esc normal".into()
            }
            NormalScope::Sample => {
                "EDIT Sample · h/l adjust · j/k ctrl · [/] crop · {/} loop · s split · Esc normal"
                    .into()
            }
            NormalScope::Mixer => {
                "MIX Console · h/l strip · k/j fader (K/J coarse) · [/] chip · 0/Bksp unity · =/Enter exact · Esc normal"
                    .into()
            }
            NormalScope::Macros => {
                "MIX Macros · h/l macro · k/j dial (K/J coarse) · [/] binding · 0/Bksp reset · =/Enter exact · Esc normal"
                    .into()
            }
            NormalScope::DetailInstrumentPanel => {
                "SCULPT Panel · h/l param pill · k/j adjust (K/J coarse) · [/] module · 0/Bksp reset · =/Enter exact · Esc normal"
                    .into()
            }
            NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                "SCULPT Effect · h/l param pill · k/j adjust (K/J coarse) · 0/Bksp reset · =/Enter exact · m bypass · Esc normal"
                    .into()
            }
            _ => {
                "EDIT · h/l adjust (H/L coarse) · j/k row · J/K reorder · Enter exact · Bksp reset · Esc normal"
                    .into()
            }
        };
        Ok(Outcome::default())
    }

    pub(super) fn handle_edit_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        let scope = self.normal_scope();
        if !scope.supports_edit_mode() {
            self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
            return Ok(Outcome::default());
        }
        let repeat = key.kind == KeyEventKind::Repeat;
        if scope == NormalScope::PatternNotes && self.view_state.pattern_compose.tuplet_split_prompt
        {
            if repeat {
                return Ok(Outcome::default());
            }
            return match key.code {
                KeyCode::Char('/') => Ok(self.toggle_tuplet_split_prompt()),
                KeyCode::Char(ch @ '2'..='5') => self.apply_phrase_tuplet_split(ch as u8 - b'0'),
                _ => {
                    self.view_state.pattern_compose.tuplet_split_prompt = false;
                    self.status = "Cancelled tuplet split".into();
                    Ok(Outcome::default())
                }
            };
        }
        if scope != NormalScope::PatternNotes && self.count_digit(key) {
            return Ok(Outcome::default());
        }
        let count = self.input.count.take().unwrap_or(1);

        if self.midi.learn.is_some()
            && !repeat
            && matches!(key.code, KeyCode::Char('x') | KeyCode::Backspace)
        {
            return Ok(self.unlearn_midi_target(None));
        }

        self.suspend_follow_for_key(key);
        if let Some(binding) = keymap::resolve_edit_binding(scope, key.code) {
            if repeat && !binding.repeatable {
                return Ok(Outcome::default());
            }
            if let Some(result) = self.execute_edit_verb(scope, binding.verb, count, repeat) {
                return result;
            }
        }
        self.normalize_focus();
        Ok(Outcome::default())
    }

    fn execute_edit_verb(
        &mut self,
        scope: NormalScope,
        verb: EditVerb,
        count: usize,
        repeat: bool,
    ) -> Option<Result<Outcome>> {
        match verb {
            // --- Global inside Edit ---
            EditVerb::TogglePlay => Some(self.toggle_play_or_stop_preview()),
            EditVerb::UndoOrPopStaged => {
                if self.staging.as_ref().is_some_and(|s| !s.is_empty()) {
                    Some(self.pop_staged())
                } else {
                    Some(self.apply(Action::Undo))
                }
            }
            EditVerb::Redo => Some(self.apply(Action::Redo)),
            EditVerb::OpenRadial => Some(self.open_radial_from_focus()),
            EditVerb::RepeatLast => Some(self.repeat_last()),
            EditVerb::ToggleFromHere => {
                self.from_here = !self.from_here;
                let step = if self.live.playing {
                    self.song_step_heard()
                } else {
                    u64::from(self.arrange_ui.step)
                };
                let bar = self.doc.project().bar_map().bar_at_step(step).bar + 1;
                self.status = if self.from_here {
                    format!("' From here armed · next pattern edit forks from bar {bar}")
                } else {
                    "From here cancelled".into()
                };
                Some(Ok(Outcome::default()))
            }
            EditVerb::Audition => Some(self.edit_mode_audition(scope)),
            EditVerb::ToggleMidiLearn => Some(Ok(self.toggle_midi_learn())),
            EditVerb::ToggleMidiRecord => Some(Ok(self.toggle_midi_record())),
            EditVerb::ExitAndCycleFocusNext => {
                self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
                self.cycle_focus();
                None
            }
            EditVerb::ExitAndCycleFocusPrev => {
                self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
                self.cycle_decks(false);
                None
            }
            EditVerb::ExactOrActivate => Some(self.edit_mode_enter(scope)),
            EditVerb::ResetFocused => Some(self.edit_mode_reset(scope)),
            EditVerb::ZoomIn => {
                self.zoom_view(1);
                None
            }
            EditVerb::ZoomOut => {
                self.zoom_view(-1);
                None
            }

            // --- 1D Control Decks (`h/l` adjust, `j/k` step row, `J/K` reorder) ---
            EditVerb::AdjustScalar { direction, coarse } => {
                Some(self.handle_scalar_adjust(direction, coarse, repeat, count))
            }
            EditVerb::StepRowNext => {
                self.edit_step_row(scope, count as isize);
                None
            }
            EditVerb::StepRowPrev => {
                self.edit_step_row(scope, -(count as isize));
                None
            }
            EditVerb::ReorderDown => Some(self.reorder_focused_vertical(1)),
            EditVerb::ReorderUp => Some(self.reorder_focused_vertical(-1)),
            EditVerb::JumpGroupNext => {
                self.edit_jump_group(scope, true, count);
                None
            }
            EditVerb::JumpGroupPrev => {
                self.edit_jump_group(scope, false, count);
                None
            }

            // --- Mixer / Channel / Effect / Macros specifics ---
            EditVerb::ToggleMute => match scope {
                NormalScope::DetailEffect | NormalScope::DetailFilterEffect => {
                    let Detail::Effect(id) = self.detail else {
                        return None;
                    };
                    Some(self.toggle_effect_bypass(id))
                }
                _ => {
                    let channel = match self.detail {
                        Detail::Channel(ch) if self.deck_focused() => ch,
                        _ => self.selected_channel,
                    };
                    Some(self.apply(Action::SetChannelMuted {
                        channel,
                        muted: !self.doc.flags().channel_muted(channel),
                    }))
                }
            },
            EditVerb::ToggleSolo => {
                let channel = match self.detail {
                    Detail::Channel(ch) if self.deck_focused() => ch,
                    _ => self.selected_channel,
                };
                if channel == ChannelRef::Master {
                    return None;
                }
                Some(self.apply(Action::SetChannelSolo {
                    channel,
                    solo: !self.doc.flags().channel_solo(channel),
                }))
            }
            EditVerb::ToggleInsertBypass => {
                self.clamp_mixer_slot();
                if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                    if let Some(device) = self.mixer_focused_insert(idx) {
                        return Some(self.toggle_effect_bypass(device));
                    }
                }
                None
            }
            EditVerb::ChannelBypassOrJumpPrev => {
                if let Some(&ControlTarget::Effect(device)) = self
                    .control_descriptors()
                    .get(self.control_cursor)
                    .map(|c| &c.target)
                {
                    if repeat {
                        return Some(Ok(Outcome::default()));
                    }
                    return Some(self.toggle_effect_bypass(device));
                }
                self.jump_control_group(-1);
                Some(Ok(Outcome::default()))
            }
            EditVerb::ChainBypassOrJumpPrev => {
                if matches!(
                    self.selected_control().map(|c| c.target),
                    Some(ControlTarget::Chain { .. })
                ) {
                    if repeat {
                        return Some(Ok(Outcome::default()));
                    }
                    return self.detail_toggle_chain_bypass();
                }
                self.jump_control_group(-1);
                Some(Ok(Outcome::default()))
            }
            EditVerb::InvertMacroRange => self.invert_macro_focused(),
            EditVerb::MacroSelectSlot(slot) => {
                self.select_macro_slot(usize::from(slot));
                Some(Ok(Outcome::default()))
            }
            EditVerb::MoveChannel(dir) => {
                let channels = self.channels();
                if !channels.is_empty() {
                    let cur = channels
                        .iter()
                        .position(|&ch| ch == self.selected_channel)
                        .unwrap_or(0);
                    let delta = isize::from(dir) * (count as isize);
                    let next = (cur as isize + delta)
                        .clamp(0, channels.len().saturating_sub(1) as isize)
                        as usize;
                    self.selected_channel = channels[next];
                    self.clamp_mixer_slot();
                    self.follow_deck();
                }
                None
            }
            EditVerb::RackPanelStepPill(dir) => {
                if let Detail::Instrument(inst_id) = self.detail {
                    self.step_rack_panel_pill(inst_id, isize::from(dir) * (count as isize));
                }
                None
            }
            EditVerb::MacrosAxis(axis) => {
                self.clamp_macro_binding_cursor();
                if self.view_state.macro_binding_cursor.is_none() {
                    match axis {
                        MacrosEditKey::LeftFine | MacrosEditKey::LeftCoarse => {
                            self.step_macro_slot(-(count as isize));
                            None
                        }
                        MacrosEditKey::RightFine | MacrosEditKey::RightCoarse => {
                            self.step_macro_slot(count as isize);
                            None
                        }
                        MacrosEditKey::UpFine => {
                            Some(self.handle_scalar_adjust(1, false, repeat, count))
                        }
                        MacrosEditKey::DownFine => {
                            Some(self.handle_scalar_adjust(-1, false, repeat, count))
                        }
                        MacrosEditKey::UpCoarse => {
                            Some(self.handle_scalar_adjust(1, true, repeat, count))
                        }
                        MacrosEditKey::DownCoarse => {
                            Some(self.handle_scalar_adjust(-1, true, repeat, count))
                        }
                        MacrosEditKey::StepBindingPrev => {
                            self.step_macro_vertical(-(count as isize), false);
                            None
                        }
                        MacrosEditKey::StepBindingNext => {
                            self.step_macro_vertical(count as isize, false);
                            None
                        }
                    }
                } else {
                    match axis {
                        MacrosEditKey::LeftFine => {
                            Some(self.handle_scalar_adjust(-1, false, repeat, count))
                        }
                        MacrosEditKey::RightFine => {
                            Some(self.handle_scalar_adjust(1, false, repeat, count))
                        }
                        MacrosEditKey::LeftCoarse => {
                            Some(self.handle_scalar_adjust(-1, true, repeat, count))
                        }
                        MacrosEditKey::RightCoarse => {
                            Some(self.handle_scalar_adjust(1, true, repeat, count))
                        }
                        MacrosEditKey::DownFine | MacrosEditKey::StepBindingNext => {
                            self.step_macro_vertical(count as isize, false);
                            None
                        }
                        MacrosEditKey::UpFine | MacrosEditKey::StepBindingPrev => {
                            self.step_macro_vertical(-(count as isize), false);
                            None
                        }
                        MacrosEditKey::DownCoarse => {
                            if repeat {
                                Some(Ok(Outcome::default()))
                            } else {
                                Some(self.reorder_focused_vertical(1))
                            }
                        }
                        MacrosEditKey::UpCoarse => {
                            if repeat {
                                Some(Ok(Outcome::default()))
                            } else {
                                Some(self.reorder_focused_vertical(-1))
                            }
                        }
                    }
                }
            }

            // --- Rack Patchbay inside Edit ---
            EditVerb::CycleCableNext => {
                if let Detail::Instrument(inst_id) = self.detail {
                    self.cycle_patchbay_cable(inst_id, 1);
                }
                None
            }
            EditVerb::CycleCablePrev => {
                if let Detail::Instrument(inst_id) = self.detail {
                    self.cycle_patchbay_cable(inst_id, -1);
                }
                None
            }
            EditVerb::PatchbayConnect => {
                let Detail::Instrument(inst_id) = self.detail else {
                    return None;
                };
                let zone = self.active_rack_zone(inst_id)?.clone();
                let focused_mod = self.clamp_patchbay_state(&zone);
                if let Some(cid) = self.rack_ui.patchbay_cable_id {
                    return Some(self.open_rack_repatch_cable_picker(inst_id, zone.id, cid));
                }
                let mod_id = focused_mod?;
                Some(self.open_rack_connect_cable_picker(inst_id, zone.id, mod_id))
            }
            EditVerb::PatchbayCut => {
                let Detail::Instrument(inst_id) = self.detail else {
                    return None;
                };
                let zone_id = self.active_rack_zone(inst_id)?.id;
                let cid = self.rack_ui.patchbay_cable_id?;
                self.rack_ui.patchbay_cable_id = None;
                Some(self.apply(Action::RackDisconnectCable {
                    instrument: inst_id,
                    zone: zone_id,
                    cable: cid,
                }))
            }
            EditVerb::PatchbayPin => {
                let Detail::Instrument(inst_id) = self.detail else {
                    return None;
                };
                let zone_id = self.active_rack_zone(inst_id)?.id;
                Some(self.rack_toggle_pin_patchbay_cable(inst_id, zone_id))
            }

            // --- Arrange Placements inside Edit ---
            EditVerb::MovePlacementHoriz { direction, coarse } => {
                let Some(id) = self.selected_placement else {
                    self.status = "No placement under cursor · Enter places a node".into();
                    return Some(Ok(Outcome::default()));
                };
                let shift = i64::from(direction) * self.placement_nudge_stride(id, coarse);
                Some(self.reshape_placement(id, shift, 0, repeat))
            }
            EditVerb::MovePlacementLaneOrReorder(delta) => {
                if let Some(id) = self.selected_placement {
                    return Some(self.move_placement_lane(id, delta, repeat));
                }
                if !repeat {
                    if let Some(lane_id) = self.selected_lane {
                        return Some(self.reorder_lane_by(lane_id, delta));
                    }
                }
                Some(Ok(Outcome::default()))
            }
            EditVerb::ResizePlacement { direction, coarse } => {
                let Some(id) = self.selected_placement else {
                    self.status = "No placement under cursor · Enter places a node".into();
                    return Some(Ok(Outcome::default()));
                };
                let resize = i64::from(direction) * self.placement_nudge_stride(id, coarse);
                Some(self.reshape_placement(id, 0, resize, repeat))
            }
            EditVerb::DuplicatePlacement => Some(self.duplicate_selected_placement()),
            EditVerb::DeletePlacement => {
                self.selected_placement.map(|id| self.delete_placement(id))
            }
            EditVerb::EditArrangeTarget => Some(self.edit_arrange_target()),
            EditVerb::TogglePlacementScope => {
                let Some(id) = self.selected_placement else {
                    self.status = "No section block under cursor".into();
                    return Some(Ok(Outcome::default()));
                };
                let Some(block) = self.block(id) else {
                    self.status = "No section block under cursor".into();
                    return Some(Ok(Outcome::default()));
                };
                Some(match block.home {
                    Home::Section(_) => self.apply(Action::OwnSectionBlock {
                        placement: Some(id),
                    }),
                    Home::Instance(_) => self.apply(Action::RevertSectionBlock { placement: id }),
                    Home::Song => {
                        self.status = "This placement already belongs to the song".into();
                        Ok(Outcome::default())
                    }
                })
            }
            EditVerb::SilenceLaneAtCursor => Some(self.silence_lane_at_cursor()),
            EditVerb::CaptureIntoSection => Some(self.capture_section_at_cursor()),
            EditVerb::DetachSectionAtCursor => Some(self.detach_section_at_cursor()),
            EditVerb::WrapPlacementChain => Some(self.wrap_focused_placement()),

            // --- Pattern Notes sculpting inside Edit ---
            EditVerb::EditNotePitch { direction, octave } => {
                Some(self.edit_selected_voice_pitch(i16::from(direction), octave, repeat))
            }
            EditVerb::EditNoteGate { direction, coarse } => {
                let gate = f32::from(direction) * if coarse { 1.0 } else { 0.25 };
                Some(self.edit_selected_voice_gate(gate, repeat))
            }
            EditVerb::EditNoteVelocity { direction, coarse } => {
                let delta = f32::from(direction) * if coarse { 0.15 } else { 0.05 };
                Some(self.edit_selected_voice_velocity(delta, repeat))
            }
            EditVerb::EditNoteRetrigger(delta) => Some(self.edit_selected_voice_retrigger(delta)),
            EditVerb::EditNoteOffset { direction, grid } => {
                Some(self.edit_selected_voice_offset(direction, grid, repeat))
            }
            EditVerb::EditAccidental(delta) => Some(self.edit_selected_voice_accidental(delta)),
            EditVerb::CycleStepCondition(delta) => Some(self.cycle_step_condition(delta)),
            EditVerb::AddSubStepEvent => Some(self.add_sub_step_event()),
            EditVerb::SubdivideStep => Some(self.subdivide_current_step()),
            EditVerb::StepNoteVoice(delta) => {
                self.step_note_voice(delta, true);
                None
            }
            EditVerb::DeleteSelectedVoice => Some(self.delete_selected_voice()),
            EditVerb::ClearCurrentStep => Some(self.clear_current_step()),
            EditVerb::SwitchToStepInsert => {
                self.view_state.pattern_compose.active = false;
                self.view_state.pattern_compose.tuplet_split_prompt = false;
                Some(self.enter_step_insert())
            }
            EditVerb::ComposePetal(ch) => Some(self.apply_compose_petal_char(ch)),
            EditVerb::ComposeDuration(ch) => {
                let _ = self.set_compose_duration_key(ch);
                None
            }
            EditVerb::ComposeToggleTupletPrompt => Some(Ok(self.toggle_tuplet_split_prompt())),
            EditVerb::ComposeTieMerge => Some(self.apply_phrase_tie_merge()),
            EditVerb::ComposeCycleVoicing => Some(self.cycle_phrase_chord_voicing()),
            EditVerb::ComposeTonnetz(op) => Some(self.apply_phrase_plr(op)),
            EditVerb::TogglePatternGhosts => Some(Ok(self.toggle_pattern_ghosts())),

            // --- Pattern Values sculpting inside Edit ---
            EditVerb::EditValue { direction, coarse } => {
                Some(self.nudge_value(direction, count, coarse, repeat))
            }
            EditVerb::SlideValuePoint { direction, coarse } => {
                let delta = isize::from(direction) * if coarse { 4 } else { 1 };
                Some(self.slide_value_point(delta, repeat))
            }
            EditVerb::BeginValueMode => Some(self.begin_value_mode()),
            EditVerb::DeleteValuePoint => Some(self.delete_value_point()),

            // --- Pattern Rhythm inside Edit ---
            EditVerb::StepPatternCursor(dir) => {
                if dir < 0 {
                    self.cursor = self.cursor.saturating_sub(count);
                } else {
                    self.cursor = self
                        .cursor
                        .saturating_add(count)
                        .min(self.current_length().saturating_sub(1));
                }
                None
            }
            EditVerb::ToggleRhythmHit => Some(self.toggle_material()),

            // --- Shared Pattern stepping inside Edit ---
            EditVerb::JumpEventNext => Some(self.move_point(true, count)),
            EditVerb::JumpEventPrev => Some(self.move_point(false, count)),
            EditVerb::JumpBarPrev => {
                let bar_steps = self.editing_time_signature().steps_per_bar();
                self.cursor = self.cursor.saturating_sub(bar_steps.saturating_mul(count));
                self.clamp_note_voice();
                None
            }
            EditVerb::JumpBarNext => {
                let bar_steps = self.editing_time_signature().steps_per_bar();
                self.cursor = self
                    .cursor
                    .saturating_add(bar_steps.saturating_mul(count))
                    .min(self.current_length().saturating_sub(1));
                self.clamp_note_voice();
                None
            }
            EditVerb::EditPatternDef => Some(self.edit_selected_node()),

            // --- Composition Graph inside Edit ---
            EditVerb::CompAddTransform => self.comp_graph_add_transform(),
            EditVerb::CompRemoveTransform => self.comp_graph_remove_transform(),
            EditVerb::CompEditNode => self.comp_graph_edit_node(),

            // --- Sample deck inside Edit ---
            EditVerb::SampleCropStart => self
                .edit_sample_action(|app, i, z, m| app.set_sample_crop_from_cursor(i, z, m, false)),
            EditVerb::SampleCropEnd => self
                .edit_sample_action(|app, i, z, m| app.set_sample_crop_from_cursor(i, z, m, true)),
            EditVerb::SampleLoopStart => self
                .edit_sample_action(|app, i, z, m| app.set_sample_loop_from_cursor(i, z, m, false)),
            EditVerb::SampleLoopEnd => self
                .edit_sample_action(|app, i, z, m| app.set_sample_loop_from_cursor(i, z, m, true)),
            EditVerb::SampleCycleLoopMode => {
                self.edit_sample_action(|app, i, z, m| app.cycle_sample_loop_mode(i, z, m))
            }
            EditVerb::SampleToggleSnap => {
                self.sample_ui.snap_zero = !self.sample_ui.snap_zero;
                self.status = if self.sample_ui.snap_zero {
                    "Zero-crossing snap: ON".into()
                } else {
                    "Zero-crossing snap: OFF (free sample-accurate placement)".into()
                };
                Some(Ok(Outcome::default()))
            }
            EditVerb::SampleSplit => {
                self.edit_sample_action(|app, i, z, m| app.split_sample_at_cursor(i, z, m))
            }
            EditVerb::SampleDeleteSlice => {
                self.edit_sample_action(|app, i, z, m| app.delete_sample_slice_at_cursor(i, z, m))
            }
            EditVerb::SampleClearSlices => {
                self.edit_sample_action(|app, i, z, m| app.clear_sample_slices(i, z, m))
            }
            EditVerb::SampleAutoSlice => {
                self.edit_sample_action(|app, i, z, m| app.auto_slice_transients(i, z, m))
            }
            EditVerb::SampleGridSlice => {
                self.edit_sample_action(|app, i, z, m| app.auto_slice_grid(i, z, m))
            }
        }
    }

    fn edit_step_row(&mut self, scope: NormalScope, delta: isize) {
        match scope {
            NormalScope::Mixer => self.step_mixer_slot(delta, false),
            NormalScope::Macros => {
                self.clamp_macro_binding_cursor();
                self.step_macro_vertical(delta, false);
            }
            NormalScope::DevicesAudio => {
                let total = AudioDeckRow::ALL.len();
                let next = (self.devices.cursor as isize + delta)
                    .clamp(0, total.saturating_sub(1) as isize) as usize;
                self.devices.cursor = next;
            }
            NormalScope::DevicesMidi => {
                let total = crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                let next = (self.midi.cursor as isize + delta)
                    .clamp(0, total.saturating_sub(1) as isize) as usize;
                self.midi.cursor = next;
            }
            NormalScope::Sample => {
                self.sample_ui.toolbar_field = self.sample_ui.toolbar_field.step(delta);
                self.status = format!(
                    "EDIT Sample · {} · h/l adjust · Enter exact · Bksp reset · Esc normal",
                    self.sample_ui.toolbar_field.label()
                );
            }
            NormalScope::GraphComposition => {
                let lengths = self.graph_column_lengths();
                let (col, row) = self.graph_cursor();
                let max_row = lengths.get(*col).map_or(0, |l| l.saturating_sub(1));
                if delta < 0 {
                    *row = row.saturating_sub(delta.unsigned_abs());
                } else {
                    *row = row.saturating_add(delta as usize).min(max_row);
                }
            }
            _ => self.move_selection(delta),
        }
    }

    fn edit_jump_group(&mut self, scope: NormalScope, forward: bool, count: usize) {
        match scope {
            NormalScope::DevicesAudio => {
                if let Some(next) =
                    crate::jump_group_index(&AudioDeckRow::GROUPS, self.devices.cursor, forward)
                {
                    self.devices.cursor = next;
                }
            }
            NormalScope::DevicesMidi => {
                let mappings_len = self.effective_midi_mappings().len();
                if mappings_len > 0 {
                    self.midi.cursor = if self.midi.cursor < crate::midi::MidiDeckRow::COUNT {
                        crate::midi::MidiDeckRow::COUNT
                    } else {
                        0
                    };
                } else {
                    self.midi.cursor = 0;
                }
            }
            NormalScope::Sample => {
                if let Some((inst, zone, module)) = self.focused_sample_target() {
                    self.jump_sample_marker(inst, zone, module, forward, count);
                }
            }
            s if keymap::ScopeSet::ObjectDeck.matches(s) => {
                self.jump_control_group(if forward { 1 } else { -1 });
            }
            _ => {}
        }
    }

    fn edit_mode_enter(&mut self, scope: NormalScope) -> Result<Outcome> {
        match scope {
            NormalScope::Macros => {
                self.clamp_macro_binding_cursor();
                let slot = self.view_state.macro_cursor as u8;
                if let Some(b_idx) = self.view_state.macro_binding_cursor {
                    self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
                    self.jump_to_macro_binding_target(slot, b_idx)
                } else {
                    self.begin_macro_value_input(slot, String::new())
                }
            }
            NormalScope::DevicesAudio => self.activate_audio_deck_row(),
            NormalScope::DevicesMidi => self.activate_midi_deck_row(),
            NormalScope::Sample => {
                let Some((inst, zone, module)) = self.focused_sample_target() else {
                    return Ok(Outcome::default());
                };
                self.handle_sample_deck_enter(inst, zone, module)
            }
            NormalScope::DetailInstrumentPatchbay => {
                let Detail::Instrument(inst_id) = self.detail else {
                    return Ok(Outcome::default());
                };
                let Some(zone) = self.active_rack_zone(inst_id).cloned() else {
                    return Ok(Outcome::default());
                };
                if let Some(cid) = self.rack_ui.patchbay_cable_id {
                    let addr = ParamAddress::Cable {
                        instrument: inst_id,
                        zone: zone.id,
                        cable: cid,
                    };
                    return self.begin_param_value_input(addr, String::new());
                }
                Ok(Outcome::default())
            }
            NormalScope::ArrangePlacements => {
                self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
                self.open_current()
            }
            _ => self.open_current(),
        }
    }

    fn edit_mode_reset(&mut self, scope: NormalScope) -> Result<Outcome> {
        if scope == NormalScope::PatternNotes && matches!(self.scope, EditScope::Placement(_)) {
            return self.clear_placement_step_exception();
        }
        self.handle_reset_focused()
    }

    fn edit_mode_audition(&mut self, scope: NormalScope) -> Result<Outcome> {
        match scope {
            NormalScope::DetailInstrumentPanel
            | NormalScope::DetailInstrumentPatchbay
            | NormalScope::DetailInstrumentZones => {
                let Detail::Instrument(inst_id) = self.detail else {
                    return Ok(Outcome::default());
                };
                self.audition_instrument_preview(inst_id)
            }
            NormalScope::DetailPlacement => {
                let Detail::Placement(id) = self.detail else {
                    return Ok(Outcome::default());
                };
                self.placement_audition(id)
            }
            NormalScope::DetailLane => {
                let Detail::Lane(lane_id) = self.detail else {
                    return Ok(Outcome::default());
                };
                self.lane_audition(lane_id)
            }
            NormalScope::Sample => {
                let Some((inst, zone, module)) = self.focused_sample_target() else {
                    return Ok(Outcome::default());
                };
                self.audition_active_sample_slice(inst, zone, module)
            }
            s if keymap::ScopeSet::PatternAll.matches(s) => self.audition_selected_node(),
            _ if self.is_any_auditioning() => self.stop_audition(),
            _ => Ok(Outcome::default()),
        }
    }

    fn edit_sample_action(
        &mut self,
        f: impl FnOnce(&mut Self, Id, u16, u16) -> Result<Outcome>,
    ) -> Option<Result<Outcome>> {
        let (inst, zone, module) = self.focused_sample_target()?;
        Some(f(self, inst, zone, module))
    }
}
