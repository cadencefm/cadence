//! Menu choices resolve to the same document, workspace and performance operations as direct input.
use crate::controller::dispatch::SelectionEdit;
use crate::controller::editor::{verbs, Reply};
use crate::editing::{NoteEdit, RhythmChange, StageEdit, StepEdit, VoiceEdit};
use crate::phrase_bloom::PhraseEdit;
use crate::radial::{NoteSculptField, PatternNoteTweak, PlacementQuickWrap, RadialCommand};
use crate::*;
use cadence_core::material::{Launchable, TransformOp};

impl PatternNoteTweak {
    fn edit(self) -> VoiceEdit {
        use PatternNoteTweak::*;
        let step = |field, delta| {
            VoiceEdit::Sculpt(
                field,
                NoteEdit::Step {
                    delta,
                    repeat: false,
                },
            )
        };
        match self {
            VelocityUp => step(NoteSculptField::Velocity, 0.10),
            VelocityDown => step(NoteSculptField::Velocity, -0.10),
            GateUp => step(NoteSculptField::Gate, 0.25),
            CycleCondition => VoiceEdit::Condition(1),
            CycleConditionPrev => VoiceEdit::Condition(-1),
            ProbabilityDown => step(NoteSculptField::Probability, -0.25),
            RetriggerUp => VoiceEdit::Retrigger(1),
            OffsetFineUp => VoiceEdit::Offset {
                direction: 1,
                grid: false,
                repeat: false,
            },
        }
    }
}

impl RadialCommand {
    pub(super) fn retain_menu(&self) -> bool {
        matches!(
            self,
            Self::ResetParamDefault { .. } | Self::ExactParamInput { .. } | Self::FinishStaging(_)
        )
    }

    pub(super) fn resolve(
        self,
        editor: &mut Editor,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<Reply> {
        use RadialCommand::*;
        let doc = playback.document();
        let project = doc.project();
        let w = editor.workspace();
        let selection = w.selection();
        let node = || selection.node().context("Select material");
        let step = w.arrange().step;
        let tile = w.layout().focus();
        let parameters = Parameters::for_edit(playback, assets, step);
        let stage = |op| Reply::Select(SelectionEdit::Stage(op));
        let phrase = |op| Reply::Select(SelectionEdit::Phrase(op));
        let note = |node, step, change| Reply::Select(SelectionEdit::Step { node, step, change });
        Ok(match self {
            Studio(command) => Reply::command(command),
            ToggleBypass(target) => Reply::command(Command::ToggleBypass(target)),
            ToggleMute(target) => Reply::command(Command::ToggleMute(target)),
            ToggleSolo(target) => Reply::command(Command::ToggleSolo(target)),
            OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => Reply::command(pointer::ScoreOp::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            WrapPlacement { placement_id, wrap } => {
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
                Reply::command(Action::Wrap {
                    site: ChainSite::Placement(placement_id),
                    transform: op,
                    side: Vec::new(),
                    name: None,
                })
            }

            OpenWrapPlacementForm { placement_id } => {
                editor.wrap_site(doc, ChainSite::Placement(placement_id), verbs::Wrap::Choose)?
            }
            ForkPlacement { placement_id } => {
                Reply::Select(SelectionEdit::ForkPlacement(placement_id))
            }
            OwnSectionBlock {
                placement_id,
                start_step,
            } => {
                editor.select_score_block(project, placement_id, start_step)?;
                Reply::command(StudioCommand::OwnSectionBlock(placement_id))
            }
            ClearPlacementExceptions { placement_id } => {
                Reply::Select(SelectionEdit::ClearExceptions(placement_id))
            }
            DuplicatePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                ensure!(
                    w.score_hit(project, lane_id, placement_id, start_step),
                    "Placement changed"
                );
                editor.select_score_block(project, placement_id, start_step)?;
                Reply::Select(SelectionEdit::DuplicatePlacement {
                    placement: placement_id,
                    lane: None,
                    step: None,
                })
            }
            BounceLane { lane_id } => Reply::command(Action::Bounce {
                scope: Some(BounceScope::Lane(lane_id)),
                name: None,
                create_lane: true,
                target: None,
            }),
            CreateAndPlacePatternOnLane { lane_id } => {
                Reply::Select(SelectionEdit::CreatePlacement {
                    lane: lane_id,
                    step,
                })
            }
            PlaceExistingOnLane { lane_id } => {
                editor.open_place_existing_on_lane_picker(doc, lane_id, step)?
            }
            AuditionLane { lane_id } => Reply::Audition(AuditionRequest::Lane(lane_id)),
            EditSection { section_id } => Reply::command(StudioCommand::Workflow(
                WorkflowKind::EditSection(section_id),
            )),
            AppendSectionPass { section_id } => {
                Reply::command(ScoreGesture::AppendPass(section_id))
            }
            CreateRootMaterial { tile, kind } => stage(StageEdit::Root { tile, kind }),
            QuantizePatternNotes {
                node_id,
                step,
                mode,
            } => stage(StageEdit::Quantize {
                node: node_id,
                step,
                mode,
            }),
            PlaceMaterialOnSelectedLane { node_id } => {
                let lane = selection
                    .lane()
                    .or_else(|| project.lanes.first().map(|l| l.id))
                    .context("No lane available to place material")?;
                Reply::Select(SelectionEdit::PlaceNode {
                    lane,
                    node: node_id,
                    step,
                })
            }
            AddMaterialToLaunch { node_id } => {
                let lane = w
                    .bank_slot(project)
                    .context("No lane available for launch slot")?
                    .lane;
                Reply::command(Action::AddLaunchable {
                    lane,
                    entry: Launchable::new(node_id),
                })
            }
            EditNodeDefinition { node_id } => {
                editor.begin_authoring(Draft::edit(project, node_id)?)?
            }
            PatternTransform { node_id, op } => stage(StageEdit::Transform { node: node_id, op }),
            DerivePattern { node_id } => editor.begin_authoring(Draft::derive(Some(node_id)))?,
            ForkNode { node_id } => Reply::command(Action::ForkNode {
                source: node_id,
                name: None,
            }),
            AuditionNode { node_id } => Reply::Audition(AuditionRequest::ToggleNode {
                node: node_id,
                rack: None,
            }),
            TogglePatternGhosts => Reply::command(pointer::MaterialOp::TogglePatternGhosts),
            PatternVoicing { op } => phrase(PhraseEdit::Voicing(Some(op))),
            PatternStackVoice => note(node()?, w.pattern_state().position.step(), StepEdit::Stack),
            PatternTonnetz { op } => phrase(PhraseEdit::Triad(op)),
            PatternTieMerge => phrase(PhraseEdit::Tie),
            PatternTupletSplit { divisor } => phrase(PhraseEdit::Split(divisor)),
            PatternNoteTweak { step, tweak } => note(node()?, step, StepEdit::Voice(tweak.edit())),
            InsertPatternNote { step } => note(node()?, step, StepEdit::Stack),
            DeletePatternNote { step } => Reply::Select(SelectionEdit::DeleteVoice {
                step,
                voice: w.pattern_state().position.voice(),
                midi: None,
            }),
            ToggleRhythmStep { node_id, step } => {
                note(node_id, step, StepEdit::Rhythm(RhythmChange::Toggle))
            }
            ClearRhythmStep { node_id, step } => {
                note(node_id, step, StepEdit::Rhythm(RhythmChange::Clear))
            }
            NewEuclideanNode => editor.begin_authoring(Draft::new_source(
                crate::drafts::pattern::NewKind::Euclidean,
                project,
            ))?,
            SetNodeValueMode { node_id, mode } => {
                stage(StageEdit::Interpolation(node_id, Some(mode)))
            }
            DeleteValuePoint { node_id, step } => w.delete_value_at(project, node_id, step)?,
            AssignValueToParam { node_id } => {
                editor.modulation_form(playback, assets, Some(node_id), None)?
            }
            InspectNode { node_id } => editor.inspect_node_card(project, node_id)?,
            RackAddModule {
                rack_id,
                zone_id,
                kind,
            } => Reply::command(Action::RackAddModule {
                rack: rack_id,
                zone: zone_id,
                kind,
                name: None,
            }),
            RackTogglePinModule {
                rack_id,
                zone_id,
                module_id,
            } => Reply::command(rack::toggle_module_pin(
                project, rack_id, zone_id, module_id,
            )?),
            AuditionRack { rack_id } => Reply::Audition(AuditionRequest::Rack(rack_id)),
            RackAddZone { rack_id } => editor.open_rack_add_zone_picker(project, rack_id)?,
            RackOpenWaveform { rack_id } => w.waveform(project, assets, rack_id),
            RouteRack { rack_id } => editor.open_graph_route_rack_picker(doc, rack_id)?,
            ForkGroove { device_id } => editor.fork_filter_groove(doc, assets, device_id)?,
            MoveEffect { device_id, delta } => {
                crate::controller::editor::control::reorder_effect(project, device_id, delta)?
            }
            MoveEffectRack { device_id } => editor.open_move_effect_rack_picker(doc, device_id)?,
            ShowModLinks | OpenLinksMenu => editor.open_focused_links_menu(playback, assets)?,
            AddRackModulator { rack, kind } => Reply::command(Action::RackAddModulator {
                rack,
                kind,
                name: None,
            }),
            CycleRackModulatorTriggerLane { rack, modulator } => {
                Reply::command(pointer::ChainOp::CycleRackModulatorTriggerLane { rack, modulator })
            }
            AddRackModLink {
                rack,
                from_mod,
                target,
            } => Reply::command(Action::RackAddModLink {
                rack,
                from_mod,
                target,
                amount: 0.5,
            }),
            FocusRackChain { rack, focus } => {
                Reply::command(pointer::ChainOp::FocusRackChain { rack, focus })
            }
            WrapChainStage { site } => editor.wrap_site(doc, site, verbs::Wrap::Choose)?,
            UnwrapChainStage { site, node_id } => Reply::command(Action::Unwrap {
                site,
                stage: node_id,
            }),
            AddBusRack => Reply::command(StudioCommand::Workflow(WorkflowKind::BusRack)),
            AddDuck { target } => {
                editor.rack_workflow(playback, assets, target, WorkflowKind::Duck)?
            }
            CreateSend { rack } => {
                editor.rack_workflow(playback, assets, rack, WorkflowKind::Send)?
            }
            ClearRackMeters { rack } => Reply::command(Action::ClearMeters { rack: Some(rack) }),
            BankOpenPattern { lane_idx, slot_idx } => {
                let Some(lane) = project.lanes.get(lane_idx) else {
                    return Ok(Reply::Done);
                };
                let node = slot_idx
                    .and_then(|i| lane.launch.get(i))
                    .or_else(|| lane.launch.first())
                    .map(|e| e.node)
                    .or_else(|| lane.placements.first().map(|p| p.node));
                node.map_or(Reply::Done, |id| {
                    Reply::command(StudioCommand::OpenNode(id))
                })
            }
            BankAudition { lane_idx, slot_idx } => {
                let slot = slot_idx.unwrap_or_else(|| w.bank().slot_index());
                editor.bank_audition(doc, lane_idx, slot)?
            }
            MacroAddBinding { index } => editor.open_macro_bind_picker(parameters, index)?,
            ClearMacro { index } => Reply::command(Action::ClearMacro { index }),
            MidiLearnParam { address } => Reply::Learn(Some(address)),
            BindParamToMacro { address, slot } => Reply::command(Action::BindMacro {
                index: slot,
                target: address,
                min: 0.,
                max: 1.,
            }),
            AttachModulation { address, node } => {
                editor.modulation_form(playback, assets, node, Some(address))?
            }
            UnlinkAllModulations { address } => {
                let cables = project
                    .modulations
                    .iter()
                    .filter(|m| m.target == address)
                    .map(|m| view::GraphCable::Modulation(m.id))
                    .collect::<Vec<_>>();
                if cables.is_empty() {
                    Reply::Done
                } else {
                    Reply::Select(SelectionEdit::Unlink(cables))
                }
            }
            ResetParamDefault { address } => Reply::command(HandGesture::Reset(address)),
            ExactParamInput { address } => Reply::OpenParameter(address),
            EnterJam => Reply::Jam(true),
            FollowSource => editor.follow_source(doc, parameters)?,
            NavigateEdge { end } => editor.navigate(doc, assets, navigation::Motion::Edge(end)),
            WindowCycleFocus => Reply::command(WorkspaceOp::NextTile(true)),
            WindowTogglePin => Reply::command(WorkspaceOp::ToggleTilePin(tile)),
            WindowCloseDeck => Reply::command(WorkspaceOp::CloseTile(tile)),
            WindowOnlyDeck => Reply::command(WorkspaceOp::OnlyFocused),
            WindowFocusDir(dir) => Reply::command(WorkspaceOp::MoveFocus(dir)),
            SetArrangeView(view) => Reply::command(Action::SetArrangeView { view }),
            TogglePhraseBloom => {
                Reply::command(pointer::MaterialOp::TogglePhraseBloom { tile: None })
            }
            TogglePatternEditScope => match w.next_pattern_scope(project) {
                Some(EditScope::Definition) => {
                    Reply::command(pointer::MaterialOp::SetMaterialEditScope {
                        tile,
                        scope: layout::MaterialEditScope::SharedSource,
                    })
                }
                Some(EditScope::Placement(id)) => Reply::command(Action::OpenLocalScope {
                    placement: Some(id),
                }),
                None => Reply::Done,
            },
            FinishStaging(choice) => Reply::command(Action::FinishStaging { choice }),
            SetValueInterpolation(mode) => stage(StageEdit::Interpolation(node()?, mode)),
            ResetDeckZoom { target } => {
                Reply::command(pointer::ViewportOp::ResetDeckZoom { target })
            }
            ToggleRackPin { address } => Reply::command(rack::toggle_pin(project, address)?),
            InvertMacroBinding { index, binding } => {
                parameters.macro_range(index, binding, false)?
            }
            SetTileKind { tile, kind } => Reply::command(WorkspaceOp::SetTileKind { tile, kind }),
            AddTileKind(kind) => Reply::command(WorkspaceOp::SplitTile {
                tile,
                axis: layout::SplitAxis::Horizontal,
                kind: Some(kind),
            }),
            BranchPattern {
                tile,
                node_id,
                preset,
            } => stage(StageEdit::Branch {
                tile,
                node: node_id,
                preset,
            }),
            ClearPattern { node_id } => stage(StageEdit::Clear(node_id)),
            ClearPatternPitchRow { node_id, midi } => stage(StageEdit::ClearPitch {
                node: node_id,
                midi,
            }),
            KeepTakeSelection => Reply::KeepMarkedTake,
        })
    }
}
