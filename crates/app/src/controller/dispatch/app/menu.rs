//! Menu choices resolve directly onto the same document, workspace and performance capability
//! handlers as direct input.
use crate::controller::dispatch::SelectionEdit;
use crate::controller::editor::control::ReorderOutcome;
use crate::controller::editor::input::prefixes::FollowSourceOutcome;
use crate::controller::editor::links::LinkMenuStart;
use crate::controller::editor::verbs;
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
}

impl App {
    pub(super) fn execute_radial(&mut self, command: RadialCommand) -> Result<Outcome> {
        use RadialCommand::*;
        let doc = self.playback.document();
        let project = doc.project();
        let w = self.editor.workspace();
        let selection = w.selection();
        let node = || selection.node().context("Select material");
        let step = w.arrange().step;
        let tile = w.layout().focus();
        match command {
            Studio(command) => self.execute_studio(command),
            ToggleBypass(target) => self.execute_toggle_bypass(target),
            ToggleMute(target) => self.change_mix(target, MixFlag::Mute, SwitchIntent::Toggle),
            ToggleSolo(target) => self.change_mix(target, MixFlag::Solo, SwitchIntent::Toggle),
            OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => self.execute_score_pointer(pointer::ScoreOp::OpenArrangePlacement {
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
                self.execute_authored(
                    MaterialEdit::Wrap {
                        site: ChainSite::Placement(placement_id),
                        transform: op,
                        side: Vec::new(),
                        name: None,
                    }
                    .into(),
                )
            }
            OpenWrapPlacementForm { placement_id } => {
                let sheet = self.editor.wrap_site(
                    self.playback.document(),
                    ChainSite::Placement(placement_id),
                    verbs::Wrap::Choose,
                )?;
                self.present_sheet(sheet)
            }
            ForkPlacement { placement_id } => {
                self.apply_selection_edit(SelectionEdit::ForkPlacement(placement_id))
            }
            OwnSectionBlock {
                placement_id,
                start_step,
            } => {
                let project = self.playback.document().project().clone();
                self.editor
                    .select_score_block(&project, placement_id, start_step)?;
                self.execute_authored(
                    ScoreEdit::OwnSectionBlock {
                        placement: Some(placement_id),
                    }
                    .into(),
                )
            }
            ClearPlacementExceptions { placement_id } => {
                self.apply_selection_edit(SelectionEdit::ClearExceptions(placement_id))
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
                let project = self.playback.document().project().clone();
                self.editor
                    .select_score_block(&project, placement_id, start_step)?;
                self.apply_selection_edit(SelectionEdit::DuplicatePlacement {
                    placement: placement_id,
                    lane: None,
                    step: None,
                })
            }
            BounceLane { lane_id } => self.execute_session(SessionOp::Bounce {
                scope: Some(BounceScope::Lane(lane_id)),
                name: None,
                create_lane: true,
                target: None,
            }),
            CreateAndPlacePatternOnLane { lane_id } => {
                self.apply_selection_edit(SelectionEdit::CreatePlacement {
                    lane: lane_id,
                    step,
                })
            }
            PlaceExistingOnLane { lane_id } => {
                let label = self.editor.open_place_existing_on_lane_picker(
                    self.playback.document(),
                    lane_id,
                    step,
                )?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            AuditionLane { lane_id } => self.audition(AuditionRequest::Lane(lane_id)),
            EditSection { section_id } => self.execute_studio(StudioCommand::Workflow(
                WorkflowKind::EditSection(section_id),
            )),
            AppendSectionPass { section_id } => {
                self.execute_authored(ScoreGesture::AppendPass(section_id).into())
            }
            CreateRootMaterial { tile, kind } => {
                self.apply_selection_edit(SelectionEdit::Stage(StageEdit::Root { tile, kind }))
            }
            QuantizePatternNotes {
                node_id,
                step,
                mode,
            } => self.apply_selection_edit(SelectionEdit::Stage(StageEdit::Quantize {
                node: node_id,
                step,
                mode,
            })),
            PlaceMaterialOnSelectedLane { node_id } => {
                let lane = selection
                    .lane()
                    .or_else(|| project.lanes.first().map(|l| l.id))
                    .context("No lane available to place material")?;
                self.apply_selection_edit(SelectionEdit::PlaceNode {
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
                self.execute_authored(
                    ScoreEdit::AddLaunchable {
                        lane,
                        entry: Launchable::new(node_id),
                    }
                    .into(),
                )
            }
            EditNodeDefinition { node_id } => {
                let sheet = self.editor.begin_authoring(Draft::edit(project, node_id)?);
                self.present_sheet(sheet)
            }
            PatternTransform { node_id, op } => {
                self.apply_selection_edit(SelectionEdit::Stage(StageEdit::Transform {
                    node: node_id,
                    op,
                }))
            }
            DerivePattern { node_id } => {
                let sheet = self.editor.begin_authoring(Draft::derive(Some(node_id)));
                self.present_sheet(sheet)
            }
            ForkNode { node_id } => self.execute_authored(
                MaterialEdit::ForkNode {
                    source: node_id,
                    name: None,
                }
                .into(),
            ),
            AuditionNode { node_id } => self.audition(AuditionRequest::ToggleNode {
                node: node_id,
                rack: None,
            }),
            TogglePatternGhosts => {
                self.execute_material_pointer(pointer::MaterialOp::TogglePatternGhosts)
            }
            PatternVoicing { op } => {
                self.apply_selection_edit(SelectionEdit::Phrase(PhraseEdit::Voicing(Some(op))))
            }
            PatternStackVoice => {
                let id = node()?;
                let step = w.pattern_state().position.step();
                self.apply_selection_edit(SelectionEdit::Step {
                    node: id,
                    step,
                    change: StepEdit::Stack,
                })
            }
            PatternTonnetz { op } => {
                self.apply_selection_edit(SelectionEdit::Phrase(PhraseEdit::Triad(op)))
            }
            PatternTieMerge => self.apply_selection_edit(SelectionEdit::Phrase(PhraseEdit::Tie)),
            PatternTupletSplit { divisor } => {
                self.apply_selection_edit(SelectionEdit::Phrase(PhraseEdit::Split(divisor)))
            }
            PatternNoteTweak { step, tweak } => {
                let id = node()?;
                self.apply_selection_edit(SelectionEdit::Step {
                    node: id,
                    step,
                    change: StepEdit::Voice(tweak.edit()),
                })
            }
            InsertPatternNote { step } => {
                let id = node()?;
                self.apply_selection_edit(SelectionEdit::Step {
                    node: id,
                    step,
                    change: StepEdit::Stack,
                })
            }
            DeletePatternNote { step } => {
                let voice = w.pattern_state().position.voice();
                self.apply_selection_edit(SelectionEdit::DeleteVoice {
                    step,
                    voice,
                    midi: None,
                })
            }
            ToggleRhythmStep { node_id, step } => self.apply_selection_edit(SelectionEdit::Step {
                node: node_id,
                step,
                change: StepEdit::Rhythm(RhythmChange::Toggle),
            }),
            ClearRhythmStep { node_id, step } => self.apply_selection_edit(SelectionEdit::Step {
                node: node_id,
                step,
                change: StepEdit::Rhythm(RhythmChange::Clear),
            }),
            NewEuclideanNode => {
                let sheet = self.editor.begin_authoring(Draft::new_source(
                    crate::drafts::pattern::NewKind::Euclidean,
                    project,
                ));
                self.present_sheet(sheet)
            }
            SetNodeValueMode { node_id, mode } => self.apply_selection_edit(SelectionEdit::Stage(
                StageEdit::Interpolation(node_id, Some(mode)),
            )),
            DeleteValuePoint { node_id, step } => {
                match w.delete_value_at(project, node_id, step)? {
                    Some(edit) => self.execute_authored(edit.into()),
                    None => {
                        self.set_status("This is a held/interpolated value, not an authored point");
                        Ok(Outcome::default())
                    }
                }
            }
            AssignValueToParam { node_id } => {
                let sheet = self.editor.modulation_form(
                    &self.playback,
                    &self.assets,
                    Some(node_id),
                    None,
                )?;
                self.present_sheet(sheet)
            }
            InspectNode { node_id } => {
                let project = self.playback.document().project().clone();
                let label = self.editor.inspect_node_card(&project, node_id)?;
                self.set_status(label);
                Ok(Outcome::default())
            }
            RackAddModule {
                rack_id,
                zone_id,
                kind,
            } => self.execute_authored(
                RackOp::AddModule {
                    rack: rack_id,
                    zone: zone_id,
                    kind,
                    name: None,
                }
                .into(),
            ),
            RackTogglePinModule {
                rack_id,
                zone_id,
                module_id,
            } => {
                let op = rack::toggle_module_pin(project, rack_id, zone_id, module_id)?;
                self.execute_authored(op.into())
            }
            AuditionRack { rack_id } => self.audition(AuditionRequest::Rack(rack_id)),
            RackAddZone { rack_id } => {
                let project = self.playback.document().project().clone();
                let label = self.editor.open_rack_add_zone_picker(&project, rack_id)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            RackOpenWaveform { rack_id } => match w.waveform(project, &self.assets, rack_id) {
                Some(visit) => self.visit(visit),
                None => {
                    self.set_status("Add a Sampler module to open its waveform");
                    Ok(Outcome::default())
                }
            },
            RouteRack { rack_id } => {
                let label = self
                    .editor
                    .open_graph_route_rack_picker(self.playback.document(), rack_id)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            ForkGroove { device_id } => {
                let edit = self.editor.fork_filter_groove(
                    self.playback.document(),
                    &self.assets,
                    device_id,
                )?;
                self.apply_selection_edit(edit)
            }
            MoveEffect { device_id, delta } => {
                match crate::controller::editor::control::reorder_effect(project, device_id, delta)?
                {
                    ReorderOutcome::Edge(msg) => {
                        self.set_status(msg);
                        Ok(Outcome::default())
                    }
                    ReorderOutcome::Move(op) => self.execute_authored(op.into()),
                }
            }
            MoveEffectRack { device_id } => {
                let label = self
                    .editor
                    .open_move_effect_rack_picker(self.playback.document(), device_id)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            ShowModLinks | OpenLinksMenu => {
                match self
                    .editor
                    .open_focused_links_menu(&self.playback, &self.assets)?
                {
                    LinkMenuStart::Done => Ok(Outcome::default()),
                    LinkMenuStart::Message(msg) => {
                        self.feedback.show(msg);
                        Ok(Outcome::default())
                    }
                    LinkMenuStart::Offer(picker) => {
                        let label = self.editor.open_picker(*picker);
                        self.feedback.show(label);
                        Ok(Outcome::default())
                    }
                    LinkMenuStart::EditDuck(id) => {
                        self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditDuck(id)))
                    }
                }
            }
            AddRackModulator { rack, kind } => self.execute_authored(
                RackOp::AddModulator {
                    rack,
                    kind,
                    name: None,
                }
                .into(),
            ),
            CycleRackModulatorTriggerLane { rack, modulator } => {
                self.execute_chain_pointer(pointer::ChainOp::CycleRackModulatorTriggerLane {
                    rack,
                    modulator,
                })
            }
            AddRackModLink {
                rack,
                from_mod,
                target,
            } => self.execute_authored(
                RackOp::AddModLink {
                    rack,
                    from_mod,
                    target,
                    amount: 0.5,
                }
                .into(),
            ),
            FocusRackChain { rack, focus } => {
                self.execute_chain_pointer(pointer::ChainOp::FocusRackChain { rack, focus })
            }
            WrapChainStage { site } => {
                let sheet =
                    self.editor
                        .wrap_site(self.playback.document(), site, verbs::Wrap::Choose)?;
                self.present_sheet(sheet)
            }
            UnwrapChainStage { site, node_id } => self.execute_authored(
                MaterialEdit::Unwrap {
                    site,
                    stage: node_id,
                }
                .into(),
            ),
            AddBusRack => self.execute_studio(StudioCommand::Workflow(WorkflowKind::BusRack)),
            AddDuck { target } => {
                let sheet = self.editor.rack_workflow(
                    &self.playback,
                    &self.assets,
                    target,
                    WorkflowKind::Duck,
                )?;
                self.present_sheet(sheet)
            }
            CreateSend { rack } => {
                let sheet = self.editor.rack_workflow(
                    &self.playback,
                    &self.assets,
                    rack,
                    WorkflowKind::Send,
                )?;
                self.present_sheet(sheet)
            }
            ClearRackMeters { rack } => self.execute_live(LiveOp::ClearMeters { rack: Some(rack) }),
            BankOpenPattern { lane_idx, slot_idx } => {
                let Some(lane) = project.lanes.get(lane_idx) else {
                    return Ok(Outcome::default());
                };
                let node = slot_idx
                    .and_then(|i| lane.launch.get(i))
                    .or_else(|| lane.launch.first())
                    .map(|e| e.node)
                    .or_else(|| lane.placements.first().map(|p| p.node));
                match node {
                    Some(id) => self.execute_view(ViewOp::SelectNode { node: id }),
                    None => Ok(Outcome::default()),
                }
            }
            BankAudition { lane_idx, slot_idx } => {
                let slot = slot_idx.unwrap_or_else(|| w.bank().slot_index());
                let outcome =
                    self.editor
                        .bank_audition(self.playback.document(), lane_idx, slot)?;
                self.execute_bank_verb(outcome)
            }
            MacroAddBinding { index } => {
                let params = Parameters::for_edit(&self.playback, &self.assets, step);
                let label = self.editor.open_macro_bind_picker(params, index)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            ClearMacro { index } => self.execute_authored(ParamOp::ClearMacro { index }.into()),
            MidiLearnParam { address } => self.midi_learn(Some(address)),
            BindParamToMacro { address, slot } => self.execute_authored(
                ParamOp::BindMacro {
                    index: slot,
                    target: address,
                    min: 0.,
                    max: 1.,
                }
                .into(),
            ),
            AttachModulation { address, node } => {
                let sheet = self.editor.modulation_form(
                    &self.playback,
                    &self.assets,
                    node,
                    Some(address),
                )?;
                self.present_sheet(sheet)
            }
            UnlinkAllModulations { address } => {
                let cables = project
                    .modulations
                    .iter()
                    .filter(|m| m.target == address)
                    .map(|m| view::GraphCable::Modulation(m.id))
                    .collect::<Vec<_>>();
                if cables.is_empty() {
                    Ok(Outcome::default())
                } else {
                    self.apply_selection_edit(SelectionEdit::Unlink(cables))
                }
            }
            ResetParamDefault { address } => {
                self.execute_authored(HandGesture::Reset(address).into())
            }
            ExactParamInput { address } => self.open_parameter_input(address),
            EnterJam => self.change_performance_mode(true),
            FollowSource => {
                let params = Parameters::for_edit(&self.playback, &self.assets, step);
                match self
                    .editor
                    .follow_source(self.playback.document(), params)?
                {
                    FollowSourceOutcome::OpenNode(id) => {
                        self.execute_view(ViewOp::SelectNode { node: id })
                    }
                    FollowSourceOutcome::Message(msg) => {
                        self.set_status(msg);
                        Ok(Outcome::default())
                    }
                }
            }
            NavigateEdge { end } => {
                let outcome = self.editor.navigate(
                    self.playback.document(),
                    &self.assets,
                    navigation::Motion::Edge(end),
                );
                self.execute_navigate(outcome)
            }
            WindowCycleFocus => self.execute_view(ViewOp::Workspace(WorkspaceOp::NextTile(true))),
            WindowTogglePin => {
                self.execute_view(ViewOp::Workspace(WorkspaceOp::ToggleTilePin(tile)))
            }
            WindowCloseDeck => self.execute_view(ViewOp::Workspace(WorkspaceOp::CloseTile(tile))),
            WindowOnlyDeck => self.execute_view(ViewOp::Workspace(WorkspaceOp::OnlyFocused)),
            WindowFocusDir(dir) => {
                self.execute_view(ViewOp::Workspace(WorkspaceOp::MoveFocus(dir)))
            }
            SetArrangeView(view) => self.execute_view(ViewOp::SetArrangeView { view }),
            TogglePhraseBloom => {
                self.execute_material_pointer(pointer::MaterialOp::TogglePhraseBloom { tile: None })
            }
            TogglePatternEditScope => match w.next_pattern_scope(project) {
                Some(EditScope::Definition) => {
                    self.execute_material_pointer(pointer::MaterialOp::SetMaterialEditScope {
                        tile,
                        scope: layout::MaterialEditScope::SharedSource,
                    })
                }
                Some(EditScope::Placement(id)) => self.execute_view(ViewOp::OpenLocalScope {
                    placement: Some(id),
                }),
                None => Ok(Outcome::default()),
            },
            FinishStaging(choice) => self.execute_live(LiveOp::FinishStaging { choice }),
            SetValueInterpolation(mode) => {
                let id = node()?;
                self.apply_selection_edit(SelectionEdit::Stage(StageEdit::Interpolation(id, mode)))
            }
            ResetDeckZoom { target } => {
                self.execute_viewport_pointer(pointer::ViewportOp::ResetDeckZoom { target })
            }
            ToggleRackPin { address } => {
                let op = rack::toggle_pin(project, address)?;
                self.execute_authored(op.into())
            }
            InvertMacroBinding { index, binding } => {
                let op = Parameters::for_edit(&self.playback, &self.assets, step)
                    .macro_range(index, binding, false)?;
                self.execute_authored(op.into())
            }
            SetTileKind { tile, kind } => {
                self.execute_view(ViewOp::Workspace(WorkspaceOp::SetTileKind { tile, kind }))
            }
            AddTileKind(kind) => self.execute_view(ViewOp::Workspace(WorkspaceOp::SplitTile {
                tile,
                axis: layout::SplitAxis::Horizontal,
                kind: Some(kind),
            })),
            BranchPattern {
                tile,
                node_id,
                preset,
            } => self.apply_selection_edit(SelectionEdit::Stage(StageEdit::Branch {
                tile,
                node: node_id,
                preset,
            })),
            ClearPattern { node_id } => {
                self.apply_selection_edit(SelectionEdit::Stage(StageEdit::Clear(node_id)))
            }
            ClearPatternPitchRow { node_id, midi } => {
                self.apply_selection_edit(SelectionEdit::Stage(StageEdit::ClearPitch {
                    node: node_id,
                    midi,
                }))
            }
            KeepTakeSelection => self.keep_marked_take(),
        }
    }
}
