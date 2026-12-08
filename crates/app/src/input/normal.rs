//! Normal-mode key dispatch driven by the declarative [`crate::keymap`] table.
//!
//! Strict invariant: in `Mode::Normal`, `h`/`j`/`k`/`l`, Arrows, `{`/`}`, `H`/`L`, and `w`/`b`
//! only navigate/select and never mutate project or config state.
use super::*;
use crate::commands::{self as keymap, NormalScope, NormalVerb};

impl App {
    /// Classify the currently focused Normal-mode context into one canonical [`NormalScope`].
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
            return match self.view_state.bank_mode {
                BankMode::Launch => NormalScope::BankLaunch,
                BankMode::Material => NormalScope::BankMaterial,
            };
        }
        if self.sample_deck_focused() {
            return NormalScope::Sample;
        }
        if self.deck_focused() {
            return match self.detail {
                Detail::Placement(_) => NormalScope::DetailPlacement,
                Detail::Lane(_) => NormalScope::DetailLane,
                Detail::Channel(_) => NormalScope::DetailChannel,
                Detail::Effect(_) if self.is_filter_effect_detail() => {
                    NormalScope::DetailFilterEffect
                }
                Detail::Effect(_) => NormalScope::DetailEffect,
                Detail::Instrument(_) => match self.rack_ui.tab {
                    RackTab::Panel => NormalScope::DetailInstrumentPanel,
                    RackTab::Patchbay => NormalScope::DetailInstrumentPatchbay,
                    RackTab::Zones => NormalScope::DetailInstrumentZones,
                },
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

    pub(super) fn handle_normal_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        if self.count_digit(key) {
            return Ok(Outcome::default());
        }
        let had_count = self.input.count.is_some();
        let count = self.input.count.take().unwrap_or(1);
        let repeat = key.kind == KeyEventKind::Repeat;

        if self.midi.learn.is_some()
            && !repeat
            && matches!(key.code, KeyCode::Char('x') | KeyCode::Backspace)
        {
            return Ok(self.unlearn_midi_target(None));
        }

        let scope = self.normal_scope();
        self.suspend_follow_for_key(key);
        if let Some(binding) = keymap::resolve_normal_binding(scope, key.code) {
            if repeat && !binding.repeatable {
                return Ok(Outcome::default());
            }
            if let Some(result) =
                self.execute_normal_verb(scope, binding.verb, count, repeat, key.modifiers)
            {
                return result;
            }
        } else if !repeat && key.code == KeyCode::Char('A') && self.is_any_auditioning() {
            return self.stop_audition();
        }

        self.normalize_focus();
        if had_count && self.status.starts_with("Count ") {
            self.status = match self.focused_canvas() {
                Some(Workspace::Pattern) => {
                    format!("Step {} / offset {}", self.cursor + 1, self.cursor)
                }
                Some(Workspace::Mixer) => {
                    format!("Selected {}", self.channel_name(self.selected_channel))
                }
                _ => "Count cleared".into(),
            };
        }
        Ok(Outcome::default())
    }

    /// Execute one resolved [`NormalVerb`]. Returns `Some(Result<Outcome>)` when the verb returns
    /// directly, or `None` to fall through to post-navigation `normalize_focus()`.
    fn execute_normal_verb(
        &mut self,
        scope: NormalScope,
        verb: NormalVerb,
        count: usize,
        repeat: bool,
        modifiers: KeyModifiers,
    ) -> Option<Result<Outcome>> {
        match verb {
            NormalVerb::ToggleFromHere => {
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
            NormalVerb::EnterEdit => Some(self.enter_edit_mode(scope)),
            NormalVerb::EnterArrangeViews => {
                self.open_leader_radial(crate::RadialLeader::ArrangeViews);
                None
            }
            NormalVerb::EnterGo => {
                self.open_leader_radial(crate::RadialLeader::Go);
                None
            }
            NormalVerb::EnterTransport => {
                self.open_leader_radial(crate::RadialLeader::Transport);
                None
            }
            NormalVerb::EnterWindow => {
                self.open_leader_radial(crate::RadialLeader::Window);
                None
            }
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
                self.view_state.bank_mode = BankMode::Material;
                self.show_deck(layout::Deck::song(layout::DeckKind::Bank));
                self.open_sheet_overlay(crate::state::ActiveOverlay::Search {
                    query: String::new(),
                    origin,
                });
                None
            }
            NormalVerb::TogglePlay => Some(self.toggle_play_or_stop_preview()),
            NormalVerb::UndoOrPopStaged => {
                if self.staging.as_ref().is_some_and(|s| !s.is_empty()) {
                    Some(self.pop_staged())
                } else {
                    Some(self.apply(Action::Undo))
                }
            }
            NormalVerb::Redo => Some(self.apply(Action::Redo)),
            NormalVerb::ToggleStage => Some(self.toggle_stage_key()),
            NormalVerb::ToggleMidiLearn => Some(Ok(self.toggle_midi_learn())),
            NormalVerb::ToggleMidiRecord => Some(Ok(self.toggle_midi_record())),
            NormalVerb::BeginCreate => Some(self.begin_create()),
            NormalVerb::BrowseSamples => Some(self.browse_samples()),
            NormalVerb::OpenLinksMenu => Some(self.open_focused_links_menu()),
            NormalVerb::OpenRadial => Some(self.open_radial_from_focus()),
            NormalVerb::RepeatLast => Some(self.repeat_last()),
            NormalVerb::ToggleSongLoop => Some(self.toggle_song_loop()),
            NormalVerb::BackspaceAction => Some(self.execute_backspace()),
            NormalVerb::CycleFocusNext => {
                self.cycle_focus();
                None
            }
            NormalVerb::CycleFocusPrev => {
                self.cycle_decks(false);
                None
            }
            NormalVerb::ZoomIn => {
                self.zoom_view(1);
                None
            }
            NormalVerb::ZoomOut => {
                self.zoom_view(-1);
                None
            }
            NormalVerb::OpenCurrent => match scope {
                NormalScope::Take => Some(self.keep_take_selection()),
                NormalScope::GraphSignal => self.signal_graph_open_target(),
                NormalScope::GraphComposition => self.comp_graph_open_target(),
                NormalScope::DevicesAudio => Some(self.activate_audio_deck_row()),
                NormalScope::DevicesMidi => Some(self.activate_midi_deck_row()),
                NormalScope::Macros => Some(self.activate_macro_focused()),
                NormalScope::BankLaunch => {
                    Some(self.bank_parts_launch(modifiers.contains(KeyModifiers::SHIFT)))
                }
                NormalScope::Sample => {
                    let (inst, zone, module) = self.focused_sample_target()?;
                    Some(self.handle_sample_deck_enter(inst, zone, module))
                }
                NormalScope::DetailInstrumentPatchbay => {
                    let Detail::Instrument(id) = self.detail else {
                        return None;
                    };
                    self.rack_patchbay_enter(id)
                }
                _ => Some(self.open_current()),
            },
            NormalVerb::Yank => Some(self.yank(count)),
            NormalVerb::PasteAfter => Some(self.paste(true)),
            NormalVerb::PasteBefore => Some(self.paste(false)),

            // --- Navigation ---
            NormalVerb::MoveLeft => {
                match scope {
                    NormalScope::Take => self.take_step_bar(-(count as isize)),
                    NormalScope::GraphSignal | NormalScope::GraphComposition => {
                        self.graph_move_cursor(-(count as isize), 0);
                    }
                    NormalScope::DevicesAudio | NormalScope::DevicesMidi => {}
                    NormalScope::Macros => self.step_macro_slot(-(count as isize)),
                    NormalScope::BankLaunch => self.bank_parts_step_part(-1),
                    NormalScope::BankMaterial => {
                        self.move_deck_focus(layout::Direction::Left);
                    }
                    NormalScope::Sample => self.scrub_sample_deck(-1, false, count),
                    NormalScope::DetailInstrumentPanel => {
                        if let Detail::Instrument(id) = self.detail {
                            self.step_rack_panel_pill(id, -(count as isize));
                        }
                    }
                    NormalScope::DetailInstrumentPatchbay => {
                        if let Detail::Instrument(id) = self.detail {
                            self.rack_patchbay_move_col(id, -1);
                        }
                    }
                    NormalScope::DetailInstrumentZones => {
                        if let Detail::Instrument(id) = self.detail {
                            self.rack_zones_step(id, -(count as isize));
                        }
                    }
                    NormalScope::Mixer => self.move_selection(-(count as isize)),
                    NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                        if scope == NormalScope::ArrangePlacements {
                            let bar_map = self.doc.project().bar_map();
                            let cur_bar = bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar;
                            let target_bar = cur_bar.saturating_sub(count);
                            self.arrange_ui.step = bar_map.bar_start(target_bar) as u32;
                        } else {
                            let stride = count.min(u32::MAX as usize) as u32;
                            self.arrange_ui.step = self.arrange_ui.step.saturating_sub(stride);
                        }
                        self.select_at_cursor();
                    }
                    s if keymap::ScopeSet::PatternAll.matches(s) => {
                        self.cursor = self.cursor.saturating_sub(count);
                        self.clamp_note_voice();
                    }
                    _ => {}
                }
                None
            }
            NormalVerb::MoveRight => {
                match scope {
                    NormalScope::Take => self.take_step_bar(count as isize),
                    NormalScope::GraphSignal | NormalScope::GraphComposition => {
                        self.graph_move_cursor(count as isize, 0);
                    }
                    NormalScope::DevicesAudio | NormalScope::DevicesMidi => {}
                    NormalScope::Macros => self.step_macro_slot(count as isize),
                    NormalScope::BankLaunch => self.bank_parts_step_part(1),
                    NormalScope::BankMaterial => {
                        return Some(self.open_current());
                    }
                    NormalScope::Sample => self.scrub_sample_deck(1, false, count),
                    NormalScope::DetailInstrumentPanel => {
                        if let Detail::Instrument(id) = self.detail {
                            self.step_rack_panel_pill(id, count as isize);
                        }
                    }
                    NormalScope::DetailInstrumentPatchbay => {
                        if let Detail::Instrument(id) = self.detail {
                            self.rack_patchbay_move_col(id, 1);
                        }
                    }
                    NormalScope::DetailInstrumentZones => {
                        if let Detail::Instrument(id) = self.detail {
                            self.rack_zones_step(id, count as isize);
                        }
                    }
                    NormalScope::Mixer => self.move_selection(count as isize),
                    NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
                        let project = self.doc.project();
                        let max_step = project.arrangement_steps().saturating_sub(1) as u32;
                        if scope == NormalScope::ArrangePlacements {
                            let bar_map = project.bar_map();
                            let cur_bar = bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar;
                            let target_bar = cur_bar
                                .saturating_add(count)
                                .min(project.bars.saturating_sub(1));
                            self.arrange_ui.step =
                                (bar_map.bar_start(target_bar) as u32).min(max_step);
                        } else {
                            let stride = count.min(u32::MAX as usize) as u32;
                            self.arrange_ui.step =
                                self.arrange_ui.step.saturating_add(stride).min(max_step);
                        }
                        self.select_at_cursor();
                    }
                    s if keymap::ScopeSet::PatternAll.matches(s) => {
                        self.cursor = self
                            .cursor
                            .saturating_add(count)
                            .min(self.current_length().saturating_sub(1));
                        self.clamp_note_voice();
                    }
                    _ => {}
                }
                None
            }
            NormalVerb::MoveDown => {
                match scope {
                    NormalScope::GraphSignal | NormalScope::GraphComposition => {
                        self.graph_move_cursor(0, count as isize);
                    }
                    NormalScope::DevicesAudio => self.step_audio_deck_cursor(count as isize),
                    NormalScope::DevicesMidi => self.step_midi_deck_cursor(count as isize),
                    NormalScope::Macros => {
                        self.clamp_macro_binding_cursor();
                        self.step_macro_vertical(count.min(isize::MAX as usize) as isize, false);
                    }
                    NormalScope::BankLaunch => self.bank_parts_step_lane(1),
                    NormalScope::Sample => self.step_sample_toolbar(count.max(1) as isize),
                    NormalScope::DetailInstrumentPatchbay => {
                        if let Detail::Instrument(id) = self.detail {
                            self.rack_patchbay_move_row(id, count as isize);
                        }
                    }
                    NormalScope::PatternValues => return Some(self.move_point(true, count)),
                    NormalScope::Mixer => self.step_mixer_slot(count as isize, false),
                    NormalScope::PatternNotes => self.step_note_voice(-(count as isize), false),
                    s if keymap::ScopeSet::PatternAll.matches(s) => {}
                    _ => self.move_selection(count as isize),
                }
                None
            }
            NormalVerb::MoveUp => {
                match scope {
                    NormalScope::GraphSignal | NormalScope::GraphComposition => {
                        self.graph_move_cursor(0, -(count as isize));
                    }
                    NormalScope::DevicesAudio => self.step_audio_deck_cursor(-(count as isize)),
                    NormalScope::DevicesMidi => self.step_midi_deck_cursor(-(count as isize)),
                    NormalScope::Macros => {
                        self.clamp_macro_binding_cursor();
                        self.step_macro_vertical(-(count.min(isize::MAX as usize) as isize), false);
                    }
                    NormalScope::BankLaunch => self.bank_parts_step_lane(-1),
                    NormalScope::Sample => self.step_sample_toolbar(-(count.max(1) as isize)),
                    NormalScope::DetailInstrumentPatchbay => {
                        if let Detail::Instrument(id) = self.detail {
                            self.rack_patchbay_move_row(id, -(count as isize));
                        }
                    }
                    NormalScope::PatternValues => return Some(self.move_point(false, count)),
                    NormalScope::Mixer => self.step_mixer_slot(-(count as isize), false),
                    NormalScope::PatternNotes => self.step_note_voice(count as isize, false),
                    s if keymap::ScopeSet::PatternAll.matches(s) => {}
                    _ => self.move_selection(-(count as isize)),
                }
                None
            }
            NormalVerb::NavigatePagePrev => {
                if scope == NormalScope::BankLaunch && self.bank_parts_empty_notice() {
                    return Some(Ok(Outcome::default()));
                }
                Some(self.navigate_page(false, count))
            }
            NormalVerb::NavigatePageNext => {
                if scope == NormalScope::BankLaunch && self.bank_parts_empty_notice() {
                    return Some(Ok(Outcome::default()));
                }
                Some(self.navigate_page(true, count))
            }
            NormalVerb::NavigateEdgeStart => {
                if scope == NormalScope::BankLaunch && self.bank_parts_empty_notice() {
                    return Some(Ok(Outcome::default()));
                }
                self.navigate_edge(false);
                None
            }
            NormalVerb::NavigateEdgeEnd => {
                if scope == NormalScope::BankLaunch && self.bank_parts_empty_notice() {
                    return Some(Ok(Outcome::default()));
                }
                self.navigate_edge(true);
                None
            }
            NormalVerb::JumpNext => {
                if scope == NormalScope::DevicesAudio {
                    self.jump_audio_deck_group(true);
                } else if scope == NormalScope::DevicesMidi {
                    self.jump_midi_deck_group();
                } else if scope == NormalScope::Sample {
                    if let Some((inst, zone, module)) = self.focused_sample_target() {
                        self.jump_sample_marker(inst, zone, module, true, count);
                    }
                } else if keymap::ScopeSet::ObjectDeck.matches(scope) {
                    self.jump_control_group(1);
                } else if scope == NormalScope::ArrangeEvaluated {
                    return Some(self.move_arrangement_event(true, count));
                } else if scope == NormalScope::ArrangePlacements {
                    self.jump_section(true, count);
                } else if keymap::ScopeSet::PatternAll.matches(scope) {
                    return Some(self.move_point(true, count));
                }
                None
            }
            NormalVerb::JumpPrev => {
                if scope == NormalScope::DevicesAudio {
                    self.jump_audio_deck_group(false);
                } else if scope == NormalScope::DevicesMidi {
                    self.jump_midi_deck_group();
                } else if scope == NormalScope::Sample {
                    if let Some((inst, zone, module)) = self.focused_sample_target() {
                        self.jump_sample_marker(inst, zone, module, false, count);
                    }
                } else if keymap::ScopeSet::ObjectDeck.matches(scope) {
                    self.jump_control_group(-1);
                } else if scope == NormalScope::ArrangeEvaluated {
                    return Some(self.move_arrangement_event(false, count));
                } else if scope == NormalScope::ArrangePlacements {
                    self.jump_section(false, count);
                } else if keymap::ScopeSet::PatternAll.matches(scope) {
                    return Some(self.move_point(false, count));
                }
                None
            }
            NormalVerb::JumpBarPrev => {
                let bar_steps = self.editing_time_signature().steps_per_bar();
                self.cursor = self.cursor.saturating_sub(bar_steps.saturating_mul(count));
                self.clamp_note_voice();
                None
            }
            NormalVerb::JumpBarNext => {
                let bar_steps = self.editing_time_signature().steps_per_bar();
                self.cursor = self
                    .cursor
                    .saturating_add(bar_steps.saturating_mul(count))
                    .min(self.current_length().saturating_sub(1));
                self.clamp_note_voice();
                None
            }
            NormalVerb::CyclePatternSourcePrev => {
                self.step_pattern_source(-(count as isize));
                None
            }
            NormalVerb::CyclePatternSourceNext => {
                self.step_pattern_source(count as isize);
                None
            }
            NormalVerb::JumpSectionPrev => {
                self.jump_section(false, count);
                None
            }
            NormalVerb::JumpSectionNext => {
                self.jump_section(true, count);
                None
            }
            NormalVerb::MixerPagePrev => {
                self.move_selection(
                    -(self
                        .view_state
                        .mixer_page_size
                        .max(1)
                        .saturating_mul(count)
                        .min(isize::MAX as usize) as isize),
                );
                None
            }
            NormalVerb::MixerPageNext => {
                self.move_selection(
                    self.view_state
                        .mixer_page_size
                        .max(1)
                        .saturating_mul(count)
                        .min(isize::MAX as usize) as isize,
                );
                None
            }

            // --- Pattern actions & inspection ---
            NormalVerb::EnterStepInsert => Some(self.enter_step_insert()),
            NormalVerb::DerivePattern => {
                Some(self.begin_authoring(Draft::derive(self.selected_node)))
            }
            NormalVerb::EditPattern => Some(self.edit_selected_node()),
            NormalVerb::FreezePattern => Some(self.freeze_selected_node()),
            NormalVerb::ForkPattern => Some(self.fork_selected_node()),
            NormalVerb::InspectPattern => {
                self.help_ui.overlay_scroll = 0;
                self.open_sheet_overlay(crate::state::ActiveOverlay::Inspect);
                self.status = "Inspect · j/k scroll · Esc close".into();
                Some(Ok(Outcome::default()))
            }
            NormalVerb::AuditionPattern => Some(self.audition_selected_node()),
            NormalVerb::ClearStepOrDeletePattern => Some(self.clear_step_or_delete_node(scope)),

            // --- Arrange verbs ---
            NormalVerb::DuplicatePlacement => Some(self.duplicate_selected_placement()),
            NormalVerb::EditArrangeTarget => Some(self.edit_arrange_target()),
            NormalVerb::DeleteArrangeTarget => Some(self.delete_arrange_target()),
            NormalVerb::SetLoopStart => Some(self.set_loop_edge(false)),
            NormalVerb::SetLoopEnd => Some(self.set_loop_edge(true)),
            NormalVerb::ToggleLaneMute => {
                if scope == NormalScope::BankLaunch {
                    return Some(self.bank_parts_toggle_mute());
                }
                let lane = self.selected_lane?;
                Some(self.apply(Action::SetLaneMuted {
                    lane,
                    muted: !self.effective_lane_muted(lane),
                }))
            }
            NormalVerb::ToggleLaneSolo => {
                if scope == NormalScope::BankLaunch {
                    return Some(self.bank_parts_toggle_solo());
                }
                let lane = self.selected_lane?;
                Some(self.apply(Action::SetLaneSolo {
                    lane,
                    solo: !self.effective_lane_solo(lane),
                }))
            }
            NormalVerb::ToggleFoldSharedLanes => Some(self.toggle_fold_shared_lanes()),

            // --- Mixer / Channel / Effect verbs ---
            NormalVerb::ClearChannelMeters => {
                let channel = match self.detail {
                    Detail::Channel(ch) if self.deck_focused() => Some(ch),
                    _ => Some(self.selected_channel),
                };
                Some(self.apply(Action::ClearMeters { channel }))
            }
            NormalVerb::ToggleMixerInsertBypass => {
                self.clamp_mixer_slot();
                if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                    if let Some(device) = self.mixer_focused_insert(idx) {
                        return Some(self.toggle_effect_bypass(device));
                    }
                }
                None
            }
            NormalVerb::ChannelBypassOrJumpPrev => {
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
            NormalVerb::MoveMixerInsert => {
                self.clamp_mixer_slot();
                if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                    if let Some(device) = self.mixer_focused_insert(idx) {
                        return Some(self.begin_workflow(WorkflowKind::MoveEffect(device)));
                    }
                }
                None
            }
            NormalVerb::OpenSelectedChannel => Some(
                self.open_channel(self.selected_channel)
                    .map(|()| Outcome::default()),
            ),
            NormalVerb::CreateChannel => Some(self.begin_workflow(WorkflowKind::Channel)),
            NormalVerb::CreateEffect => Some(self.begin_workflow(WorkflowKind::Effect)),
            NormalVerb::OpenMixerAddPicker => {
                let channel = match self.detail {
                    Detail::Channel(ch) if self.deck_focused() => ch,
                    _ => self.selected_channel,
                };
                Some(self.open_mixer_add_picker(channel))
            }
            NormalVerb::CreateSend => Some(self.begin_workflow(WorkflowKind::Send)),
            NormalVerb::CreateDuck => Some(self.begin_workflow(WorkflowKind::Duck)),
            NormalVerb::RenameMixerTarget => Some(self.rename_mixer_target()),
            NormalVerb::RenameChannelTarget => Some(self.rename_channel_target()),
            NormalVerb::RenameEffect => {
                let Detail::Effect(id) = self.detail else {
                    return None;
                };
                Some(self.begin_workflow(WorkflowKind::RenameEffect(id)))
            }
            NormalVerb::MoveFocusedEffect => {
                let id = self.focused_effect_for_reorder()?;
                Some(self.begin_workflow(WorkflowKind::MoveEffect(id)))
            }
            NormalVerb::DeleteChannel => Some(self.delete_focused_channel()),
            NormalVerb::DeleteEffect => {
                let Detail::Effect(id) = self.detail else {
                    return None;
                };
                Some(self.request_delete_effect(id))
            }
            NormalVerb::ToggleChannelMute => {
                let channel = match self.detail {
                    Detail::Channel(ch) if self.deck_focused() => ch,
                    _ => self.selected_channel,
                };
                Some(self.apply(Action::SetChannelMuted {
                    channel,
                    muted: !self.doc.flags().channel_muted(channel),
                }))
            }
            NormalVerb::ToggleChannelSolo => {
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
            NormalVerb::ToggleEffectBypass => {
                let Detail::Effect(id) = self.detail else {
                    return None;
                };
                Some(self.toggle_effect_bypass(id))
            }
            NormalVerb::OpenFilterGrooves => Some(self.open_groove_browser()),
            NormalVerb::ForkFilterGroove => Some(self.fork_active_filter_groove()),

            // --- Instrument / Lane / Placement verbs ---
            NormalVerb::OpenPresetBrowser => Some(self.open_preset_browser()),
            NormalVerb::AuditionLane => {
                let Detail::Lane(lane_id) = self.detail else {
                    return None;
                };
                Some(self.lane_audition(lane_id))
            }
            NormalVerb::LaneReplaceOrRename => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.lane_replace_or_rename(id))
            }
            NormalVerb::LaneAddTransform => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.lane_add_transform(id))
            }
            NormalVerb::LaneDelete => {
                let Detail::Lane(id) = self.detail else {
                    return None;
                };
                Some(self.request_delete_lane(id))
            }
            NormalVerb::ChainBypassOrJumpPrev => {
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
            NormalVerb::PlacementReplace => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.placement_replace(id))
            }
            NormalVerb::PlacementAddTransform => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.placement_add_transform(id))
            }
            NormalVerb::PlacementVary => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.vary_for_placement(id))
            }
            NormalVerb::PlacementFork => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.fork_for_placement(id))
            }
            NormalVerb::PlacementOpenLocal => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.apply(Action::OpenLocalScope {
                    placement: Some(id),
                }))
            }
            NormalVerb::PlacementClearExceptions => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.clear_all_placement_exceptions(id))
            }
            NormalVerb::PlacementAudition => {
                let Detail::Placement(id) = self.detail else {
                    return None;
                };
                Some(self.placement_audition(id))
            }

            // --- Take deck verbs ---
            NormalVerb::TakeToggleVisualMark => {
                self.take_toggle_visual_mark();
                Some(Ok(Outcome::default()))
            }
            NormalVerb::TakeDiscard => Some(self.request_discard_take()),
            NormalVerb::TakeLoadFile => {
                self.open_file_hub_for_take_load();
                Some(Ok(Outcome::default()))
            }

            // --- Graph deck verbs (Signal & Composition) ---
            NormalVerb::GraphToggleMode => {
                self.graph_toggle_mode();
                Some(Ok(Outcome::default()))
            }
            NormalVerb::GraphRouteOutput => self.signal_graph_route_output(),
            NormalVerb::GraphOpenAddPicker => Some(self.open_graph_add_picker()),
            NormalVerb::GraphAddModulation => Some(self.begin_workflow(WorkflowKind::Modulation)),
            NormalVerb::GraphUnlinkAll => self.signal_graph_unlink_all(),
            NormalVerb::CompAddTransform => self.comp_graph_add_transform(),
            NormalVerb::CompEditNode => self.comp_graph_edit_node(),

            // --- Devices deck verbs (Audio & MIDI) ---
            NormalVerb::DevicesPrevTab => {
                self.step_devices_tab(-1);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::DevicesNextTab => {
                self.step_devices_tab(1);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::AudioRescanDevices => Some(self.apply(Action::RescanAudio)),
            NormalVerb::MidiAddMapping => Some(self.open_midi_add_mapping_picker()),
            NormalVerb::MidiCycleProfileNext => Some(Ok(self.cycle_midi_profile(1))),
            NormalVerb::MidiCycleProfilePrev => Some(Ok(self.cycle_midi_profile(-1))),
            NormalVerb::MidiRescanPorts => Some(Ok(self.rescan_midi_ports())),
            NormalVerb::MidiToggleMappingInvert => {
                self.toggle_focused_midi_mapping_invert();
                Some(Ok(Outcome::default()))
            }
            NormalVerb::MidiClearUserMappings => {
                self.request_clear_midi_mappings();
                Some(Ok(Outcome::default()))
            }

            // --- Macros deck verbs ---
            NormalVerb::MacroSelectSlot(slot) => {
                self.select_macro_slot(usize::from(slot));
                Some(Ok(Outcome::default()))
            }
            NormalVerb::MacroAddBinding => {
                self.clamp_macro_binding_cursor();
                let slot = self.view_state.macro_cursor as u8;
                Some(self.open_macro_bind_picker(slot))
            }
            NormalVerb::MacroRename => {
                self.clamp_macro_binding_cursor();
                let slot = self.view_state.macro_cursor as u8;
                Some(self.begin_workflow(WorkflowKind::RenameMacro(slot)))
            }
            NormalVerb::MacroInvertBinding => self.invert_macro_focused(),
            NormalVerb::MacroClear => {
                self.clamp_macro_binding_cursor();
                let slot = self.view_state.macro_cursor as u8;
                Some(self.apply(Action::ClearMacro { index: slot }))
            }

            // --- Bank deck verbs ---
            NormalVerb::BankToggleMode => {
                self.bank_toggle_mode();
                Some(Ok(Outcome::default()))
            }
            NormalVerb::BankAddLaunchOrLane => Some(self.bank_parts_add()),
            NormalVerb::BankEditLaunchable => Some(self.bank_parts_edit_part()),
            NormalVerb::BankDropLaunchable => Some(self.bank_parts_drop_part()),
            NormalVerb::BankAuditionLaunch => Some(self.bank_parts_audition_part()),

            // --- Sample deck verbs ---
            NormalVerb::SampleScrubCoarsePrev => {
                self.scrub_sample_deck(-1, true, count);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::SampleScrubCoarseNext => {
                self.scrub_sample_deck(1, true, count);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::SampleToggleZeroSnap => {
                self.toggle_sample_zero_snap();
                Some(Ok(Outcome::default()))
            }
            NormalVerb::SampleClearSlices => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.clear_sample_slices(inst, zone, module))
            }
            NormalVerb::SampleRenameSlice => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.begin_rename_active_slice(inst, zone, module))
            }
            NormalVerb::SampleAuditionSlice => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.audition_active_sample_slice(inst, zone, module))
            }
            NormalVerb::SampleBrowseAssign => Some(self.sample_deck_browse_assign()),
            NormalVerb::SampleOpenEditPicker => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.open_sample_edit_picker(inst, zone, module))
            }
            NormalVerb::SampleTrim => self.sample_deck_trim(),
            NormalVerb::SampleNormalize => self.sample_deck_normalize(),
            NormalVerb::SampleSliceToKit => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.open_slice_to_kit_picker(inst, zone, module))
            }
            NormalVerb::SampleWriteRiffMetadata => self.sample_deck_write_riff(),

            // --- Rack (Instrument) deck verbs ---
            NormalVerb::RackPrevTab => {
                self.step_rack_tab(-1);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::RackNextTab => {
                self.step_rack_tab(1);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::RackAudition => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.audition_instrument_preview(id))
            }
            NormalVerb::RackRouteOutput => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.open_graph_route_instrument_picker(id))
            }
            NormalVerb::RackDeleteInstrument => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.request_delete_instrument(id))
            }
            NormalVerb::RackRenameFocused => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.rename_focused_rack_item(id))
            }
            NormalVerb::RackOpenWaveform => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.rack_open_waveform(id))
            }
            NormalVerb::RackTogglePin => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.rack_toggle_pin_active(id))
            }
            NormalVerb::RackPanelPrevPill => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.step_rack_panel_pill(id, -(count as isize));
                Some(Ok(Outcome::default()))
            }
            NormalVerb::RackPanelNextPill => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.step_rack_panel_pill(id, count as isize);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::RackAddModule => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.open_rack_add_module_picker(id))
            }
            NormalVerb::RackPatchbayPrevCable => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.cycle_patchbay_cable(id, -1);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::RackPatchbayNextCable => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.cycle_patchbay_cable(id, 1);
                Some(Ok(Outcome::default()))
            }
            NormalVerb::RackPatchbayConnect => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.rack_patchbay_connect(id)
            }
            NormalVerb::RackPatchbayEditCableAmount => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.rack_patchbay_edit_cable_amount(id)
            }
            NormalVerb::RackAddZone => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.open_rack_add_zone_picker(id))
            }
            NormalVerb::RackDuplicateZone => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.apply(Action::ZoneDuplicate {
                    instrument: Some(id),
                    name: None,
                }))
            }

            // --- Context-sensitive delete / unlink (`x`) ---
            NormalVerb::DeleteOrUnlink => self.execute_delete_or_unlink(scope),
        }
    }

    pub(crate) fn toggle_effect_bypass(&mut self, device: Id) -> Result<Outcome> {
        let bypassed = !self.effect(device).context("Effect missing")?.1.bypassed;
        self.apply(Action::SetEffectBypass { device, bypassed })
    }

    pub(crate) fn enter_step_insert(&mut self) -> Result<Outcome> {
        ensure!(
            self.can_edit_current_node_notes(),
            "Open a literal note source, variation, or local occurrence (o from Placement)"
        );
        if let Some(node_id) = self.selected_node {
            self.sync_kit_octave_for_node(node_id, self.scope, false);
        }
        self.clamp_note_voice();
        self.input.workspace_mode = crate::state::WorkspaceMode::Insert;
        self.status = "STEP INSERT · 1–8 degree · z–, notes · . rest · Esc normal".into();
        Ok(Outcome::default())
    }

    pub(super) fn edit_selected_node(&mut self) -> Result<Outcome> {
        let id = self.selected_node.context("Select a node to edit")?;
        self.begin_authoring(Draft::edit(self.doc.project(), id)?)
    }

    fn freeze_selected_node(&mut self) -> Result<Outcome> {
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
        let inst = lane.instrument;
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
            self.start_audition_on(node, inst, None)
        }
    }

    fn clear_step_or_delete_node(&mut self, scope: NormalScope) -> Result<Outcome> {
        if scope == NormalScope::PatternNotes {
            return self.clear_current_step();
        }
        let id = self.selected_node.context("Select a node to delete")?;
        self.request_delete_node(id)
    }

    pub(super) fn edit_arrange_target(&mut self) -> Result<Outcome> {
        if let Some(sec) = self.section_at_cursor() {
            return self.begin_workflow(WorkflowKind::EditSection(sec.section));
        }
        if let Some(lane_id) = self.selected_lane {
            return self.begin_workflow(WorkflowKind::RenameLane(lane_id));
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
                    return self.begin_workflow(WorkflowKind::RenameEffect(device));
                }
            }
            MixerSlot::Duck(idx) => {
                if let Some(id) = self.mixer_focused_duck(idx) {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
            }
            _ => {}
        }
        let ChannelRef::Channel(id) = self.selected_channel else {
            bail!("Master channel cannot be renamed");
        };
        self.begin_workflow(WorkflowKind::RenameChannel(id))
    }

    fn rename_channel_target(&mut self) -> Result<Outcome> {
        if let Some(ctrl) = self.control_descriptors().get(self.control_cursor) {
            match ctrl.target {
                ControlTarget::Effect(device) => {
                    return self.begin_workflow(WorkflowKind::RenameEffect(device));
                }
                ControlTarget::Duck(id)
                | ControlTarget::DuckDepth(id)
                | ControlTarget::DuckRecovery(id) => {
                    return self.begin_workflow(WorkflowKind::EditDuck(id));
                }
                _ => {}
            }
        }
        let Detail::Channel(ChannelRef::Channel(id)) = self.detail else {
            bail!("Master channel cannot be renamed");
        };
        self.begin_workflow(WorkflowKind::RenameChannel(id))
    }

    fn delete_focused_channel(&mut self) -> Result<Outcome> {
        let ch = match self.detail {
            Detail::Channel(ch) if self.deck_focused() => ch,
            _ => self.selected_channel,
        };
        let ChannelRef::Channel(id) = ch else {
            bail!("Master channel cannot be deleted");
        };
        self.request_delete_channel(id)
    }

    fn execute_backspace(&mut self) -> Result<Outcome> {
        if self
            .live
            .pending
            .iter()
            .any(|p| !matches!(p.change, cadence_core::live::Change::Song { .. }))
        {
            return self.apply(Action::CancelPending { all: false });
        }
        self.back()
    }

    fn execute_delete_or_unlink(&mut self, scope: NormalScope) -> Option<Result<Outcome>> {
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
            NormalScope::BankLaunch => Some(self.bank_parts_release_lane()),
            NormalScope::Sample => {
                let (inst, zone, module) = self.focused_sample_target()?;
                Some(self.delete_sample_slice_at_cursor(inst, zone, module))
            }
            NormalScope::DetailInstrumentPanel => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                Some(self.delete_focused_panel_module(id))
            }
            NormalScope::DetailInstrumentPatchbay => {
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
                self.rack_patchbay_delete_focused(id)
            }
            NormalScope::DetailInstrumentZones => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                let Detail::Instrument(id) = self.detail else {
                    return None;
                };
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
                self.status = "Press m to toggle bypass · X to delete effect".into();
                Some(Ok(Outcome::default()))
            }
            NormalScope::DetailChannel => {
                if let Some(result) = self.unlink_focused_control_link() {
                    return Some(result);
                }
                if let Some(ctrl) = self.control_descriptors().get(self.control_cursor).cloned() {
                    match ctrl.target {
                        ControlTarget::Effect(device) => {
                            return Some(self.apply(Action::DeleteEffect { device }));
                        }
                        ControlTarget::Param(ParamAddress::Send {
                            channel: ChannelRef::Channel(ch),
                            target,
                        }) => {
                            return Some(self.apply(Action::SetChannelSend {
                                channel: ch,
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
                                self.status = "Deleted duck · u restores it".into();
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
                        if let Some((ch, target)) = self.mixer_focused_send(idx) {
                            let res = self.apply(Action::SetChannelSend {
                                channel: ch,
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
                                self.status = "Deleted duck · u restores it".into();
                            }
                            return Some(res);
                        }
                    }
                    MixerSlot::Fader | MixerSlot::Pan | MixerSlot::Output => {
                        self.status =
                            "Press X to delete channel · j/k selects Insert/Send/Duck to remove"
                                .into();
                    }
                }
                Some(Ok(Outcome::default()))
            }
            NormalScope::ArrangePlacements | NormalScope::ArrangeEvaluated => {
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
            NormalScope::PatternValues => Some(self.delete_value_point()),
            NormalScope::PatternNotes => Some(self.delete_selected_voice()),
            NormalScope::PatternDerived => {
                self.status = "Derived node · H/L selects source · Enter/gs opens".into();
                Some(Ok(Outcome::default()))
            }
            NormalScope::PatternRhythm | NormalScope::PatternGenerator => {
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
    use cadence_core::mixer::{ChannelRef, EffectKind};
    use cadence_core::sampler::SampleLibrary;
    use std::collections::HashSet;

    #[test]
    fn normal_scope_classifies_all_26_scopes_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let save_path = dir.path().join("scopes.json");
        let lib = SampleLibrary::from_roots(&[], Some(&save_path));
        let mut app = App::new_with_library(Project::demo(), save_path, lib).unwrap();

        // Seed every entity kind required to reach all 26 scopes.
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
        app.apply(Action::CreateInstrument {
            name: "ScopeKit".into(),
            sound: workflow::SoundChoice::Template(RackTemplate::Kit),
            channel: None,
        })
        .unwrap();
        let scope_kit = app
            .project()
            .instruments
            .iter()
            .find(|i| i.name == "ScopeKit")
            .unwrap()
            .id;
        app.apply(Action::AddEffect {
            channel: ChannelRef::Master,
            kind: "filter".into(),
        })
        .unwrap();
        app.apply(Action::AddEffect {
            channel: ChannelRef::Master,
            kind: "delay".into(),
        })
        .unwrap();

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
        app.press_keys(["g", "a"]).unwrap();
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
        app.press_keys(["g", "p"]).unwrap();
        record(&app, NormalScope::PatternNotes);

        app.apply(Action::SelectNode { node: scope_val }).unwrap();
        app.press_keys(["g", "p"]).unwrap();
        record(&app, NormalScope::PatternValues);

        app.apply(Action::SelectNode { node: scope_rhy }).unwrap();
        app.press_keys(["g", "p"]).unwrap();
        record(&app, NormalScope::PatternRhythm);

        let derived_id = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Apply { .. }))
            .expect("derived node")
            .id;
        app.apply(Action::SelectNode { node: derived_id }).unwrap();
        app.press_keys(["g", "p"]).unwrap();
        record(&app, NormalScope::PatternDerived);

        app.apply(Action::SelectNode { node: scope_euc }).unwrap();
        app.press_keys(["g", "p"]).unwrap();
        record(&app, NormalScope::PatternGenerator);

        // 8. Mixer
        app.press_keys(["g", "m"]).unwrap();
        record(&app, NormalScope::Mixer);

        // 9-10. BankLaunch & BankMaterial
        app.press_keys(["g", "b"]).unwrap();
        record(&app, NormalScope::BankLaunch);
        app.press_keys(["v"]).unwrap();
        record(&app, NormalScope::BankMaterial);

        // 11. Take
        app.press_keys(["g", "t"]).unwrap();
        record(&app, NormalScope::Take);

        // 12-13. GraphSignal & GraphComposition
        app.press_keys(["g", "G"]).unwrap();
        app.view_state.graph_mode = GraphMode::Signal;
        record(&app, NormalScope::GraphSignal);
        app.press_keys(["v"]).unwrap();
        record(&app, NormalScope::GraphComposition);

        // 14. Sample
        app.open_instrument(scope_kit).unwrap();
        app.press_keys(["g", "w"]).unwrap();
        record(&app, NormalScope::Sample);

        // 15. Macros
        app.press_keys(["g", "k"]).unwrap();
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

        // 19. DetailLane
        let lane_id = app.project().lanes[0].id;
        app.show_detail(Detail::Lane(lane_id));
        record(&app, NormalScope::DetailLane);

        // 20. DetailChannel
        app.open_channel(ChannelRef::Master).unwrap();
        record(&app, NormalScope::DetailChannel);

        // 21-22. DetailEffect & DetailFilterEffect
        let filter_id = app
            .project()
            .mixer
            .channels
            .iter()
            .flat_map(|c| c.inserts.iter())
            .chain(app.project().mixer.master.inserts.iter())
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
            .expect("filter insert")
            .id;
        let delay_id = app
            .project()
            .mixer
            .channels
            .iter()
            .flat_map(|c| c.inserts.iter())
            .chain(app.project().mixer.master.inserts.iter())
            .find(|d| matches!(d.kind, EffectKind::Delay(_)))
            .expect("delay insert")
            .id;
        app.show_detail(Detail::Effect(delay_id));
        record(&app, NormalScope::DetailEffect);
        app.show_detail(Detail::Effect(filter_id));
        record(&app, NormalScope::DetailFilterEffect);

        // 23-25. DetailInstrumentPanel, DetailInstrumentPatchbay, DetailInstrumentZones
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();
        app.rack_ui.tab = RackTab::Panel;
        record(&app, NormalScope::DetailInstrumentPanel);
        app.rack_ui.tab = RackTab::Patchbay;
        record(&app, NormalScope::DetailInstrumentPatchbay);
        app.rack_ui.tab = RackTab::Zones;
        record(&app, NormalScope::DetailInstrumentZones);

        // 26. Global (when focused deck is Output monitor, which has no specialized scope)
        app.go_to_deck(layout::Deck::song(layout::DeckKind::Output));
        record(&app, NormalScope::Global);

        assert_eq!(
            observed.len(),
            NormalScope::ALL.len(),
            "Every single one of the 26 NormalScopes must be reachable; missing: {:?}",
            NormalScope::ALL
                .iter()
                .filter(|s| !observed.contains(s))
                .collect::<Vec<_>>()
        );
    }
}
