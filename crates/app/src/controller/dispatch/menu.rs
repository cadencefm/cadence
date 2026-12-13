//! Execute the selected operation with its captured musical subject.
use crate::radial::{PatternNoteTweak, PlacementQuickWrap, RadialCommand};
use crate::*;
use cadence_core::material::{Launchable, TransformOp};

impl RadialCommand {
    pub(super) fn execute(self, app: &mut App) -> Result<Outcome> {
        // A nested input retains its parent. A stage review closes on acceptance.
        if !matches!(
            self,
            Self::ResetParamDefault { .. } | Self::ExactParamInput { .. } | Self::FinishStaging(_)
        ) {
            app.close_radial();
        }
        match self {
            RadialCommand::Studio(command) => command.execute(app),
            // ── Shared Entity Verbs ──
            RadialCommand::RenameEntity(entity) => app.begin_rename_entity(entity),
            RadialCommand::DeleteEntity(entity) => app.request_delete_entity(entity),
            RadialCommand::ToggleEntityBypass(entity) => app.toggle_entity_bypass(entity),
            RadialCommand::ToggleEntityMute(entity) => app.toggle_entity_mute(entity),
            RadialCommand::ToggleEntitySolo(entity) => app.toggle_entity_solo(entity),

            // ── Arrange Placement ──
            RadialCommand::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => app.apply_pointer_op(crate::pointer::ScoreOp::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            RadialCommand::InspectPlacement { placement_id } => {
                app.select_placement(placement_id)?;
                Ok(Outcome::default())
            }
            RadialCommand::WrapPlacement { placement_id, wrap } => {
                let op = match wrap {
                    PlacementQuickWrap::TransposeUpOctave => {
                        TransformOp::Transpose { semitones: 12 }
                    }
                    PlacementQuickWrap::TransposeDownOctave => {
                        TransformOp::Transpose { semitones: -12 }
                    }
                    PlacementQuickWrap::Reverse => TransformOp::Reverse,
                    PlacementQuickWrap::Swing => TransformOp::Swing { amount: 0.18 },
                    PlacementQuickWrap::Chance => TransformOp::Chance {
                        probability: 0.75,
                        seed: 1,
                    },
                    PlacementQuickWrap::RatchetDouble => TransformOp::Ratchet { count: 2 },
                };
                app.apply(Action::Wrap {
                    site: ChainSite::Placement(placement_id),
                    transform: op,
                    side: Vec::new(),
                    name: None,
                })
            }
            RadialCommand::OpenWrapPlacementForm { placement_id } => {
                app.begin_wrap(ChainSite::Placement(placement_id))
            }
            RadialCommand::ForkPlacement { placement_id } => app.fork_for_placement(placement_id),
            RadialCommand::OwnSectionBlock {
                placement_id,
                start_step,
            } => {
                app.focus_score_block(placement_id, start_step)?;
                app.apply(Action::OwnSectionBlock {
                    placement: Some(placement_id),
                })
            }
            RadialCommand::RevertSectionBlock { placement_id } => {
                app.apply(Action::RevertSectionBlock {
                    placement: placement_id,
                })
            }
            RadialCommand::ClearPlacementExceptions { placement_id } => {
                app.clear_all_placement_exceptions(placement_id)
            }
            RadialCommand::DuplicatePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                ensure!(
                    app.lenses()
                        .score_hit(app.project(), lane_id, placement_id, start_step),
                    "Placement changed"
                );
                app.focus_score_block(placement_id, start_step)?;
                app.duplicate_selected_placement()
            }
            RadialCommand::BounceLane { lane_id } => {
                app.prepare_bounce(Some(BounceScope::Lane(lane_id)), None, true, None)
            }

            // ── Arrange Lane ──
            RadialCommand::CreateAndPlacePatternOnLane { lane_id } => {
                app.create_and_place_pattern_on_lane(lane_id, app.arrange_ui().step)
            }
            RadialCommand::PlaceExistingOnLane { lane_id } => {
                app.open_place_existing_on_lane_picker(lane_id, app.arrange_ui().step)
            }
            RadialCommand::AuditionLane { lane_id } => {
                if let Ok(out) = app.lane_audition(lane_id) {
                    Ok(out)
                } else if let Some(rack_id) = app.lane(lane_id).map(|l| l.rack) {
                    app.audition_rack_preview(rack_id)
                } else {
                    Ok(Outcome::default())
                }
            }
            RadialCommand::OpenRack { rack } => {
                app.open_rack(rack)?;
                Ok(Outcome::default())
            }
            RadialCommand::ToggleFoldSharedLanes => app.toggle_fold_shared_lanes(),

            // ── Arrange Section ──
            RadialCommand::EditSection { section_id } => {
                app.begin_workflow(WorkflowKind::EditSection(section_id))
            }
            RadialCommand::AppendSectionPass { section_id } => app.append_section_pass(section_id),

            // ── Pattern ──
            RadialCommand::CreateRootMaterial { tile, kind } => {
                app.create_root_material_in_tile(tile, kind)
            }

            RadialCommand::QuantizePatternNotes {
                node_id,
                step,
                mode,
            } => app.quantize_pattern_notes(node_id, step, mode),
            RadialCommand::OpenMaterialInPattern { node_id } => {
                app.select_node(node_id)?;
                app.show_workspace(Workspace::Pattern);
                Ok(Outcome::default())
            }
            RadialCommand::PlaceMaterialOnSelectedLane { node_id } => {
                let lane_id = app
                    .selected_lane()
                    .or_else(|| app.project().lanes.first().map(|l| l.id))
                    .context("No lane available to place material")?;
                app.place_existing_node_on_lane(lane_id, node_id, app.arrange_ui().step)
            }
            RadialCommand::AddMaterialToLaunch { node_id } => {
                let lane = app
                    .bank_slot()
                    .map(|slot| slot.lane)
                    .context("No lane available for launch slot")?;
                app.apply(Action::AddLaunchable {
                    lane,
                    entry: Launchable::new(node_id),
                })
            }
            RadialCommand::EditNodeDefinition { node_id } => {
                Draft::edit(app.project(), node_id).and_then(|d| app.begin_authoring(d))
            }
            RadialCommand::PatternTransform { node_id, op } => {
                app.apply_pattern_quick_transform(node_id, op)
            }
            RadialCommand::DerivePattern { node_id } => {
                app.begin_authoring(Draft::derive(Some(node_id)))
            }
            RadialCommand::ForkNode { node_id } => app.apply(Action::ForkNode {
                source: node_id,
                name: None,
            }),
            RadialCommand::AuditionNode { node_id } => app.toggle_node_audition(node_id, None),
            RadialCommand::TogglePatternGhosts => Ok(app.toggle_pattern_ghosts()),
            RadialCommand::PatternVoicing { op } => app.apply_phrase_voicing_op(op),
            RadialCommand::PatternStackVoice => app.stack_chord_voice(),
            RadialCommand::PatternTonnetz { op } => app.apply_phrase_plr(op),
            RadialCommand::PatternTieMerge => app.apply_phrase_tie_merge(),
            RadialCommand::PatternTupletSplit { divisor } => app.apply_phrase_tuplet_split(divisor),
            RadialCommand::PatternNoteTweak { step, tweak } => {
                app.set_cursor(step);
                match tweak {
                    PatternNoteTweak::VelocityUp => app.edit_selected_voice_velocity(0.10, false),
                    PatternNoteTweak::VelocityDown => {
                        app.edit_selected_voice_velocity(-0.10, false)
                    }
                    PatternNoteTweak::GateUp => app.edit_selected_voice_gate(0.25, false),
                    PatternNoteTweak::CycleCondition => app.cycle_step_condition(1),
                    PatternNoteTweak::CycleConditionPrev => app.cycle_step_condition(-1),
                    PatternNoteTweak::ProbabilityDown => {
                        app.edit_selected_voice_probability(-0.25, false)
                    }
                    PatternNoteTweak::RetriggerUp => app.edit_selected_voice_retrigger(1),
                    PatternNoteTweak::OffsetFineUp => {
                        app.edit_selected_voice_offset(1, false, false)
                    }
                }
            }
            RadialCommand::InsertPatternNote { step } => {
                app.set_cursor(step);
                app.stack_chord_voice()
            }
            RadialCommand::DeletePatternNote { step } => {
                app.set_cursor(step);
                app.delete_selected_voice()
            }
            RadialCommand::ToggleRhythmStep { node_id, step } => {
                app.edit_rhythm_step(node_id, step, crate::editing::RhythmChange::Toggle)
            }
            RadialCommand::ClearRhythmStep { node_id, step } => {
                app.edit_rhythm_step(node_id, step, crate::editing::RhythmChange::Clear)
            }
            RadialCommand::NewEuclideanNode => {
                use crate::drafts::pattern::NewKind;
                app.begin_authoring(Draft::new_source(NewKind::Euclidean, app.project()))
            }
            RadialCommand::SetNodeValueMode { node_id, mode } => {
                app.set_value_mode(node_id, Some(mode))
            }
            RadialCommand::DeleteValuePoint { node_id, step } => {
                app.choose_node(Some(node_id));
                app.set_cursor(step);
                app.delete_value_point()
            }
            RadialCommand::AssignValueToParam { node_id } => {
                let mut ctx = app.workflow_context();
                ctx.node = Some(node_id);
                app.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            RadialCommand::FreezeNode { node_id } => app.begin_freeze(node_id),
            RadialCommand::InspectNode { node_id } => {
                app.choose_node(Some(node_id));
                app.open_card_overlay(OverlayCard::Inspect, 0);
                Ok(Outcome::default())
            }

            // ── Rack Module / Cable / Zone ──
            RadialCommand::RackAddModule {
                rack_id,
                zone_id,
                kind,
            } => app.apply(Action::RackAddModule {
                rack: rack_id,
                zone: zone_id,
                kind,
                name: None,
            }),
            RadialCommand::RackTogglePinModule {
                rack_id,
                zone_id,
                module_id,
            } => Self::toggle_pin_module(app, rack_id, zone_id, module_id),
            RadialCommand::OpenPresetBrowser { rack_id } => {
                app.set_selected_rack(RackRef::Rack(rack_id));
                app.open_preset_browser()
            }
            RadialCommand::AuditionRack { rack_id } => app.audition_rack_preview(rack_id),
            RadialCommand::RackAddZone { rack_id } => app.open_rack_add_zone_picker(rack_id),

            RadialCommand::RackOpenWaveform { rack_id } => app.rack_open_waveform(rack_id),
            RadialCommand::RouteRack { rack_id } => app.open_graph_route_rack_picker(rack_id),

            // ── Effect ──
            RadialCommand::OpenGrooveBrowser { device_id } => {
                app.open_groove_browser_for(device_id)
            }
            RadialCommand::ForkGroove { device_id } => app.fork_filter_groove_to_pattern(device_id),
            RadialCommand::MoveEffect { device_id, delta } => {
                app.reorder_effect_in_rack(device_id, delta)
            }
            RadialCommand::MoveEffectRack { device_id } => {
                app.open_move_effect_rack_picker(device_id)
            }
            RadialCommand::ShowModLinks => app.open_focused_links_menu(),
            RadialCommand::AddEffect { rack, kind } => app.apply(Action::AddEffect { rack, kind }),
            RadialCommand::AddRackModulator { rack, kind } => app.apply(Action::RackAddModulator {
                rack,
                kind,
                name: None,
            }),
            RadialCommand::CycleRackModulatorTriggerLane { rack, modulator } => app
                .apply_pointer_op(crate::pointer::ChainOp::CycleRackModulatorTriggerLane {
                    rack,
                    modulator,
                }),
            RadialCommand::AddRackModLink {
                rack,
                from_mod,
                target,
            } => app.apply(Action::RackAddModLink {
                rack,
                from_mod,
                target,
                amount: 0.5,
            }),
            RadialCommand::FocusRackChain { rack, focus } => {
                app.apply_pointer_op(crate::pointer::ChainOp::FocusRackChain { rack, focus })
            }

            // ── Mixer Rack ──
            RadialCommand::OpenChainStage { node_id } => {
                app.select_node(node_id)?;
                Ok(Outcome::default())
            }
            RadialCommand::WrapChainStage { site } => app.begin_wrap(site),
            RadialCommand::UnwrapChainStage { site, node_id } => app.apply(Action::Unwrap {
                site,
                stage: node_id,
            }),
            RadialCommand::AddBusRack => app.begin_workflow(WorkflowKind::BusRack),
            RadialCommand::AddDuck { target } => {
                app.set_selected_rack(target);
                app.begin_workflow(WorkflowKind::Duck)
            }
            RadialCommand::CreateSend { rack } => {
                app.set_selected_rack(rack);
                app.begin_workflow(WorkflowKind::Send)
            }
            RadialCommand::ClearRackMeters { rack } => {
                app.apply(Action::ClearMeters { rack: Some(rack) })
            }

            // ── Sample Deck ──
            RadialCommand::Sample { target, command } => command.on_module(app, target),

            // ── Bank ──
            RadialCommand::BankOpenPattern { lane_idx, slot_idx } => {
                let Some(lane) = app.project().lanes.get(lane_idx) else {
                    return Ok(Outcome::default());
                };
                let node_id = slot_idx
                    .and_then(|s| lane.launch.get(s))
                    .or_else(|| lane.launch.first())
                    .map(|l| l.node)
                    .or_else(|| lane.placements.first().map(|p| p.node));
                if let Some(id) = node_id {
                    app.select_node(id)?;
                }
                Ok(Outcome::default())
            }
            RadialCommand::BankAudition { lane_idx, slot_idx } => {
                let slot = slot_idx.unwrap_or_else(|| app.bank_ui().slot_index());
                if app
                    .focus_bank_part(crate::workspace::BankTarget::Slot {
                        lane: lane_idx,
                        slot,
                    })
                    .is_none()
                {
                    return Ok(Outcome::default());
                }
                app.bank_parts_audition_part()
            }

            // ── Graph ──
            RadialCommand::GraphOpenNode(target) => app.open_graph_target(target),

            // ── Macros & Per-Parameter Bindings ──
            RadialCommand::MacroAddBinding { index } => app.open_macro_bind_picker(index),
            RadialCommand::ClearMacro { index } => app.apply(Action::ClearMacro { index }),
            RadialCommand::MidiLearnParam { address } => app.arm_midi_learn_param(address),
            RadialCommand::BindParamToMacro { address, slot } => app.apply(Action::BindMacro {
                index: slot,
                target: address,
                min: 0.0,
                max: 1.0,
            }),
            RadialCommand::AttachModulation { address, node } => {
                let mut ctx = app.workflow_context();
                ctx.mod_target = Some(address);
                if let Some(nid) = node {
                    ctx.node = Some(nid);
                }
                if let ParamRef::Macro { index } = address {
                    ctx.macro_slot = Some(index);
                }
                app.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            RadialCommand::UnlinkAllModulations { address } => {
                let ids: Vec<Id> = app
                    .project()
                    .modulations
                    .iter()
                    .filter(|m| m.target == address)
                    .map(|m| m.id)
                    .collect();
                let mut out = Outcome::default();
                for id in ids {
                    out.merge(app.apply(Action::DeleteModulation { modulation: id })?);
                }
                Ok(out)
            }
            RadialCommand::ResetParamDefault { address } => app.reset_param_default(address),
            RadialCommand::ExactParamInput { address } => {
                app.begin_param_value_input(address, String::new())
            }

            // ── Global Leader Commands ──
            RadialCommand::EnterJam => Ok(app.enter_jam()),
            RadialCommand::OpenLinksMenu => app.open_focused_links_menu(),
            RadialCommand::FollowSource => app.execute_go_follow_source(),
            RadialCommand::NavigateEdge { end } => {
                app.navigate_edge(end);
                app.normalize_focus();
                Ok(Outcome::default())
            }

            RadialCommand::WindowCycleFocus => {
                app.cycle_focus();
                Ok(Outcome::default())
            }
            RadialCommand::WindowTogglePin => {
                app.toggle_deck_pin()?;
                Ok(Outcome::default())
            }
            RadialCommand::WindowCloseDeck => {
                app.close_deck()?;
                Ok(Outcome::default())
            }
            RadialCommand::WindowOnlyDeck => {
                app.only_deck();
                Ok(Outcome::default())
            }
            RadialCommand::WindowFocusDir(dir) => {
                app.move_deck_focus(dir);
                Ok(Outcome::default())
            }
            RadialCommand::SetArrangeView(view) => app.set_arrange_view(view),
            RadialCommand::SetRackTab(tab) => {
                app.set_rack_tab(tab);
                Ok(Outcome::default())
            }
            RadialCommand::SetGraphMode(mode) => {
                app.set_graph_mode(mode);
                Ok(Outcome::default())
            }
            RadialCommand::SetDevicesTab(tab) => {
                app.select_devices_tab(tab);
                Ok(Outcome::default())
            }
            RadialCommand::TogglePhraseBloom => app.toggle_phrase_bloom_halo(None),
            RadialCommand::TogglePatternEditScope => match app.next_pattern_scope() {
                Some(crate::EditScope::Definition) => {
                    app.set_scope(crate::EditScope::Definition);
                    app.set_status("Scope · Node Definition");
                    Ok(Outcome::default())
                }
                Some(crate::EditScope::Placement(id)) => app.apply(Action::OpenLocalScope {
                    placement: Some(id),
                }),
                None => Ok(Outcome::default()),
            },
            RadialCommand::OpenSectionDetail { instance_id } => {
                app.open_section_detail(instance_id, true);
                Ok(Outcome::default())
            }
            RadialCommand::FinishStaging(choice) => app.apply(Action::FinishStaging { choice }),
            RadialCommand::SetValueInterpolation(mode) => {
                let id = app.selected_node().context("Select a value source")?;
                app.set_value_mode(id, mode)
            }

            // ── Shared / Generic ──
            RadialCommand::ResetDeckZoom { target } => {
                app.apply_pointer_op(crate::pointer::ViewportOp::ResetDeckZoom { target })
            }
            RadialCommand::ToggleRackPin { address } => app.rack_toggle_pin_address(address),
            RadialCommand::InvertMacroBinding { index, binding } => {
                app.invert_macro_binding(index, binding)
            }
            RadialCommand::SetTileKind { tile, kind } => {
                app.set_tile_kind(tile, kind);
                Ok(Outcome::default())
            }
            RadialCommand::AddTileKind(kind) => {
                app.split_tile(
                    app.layout().focus(),
                    crate::layout::SplitAxis::Horizontal,
                    Some(kind),
                )?;
                Ok(Outcome::default())
            }
            RadialCommand::BranchPattern {
                tile,
                node_id,
                preset,
            } => app.branch_pattern_node(tile, node_id, preset),
            RadialCommand::ClearPattern { node_id } => app.clear_pattern_node(node_id),
            RadialCommand::ClearPatternPitchRow { node_id, midi } => {
                app.clear_pattern_pitch_row(node_id, midi)
            }
            RadialCommand::KeepTakeSelection => app.keep_take_selection(),
        }
    }

    fn toggle_pin_module(
        app: &mut App,
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    ) -> Result<Outcome> {
        let patch = app.voice_patch(rack_id).context("Voice Rack missing")?;
        if let Some(pin_idx) = patch.panel_pins.iter().position(|pin| {
            matches!(
                pin.target,
                InstrumentParam::Module {
                    zone: z,
                    module: m,
                    ..
                } if z == zone_id && m == module_id
            )
        }) {
            return app.apply(Action::RackUnpinControl {
                rack: rack_id,
                index: pin_idx,
            });
        }
        let zone = patch.zone(zone_id).context("Zone missing")?;
        let module = zone.module(module_id).context("Module missing")?;
        let param = module
            .kind
            .tag()
            .params()
            .iter()
            .copied()
            .find(|p| p.is_automatable())
            .context("Module has no pinnable parameters")?;
        let target = InstrumentParam::Module {
            zone: zone_id,
            module: module_id,
            param,
        };
        let label = app.default_pin_label(patch, target);
        app.apply(Action::RackPinControl {
            rack: rack_id,
            pin: PanelPin { label, target },
        })
    }
}
