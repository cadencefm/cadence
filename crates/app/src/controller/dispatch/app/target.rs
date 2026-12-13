//! Target-verb routing across all normal workspace scopes, executing directly
//! through the owning capability methods without an untyped reply switchboard.
use crate::commands::{NormalScope, TargetVerb};
use crate::controller::dispatch::SelectionEdit;
use crate::controller::editor::input::manipulate::{
    MixRenameTarget, MixResetOutcome, UnlinkOutcome,
};
use crate::controller::editor::rack::RackRenameTarget;
use crate::controller::editor::RowAction;
use crate::live_session::MixFlag;
use crate::pointer::HoveredEntity;
use crate::*;

impl App {
    pub(super) fn execute_target_verb(
        &mut self,
        verb: TargetVerb,
        modifiers: KeyModifiers,
    ) -> Result<Outcome> {
        use NormalScope::*;
        use TargetVerb::*;
        let doc = self.playback.document();
        let project = doc.project();
        let w = self.editor.workspace();
        let scope = self
            .editor
            .normal_scope(project, self.hardware.capture().devices().tab);
        let selected = w.selection();
        let hover = w.hovered_context();
        let entity = hover.as_ref().and_then(|h| h.entity.as_ref());
        let param = hover.as_ref().and_then(|h| h.param);
        let step = w.arrange().step;
        let at = Parameters::for_edit(&self.playback, &self.assets, step);
        let controls = Controls::new(w, at, doc.flags());
        let selected_node = || selected.node().context("Select material");
        let track = || w.detail_rack_for_action();
        let voice = || match track() {
            RackRef::Rack(id) if project.voice_patch(id).is_some() => Ok(id),
            _ => bail!("Select a voice Rack"),
        };
        let hovered_lane = match entity {
            Some(
                HoveredEntity::ArrangePlacement { lane_id, .. }
                | HoveredEntity::ArrangeLane { lane_id },
            ) => Some(*lane_id),
            Some(HoveredEntity::OrbitPlacement(at)) => Some(at.lane),
            _ => None,
        };
        match verb {
            AuditionTarget if self.playback.is_any_auditioning() => {
                return self.execute_live(LiveOp::StopAudition)
            }
            ExactValueEntry | ResetDefault if param.is_some() => {
                let address = param.context("Missing parameter")?;
                return if verb == ResetDefault {
                    self.execute_authored(HandGesture::Reset(address).into())
                } else if let ParamRef::Effect {
                    device,
                    param: EffectParam::EnvPattern,
                } = address
                {
                    self.browse_grooves(Some(device))
                } else {
                    self.open_parameter_input(address)
                };
            }
            RenameOrProperties => {
                if let Some(id) = entity.and_then(|item| item.rename_target(project, w)) {
                    return self.execute_studio(StudioCommand::RenameEntity(id));
                }
            }
            MuteOrBypass | SoloTarget => {
                let flag = if verb == MuteOrBypass {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                if let Some(lane) = hovered_lane {
                    return self.change_mix(MixTarget::Lane(lane), flag, SwitchIntent::Toggle);
                }
                if let Some(toggle) = entity.and_then(|item| item.switch(flag)) {
                    return self.apply_switch(toggle);
                }
            }
            _ => {}
        }
        if scope == Bank
            && !w.bank_target_is_material()
            && !matches!(verb, PlayFromTarget | MidiLearn)
        {
            let outcome = self.editor.bank_verb(
                self.playback.document(),
                verb,
                modifiers.contains(KeyModifiers::SHIFT),
            )?;
            return self.execute_bank_verb(outcome);
        }
        if matches!(scope, GraphSignal | GraphComposition)
            && matches!(
                verb,
                DeleteOrClear
                    | DeleteContainer
                    | RenameOrProperties
                    | ExactValueEntry
                    | ComposeOrCreate
                    | ActivateOrOpen
            )
        {
            let outcome = self.editor.graph_verb(&self.playback, &self.assets, verb)?;
            return self.execute_graph_verb(outcome);
        }
        if scope == Sample
            && !matches!(verb, MuteOrBypass | SoloTarget | PlayFromTarget | MidiLearn)
        {
            let outcome = verb.sample(&self.playback, self.editor.workspace(), &self.assets)?;
            return self.execute_sample_verb(outcome);
        }
        if scope == Macros && !matches!(verb, SoloTarget | PlayFromTarget | MidiLearn) {
            let outcome = self.editor.macro_verb(&self.playback, &self.assets, verb)?;
            return self.execute_macro_verb(outcome);
        }
        if matches!(scope, DevicesAudio | DevicesMidi)
            && matches!(
                verb,
                ExactValueEntry
                    | ActivateOrOpen
                    | ResetDefault
                    | DeleteOrClear
                    | DeleteContainer
                    | MuteOrBypass
                    | RenameOrProperties
                    | ComposeOrCreate
            )
        {
            let outcome =
                self.editor
                    .device_verb(&self.playback, &self.assets, &self.hardware, verb)?;
            return self.execute_device_verb(outcome);
        }
        let selected_row = controls.selected_target();
        let is_pattern = matches!(
            scope,
            PatternNotes | PatternRhythm | PatternValues | PatternDerived | PatternGenerator
        );
        let is_score = matches!(scope, ArrangePlacements | ArrangeEvaluated);
        let score_target = doc
            .placed_section_at(step)
            .map(|s| EntityRef::Section(s.section))
            .or_else(|| selected.lane().map(EntityRef::Lane));
        let cursor_step = w.pattern_state().position.step();
        let cursor_voice = w.pattern_state().position.voice();
        let material = is_pattern || scope == Bank;
        let placement = selected.placement();

        match verb {
            PlayFromTarget => {
                let target = match entity {
                    Some(HoveredEntity::ArrangeStep { step }) => *step,
                    Some(HoveredEntity::ArrangePlacement { start_step, .. }) => *start_step,
                    Some(HoveredEntity::OrbitPlacement(at)) => at.song_step,
                    Some(HoveredEntity::ArrangeSection { instance_id }) => {
                        project
                            .instance(*instance_id)
                            .context("Section no longer exists")?
                            .start_step
                    }
                    _ if scope == Take => project
                        .bar_map()
                        .bar_start(self.playback.takes().cursor_bar())
                        as u32,
                    _ => step,
                };
                let clamped = (target as usize).min(project.arrangement_steps().saturating_sub(1));
                self.execute_live(LiveOp::CueSong {
                    step: clamped,
                    play: true,
                })
            }
            MidiLearn => self.midi_learn(param),
            MuteOrBypass | SoloTarget => {
                let flag = if verb == MuteOrBypass {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                match w.switch(project, scope, flag, selected_row) {
                    Some(action) => self.apply_switch(action),
                    None => Ok(Outcome::default()),
                }
            }
            ExactValueEntry if is_score => {
                if let Some(id) = placement
                    .filter(|_| !matches!(entity, Some(HoveredEntity::ArrangeSection { .. })))
                {
                    let prompt = self
                        .fields()
                        .begin_placement_start_value_input(id, String::new())?;
                    return Ok(self.present_prompt(prompt));
                }
                self.edit_score_target(score_target)
            }
            ExactValueEntry if scope == PatternValues => {
                let prompt = self.fields().begin_value_input(String::new())?;
                Ok(self.present_prompt(prompt))
            }
            ExactValueEntry
                if scope == PatternNotes
                    && w.material_context(project)
                        .notes_at(cursor_step)
                        .is_ok_and(|voices| !voices.is_empty()) =>
            {
                let id = selected_node()?;
                let prompt = self.fields().begin_note_sculpt_value_input(
                    id,
                    cursor_step,
                    radial::NoteSculptField::Velocity,
                )?;
                Ok(self.present_prompt(prompt))
            }
            ExactValueEntry | RenameOrProperties if material => {
                if is_pattern {
                    w.material_state().edit_scope.ensure_stage_editable()?;
                }
                let id = selected_node()?;
                let sheet = self.editor.begin_authoring(Draft::edit(project, id)?);
                self.present_sheet(sheet)
            }
            ExactValueEntry if scope == DetailRackPatchbay => {
                let rack = voice()?;
                let project = self.playback.document().project().clone();
                let outcome =
                    self.editor
                        .patch_command(&project, rack, rack::PatchCommand::Amount)?;
                self.execute_patch_outcome(outcome)
            }
            ExactValueEntry => self.execute_open_current(),
            RenameOrProperties if is_score => self.edit_score_target(score_target),
            RenameOrProperties => match scope {
                DetailRackPanel | DetailRackPatchbay | DetailRackZones => {
                    let rack = voice()?;
                    match self
                        .editor
                        .rename_rack_target(&self.playback, &self.assets, rack)?
                    {
                        RackRenameTarget::Entity(entity) => {
                            self.execute_studio(StudioCommand::RenameEntity(entity))
                        }
                        RackRenameTarget::EditDuck(id) => {
                            self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditDuck(id)))
                        }
                        RackRenameTarget::Prompt(prompt) => Ok(self.present_prompt(prompt)),
                    }
                }
                DetailEffect | DetailFilterEffect => {
                    self.execute_studio(StudioCommand::RenameEffect)
                }
                Mixer | DetailRackBus => match w.rename_mix_target(selected_row) {
                    MixRenameTarget::Entity(entity) => {
                        self.execute_studio(StudioCommand::RenameEntity(entity))
                    }
                    MixRenameTarget::EditDuck(id) => {
                        self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditDuck(id)))
                    }
                },
                _ => self.execute_studio(StudioCommand::SONG_PROPERTIES),
            },
            AuditionTarget if material => {
                let id = selected_node()?;
                self.execute_live(LiveOp::Audition {
                    node: id,
                    length: None,
                })
            }
            AuditionTarget if is_score || scope == Orbit => {
                match placement
                    .map(AuditionRequest::Placement)
                    .or_else(|| selected.lane().map(AuditionRequest::Lane))
                {
                    Some(req) => self.audition(req),
                    None => Ok(Outcome::default()),
                }
            }
            AuditionTarget => match w.active_voice_rack(project) {
                Some(rack) => self.audition(AuditionRequest::Rack(rack)),
                None => Ok(Outcome::default()),
            },
            DuplicateOrDerive if is_score && w.arrange().selection().has_placements() => {
                self.apply_selection_edit(SelectionEdit::DuplicatePlacements)
            }
            DuplicateOrDerive | DeriveTransform if is_score => {
                let Some(placement) = placement else {
                    self.set_status("No placement under cursor");
                    return Ok(Outcome::default());
                };
                self.apply_selection_edit(SelectionEdit::DuplicatePlacement {
                    placement,
                    lane: None,
                    step: None,
                })
            }
            DuplicateOrDerive if is_pattern && w.has_pattern_multi_selection() => {
                self.apply_selection_edit(SelectionEdit::DuplicateMaterial)
            }
            DuplicateOrDerive | DeriveTransform if material => {
                self.execute_studio(if verb == DeriveTransform {
                    StudioCommand::DeriveNode
                } else {
                    StudioCommand::ForkNode
                })
            }
            DuplicateOrDerive | DeriveTransform => match scope {
                DetailRackZones => {
                    let rack = voice()?;
                    self.execute_authored(
                        RackOp::ZoneDuplicate {
                            rack: Some(rack),
                            name: None,
                        }
                        .into(),
                    )
                }
                DetailRackPatchbay => {
                    let rack = voice()?;
                    let project = self.playback.document().project().clone();
                    let outcome =
                        self.editor
                            .patch_command(&project, rack, rack::PatchCommand::Connect)?;
                    self.execute_patch_outcome(outcome)
                }
                DetailFilterEffect => self.execute_studio(StudioCommand::ForkFilterGroove),
                _ => Ok(Outcome::default()),
            },
            DeleteContainer if material => {
                let id = selected_node()?;
                self.execute_studio(StudioCommand::DeleteEntity(EntityRef::Node(id)))
            }
            DeleteContainer if is_score => {
                let target = score_target.context("No section or lane selected")?;
                self.execute_studio(StudioCommand::DeleteEntity(target))
            }
            DeleteContainer => match scope {
                Mixer | DetailRackBus | DetailRackPanel | DetailRackPatchbay | DetailRackZones => {
                    let target = EntityRef::Rack(track());
                    self.execute_studio(StudioCommand::DeleteEntity(target))
                }
                DetailEffect | DetailFilterEffect => {
                    let id = w.focused_effect(project).context("Select an effect")?;
                    self.execute_studio(StudioCommand::DeleteEntity(EntityRef::Effect(id)))
                }
                Take => self.execute_session(SessionOp::DiscardTake),
                _ => Ok(Outcome::default()),
            },
            ComposeOrCreate => match scope {
                PatternNotes => {
                    let project = self.playback.document().project().clone();
                    let label = self.editor.toggle_composition(&project);
                    self.feedback.show(label);
                    Ok(Outcome::default())
                }
                DetailRackPanel | DetailRackPatchbay => {
                    let rack = voice()?;
                    let project = self.playback.document().project().clone();
                    let label = self.editor.open_rack_add_module_picker(&project, rack)?;
                    self.feedback.show(label);
                    Ok(Outcome::default())
                }
                DetailRackZones => {
                    let rack = voice()?;
                    let project = self.playback.document().project().clone();
                    let label = self.editor.open_rack_add_zone_picker(&project, rack)?;
                    self.feedback.show(label);
                    Ok(Outcome::default())
                }
                Mixer | DetailRackBus => {
                    let target = track();
                    let project = self.playback.document().project().clone();
                    let label = self.editor.open_mixer_add_picker(&project, target)?;
                    self.feedback.show(label);
                    Ok(Outcome::default())
                }
                Bank => {
                    let origin = w.radial_origin();
                    self.open_radial(RadialTarget::NewMaterial { tile: None }, origin)
                }
                ArrangePlacements if project.lanes.is_empty() => {
                    self.apply_selection_edit(SelectionEdit::AddLane)
                }
                _ => self.execute_studio(StudioCommand::CreateNode),
            },
            ActivateOrOpen => match scope {
                Take => self.keep_marked_take(),
                DetailRackPatchbay => {
                    let rack = voice()?;
                    let project = self.playback.document().project().clone();
                    let outcome =
                        self.editor
                            .patch_command(&project, rack, rack::PatchCommand::Open)?;
                    self.execute_patch_outcome(outcome)
                }
                _ => self.execute_open_current(),
            },
            ResetDefault if scope == DetailRackPatchbay => {
                let rack = voice()?;
                let project = self.playback.document().project().clone();
                let outcome =
                    self.editor
                        .patch_command(&project, rack, rack::PatchCommand::Reset)?;
                self.execute_patch_outcome(outcome)
            }
            ResetDefault if scope == Mixer => match ControlTarget::reset_mix_target(selected_row) {
                MixResetOutcome::Done => Ok(Outcome::default()),
                MixResetOutcome::Author(op) => self.execute_authored(op.into()),
                MixResetOutcome::ResetParam(addr) => {
                    self.execute_authored(HandGesture::Reset(addr).into())
                }
                MixResetOutcome::Select(edit) => self.apply_selection_edit(edit),
            },
            ResetDefault if commands::ScopeSet::ObjectDeck.matches(scope) => {
                let row = w.control_cursor();
                self.execute_control_row(row, RowAction::Reset)
            }
            ResetDefault if scope == PatternValues => {
                let id = selected_node()?;
                match w.delete_value_at(project, id, cursor_step)? {
                    Some(edit) => self.execute_authored(edit.into()),
                    None => {
                        self.set_status("This is a held/interpolated value, not an authored point");
                        Ok(Outcome::default())
                    }
                }
            }
            ResetDefault
                if scope == PatternNotes
                    && (matches!(w.pattern_scope(), EditScope::Placement(_))
                        || selected
                            .node()
                            .and_then(|id| project.node(id))
                            .is_some_and(|n| matches!(n.body, NodeBody::Variation { .. }))) =>
            {
                let id = selected_node()?;
                self.apply_selection_edit(SelectionEdit::Step {
                    node: id,
                    step: cursor_step,
                    change: editing::StepEdit::Inherit,
                })
            }
            ResetDefault => {
                self.zoom_focused(workspace::Zoom::Reset);
                Ok(Outcome::default())
            }
            DeleteOrClear if scope == Take => self.execute_live(LiveOp::Take(TakeGesture::Clear)),
            DeleteOrClear if is_score => {
                if w.arrange().selection().has_placements() {
                    return self.apply_selection_edit(SelectionEdit::DeletePlacements);
                }
                if let Some(lane) = selected.lane() {
                    let live = self.playback.performance();
                    if live.lane_state(lane).is_some()
                        || live.pending_for_lane(lane).next().is_some()
                        || self.playback.stage().staged_launch(lane).is_some()
                    {
                        return self.execute_live(LiveOp::Release { lane, at: None });
                    }
                }
                match placement {
                    Some(placement) => {
                        self.execute_authored(ScoreEdit::DeletePlacement { placement }.into())
                    }
                    None => Ok(Outcome::default()),
                }
            }
            DeleteOrClear if scope == Bank => {
                let id = selected_node()?;
                self.execute_studio(StudioCommand::DeleteEntity(EntityRef::Node(id)))
            }
            DeleteOrClear if is_pattern => {
                if w.has_pattern_multi_selection() {
                    return self.apply_selection_edit(SelectionEdit::DeleteMaterial);
                }
                match scope {
                    PatternValues => {
                        let id = selected_node()?;
                        match w.delete_value_at(project, id, cursor_step)? {
                            Some(edit) => self.execute_authored(edit.into()),
                            None => {
                                self.set_status(
                                    "This is a held/interpolated value, not an authored point",
                                );
                                Ok(Outcome::default())
                            }
                        }
                    }
                    PatternNotes => self.apply_selection_edit(SelectionEdit::DeleteVoice {
                        step: cursor_step,
                        voice: cursor_voice,
                        midi: None,
                    }),
                    PatternDerived => {
                        self.set_status("Derived node · choose a source to edit");
                        Ok(Outcome::default())
                    }
                    _ => {
                        let id = selected_node()?;
                        self.apply_selection_edit(SelectionEdit::Step {
                            node: id,
                            step: cursor_step,
                            change: editing::StepEdit::Toggle,
                        })
                    }
                }
            }
            DeleteOrClear if scope == DetailRackPatchbay => {
                let rack = voice()?;
                let project = self.playback.document().project().clone();
                let outcome =
                    self.editor
                        .patch_command(&project, rack, rack::PatchCommand::Delete)?;
                self.execute_patch_outcome(outcome)
            }
            DeleteOrClear => {
                if commands::ScopeSet::ObjectDeck.matches(scope) {
                    if let Some(outcome) = selected_row.as_ref().and_then(|row| row.unlink(doc)) {
                        return match outcome {
                            UnlinkOutcome::Author(op) => self.execute_authored(*op),
                            UnlinkOutcome::Message(msg) => {
                                self.set_status(msg);
                                Ok(Outcome::default())
                            }
                        };
                    }
                }
                match scope {
                    Mixer | DetailRackBus => match ControlTarget::remove_mix_target(selected_row) {
                        Ok(op) => self.execute_authored(op.into()),
                        Err(msg) => {
                            self.set_status(msg);
                            Ok(Outcome::default())
                        }
                    },
                    DetailRackPanel | DetailRackZones => {
                        let rack = voice()?;
                        let zone_id = w
                            .active_rack_zone(project, rack)
                            .context("Select a zone")?
                            .id;
                        if scope == DetailRackZones {
                            self.with_authored_song(|app| {
                                app.edit_zone(Some(rack), Some(zone_id), zones::ZoneEdit::Remove)
                            })
                        } else {
                            let zone =
                                w.active_rack_zone(project, rack).context("Select a zone")?;
                            let module = w
                                .rack_ui_for_rack(rack)
                                .focused_module(zone)
                                .context("Select a module")?;
                            self.execute_studio(StudioCommand::DeleteEntity(EntityRef::Module {
                                rack,
                                zone: zone_id,
                                module,
                            }))
                        }
                    }
                    DetailEffect | DetailFilterEffect => {
                        self.set_status("Choose Bypass to silence this effect");
                        Ok(Outcome::default())
                    }
                    _ => Ok(Outcome::default()),
                }
            }
        }
    }

    fn edit_score_target(&mut self, target: Option<EntityRef>) -> Result<Outcome> {
        match target.context("No section or lane selected")? {
            EntityRef::Section(id) => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditSection(id)))
            }
            id => self.execute_studio(StudioCommand::RenameEntity(id)),
        }
    }
}
