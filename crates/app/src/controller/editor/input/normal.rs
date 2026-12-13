//! Effective keyboard scope and commands addressed to a musical subject.
use super::*;
use crate::commands::{NormalScope, TargetVerb};
use crate::controller::dispatch::SelectionEdit;
use crate::live_session::MixFlag;
use crate::pointer::HoveredEntity;

impl Editor {
    /// Classify the currently focused workspace deck context into one canonical [`NormalScope`].
    pub(crate) fn normal_scope(&self, project: &Project, tab: DevicesTab) -> NormalScope {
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
            return match tab {
                DevicesTab::Audio => NormalScope::DevicesAudio,
                DevicesTab::Midi => NormalScope::DevicesMidi,
            };
        }
        if self.macros_focused() {
            return NormalScope::Macros;
        }
        if self.workspace().bank_focused() {
            return NormalScope::Bank;
        }
        if self.workspace().sample_deck_focused() {
            return NormalScope::Sample;
        }
        if self.deck_focused() {
            return match self.workspace().detail() {
                Detail::Orbit(_) => NormalScope::Orbit,
                Detail::Effect(_) if self.is_filter_effect_detail(project) => {
                    NormalScope::DetailFilterEffect
                }
                Detail::Effect(_) => NormalScope::DetailEffect,
                Detail::Rack(rack) => {
                    let is_voice =
                        matches!(rack, RackRef::Rack(id) if project.voice_patch(id).is_some());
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
        if self.workspace().arrange_canvas_focused() {
            return if self.workspace().arrange().view == ArrangeView::Placements {
                NormalScope::ArrangePlacements
            } else {
                NormalScope::ArrangeEvaluated
            };
        }
        if self.workspace().mixer_canvas_focused() {
            return NormalScope::Mixer;
        }
        if self.workspace().pattern_canvas_focused() {
            if self.workspace().value_cursor(project).is_some() {
                return NormalScope::PatternValues;
            }
            if self
                .workspace()
                .material_context(project)
                .can_edit_current_node_notes()
            {
                return NormalScope::PatternNotes;
            }
            if self.workspace().pattern_scope() == EditScope::Definition {
                if let Some(node) = self
                    .workspace()
                    .selection()
                    .node()
                    .and_then(|id| project.node(id))
                {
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
}

impl TargetVerb {
    pub(in crate::controller) fn resolve(
        self,
        editor: &mut Editor,
        playback: &Playback,
        assets: &AssetCatalogs,
        hardware: &Hardware,
        modifiers: KeyModifiers,
    ) -> Result<Reply> {
        use NormalScope::*;
        use TargetVerb::*;
        let doc = playback.document();
        let project = doc.project();
        let w = editor.workspace();
        let scope = editor.normal_scope(project, hardware.capture().devices().tab);
        let selected = w.selection();
        let hover = w.hovered_context();
        let entity = hover.as_ref().and_then(|h| h.entity.as_ref());
        let param = hover.as_ref().and_then(|h| h.param);
        let step = w.arrange().step;
        let at = Parameters::for_edit(playback, assets, step);
        let controls = Controls::new(w, at, doc.flags());
        let fields = value_editor::Fields::new(playback, w, assets);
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
        match self {
            AuditionTarget if playback.is_any_auditioning() => {
                return Ok(Reply::command(Action::StopAudition))
            }
            ExactValueEntry | ResetDefault if param.is_some() => {
                let address = param.context("Missing parameter")?;
                return Ok(if self == ResetDefault {
                    Reply::command(HandGesture::Reset(address))
                } else if let ParamRef::Effect {
                    device,
                    param: EffectParam::EnvPattern,
                } = address
                {
                    Reply::Grooves(Some(device))
                } else {
                    Reply::OpenParameter(address)
                });
            }
            RenameOrProperties => {
                if let Some(id) = entity.and_then(|item| item.rename_target(project, w)) {
                    return Ok(Reply::command(StudioCommand::RenameEntity(id)));
                }
            }
            MuteOrBypass | SoloTarget => {
                let flag = if self == MuteOrBypass {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                if let Some(lane) = hovered_lane {
                    return Ok(Reply::command(MixTarget::Lane(lane).toggle(flag)));
                }
                if let Some(toggle) = entity.and_then(|item| item.switch(flag)) {
                    return Ok(Reply::command(toggle));
                }
            }
            _ => {}
        }
        if scope == Bank
            && !w.bank_target_is_material()
            && !matches!(self, PlayFromTarget | MidiLearn)
        {
            return editor.bank_verb(doc, self, modifiers.contains(KeyModifiers::SHIFT));
        }
        if matches!(scope, GraphSignal | GraphComposition)
            && matches!(
                self,
                DeleteOrClear
                    | DeleteContainer
                    | RenameOrProperties
                    | ExactValueEntry
                    | ComposeOrCreate
                    | ActivateOrOpen
            )
        {
            return editor.graph_verb(playback, assets, self);
        }
        if scope == Sample
            && !matches!(self, MuteOrBypass | SoloTarget | PlayFromTarget | MidiLearn)
        {
            return self.sample(playback, w, assets);
        }
        if scope == Macros && !matches!(self, SoloTarget | PlayFromTarget | MidiLearn) {
            return editor.macro_verb(playback, assets, self);
        }
        if matches!(scope, DevicesAudio | DevicesMidi)
            && matches!(
                self,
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
            return editor.device_verb(playback, assets, hardware, self);
        }
        let selected_row = || controls.selected_target();
        let is_pattern = matches!(
            scope,
            PatternNotes | PatternRhythm | PatternValues | PatternDerived | PatternGenerator
        );
        let is_score = matches!(scope, ArrangePlacements | ArrangeEvaluated);
        let score_target = || {
            doc.placed_section_at(step)
                .map(|s| EntityRef::Section(s.section))
                .or_else(|| selected.lane().map(EntityRef::Lane))
                .context("No section or lane selected")
        };
        let edit_score = || {
            Ok(match score_target()? {
                EntityRef::Section(id) => {
                    Reply::command(StudioCommand::Workflow(WorkflowKind::EditSection(id)))
                }
                id => Reply::command(StudioCommand::RenameEntity(id)),
            })
        };
        let cursor = &w.pattern_state().position;
        let node_edit = || {
            if is_pattern {
                w.material_state().edit_scope.ensure_stage_editable()?;
            }
            editor.begin_authoring(Draft::edit(project, selected_node()?)?)
        };
        let material = is_pattern || scope == Bank;

        let placement = selected.placement();
        Ok(match self {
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
                    _ if scope == Take => {
                        project.bar_map().bar_start(playback.takes().cursor_bar()) as u32
                    }
                    _ => step,
                };
                return Ok(Reply::command(Action::CueSong {
                    step: (target as usize).min(project.arrangement_steps().saturating_sub(1)),
                    play: true,
                }));
            }
            MidiLearn => return Ok(Reply::Learn(param)),
            MuteOrBypass | SoloTarget => {
                let flag = if self == MuteOrBypass {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                let Some(command) = w.switch(project, scope, flag, selected_row()) else {
                    return Ok(Reply::Done);
                };
                Reply::command(command)
            }
            ExactValueEntry if is_score => {
                if let Some(id) = placement
                    .filter(|_| !matches!(entity, Some(HoveredEntity::ArrangeSection { .. })))
                {
                    return fields.begin_placement_start_value_input(id, String::new());
                }
                return edit_score();
            }
            ExactValueEntry if scope == PatternValues => {
                return fields.begin_value_input(String::new())
            }
            ExactValueEntry
                if scope == PatternNotes
                    && w.material_context(project)
                        .notes_at(cursor.step())
                        .is_ok_and(|voices| !voices.is_empty()) =>
            {
                return fields.begin_note_sculpt_value_input(
                    selected_node()?,
                    cursor.step(),
                    radial::NoteSculptField::Velocity,
                )
            }
            ExactValueEntry | RenameOrProperties if material => return node_edit(),
            ExactValueEntry if scope == DetailRackPatchbay => {
                return editor.patch_command(project, voice()?, rack::PatchCommand::Amount)
            }
            ExactValueEntry => Reply::OpenCurrent,
            RenameOrProperties if is_score => return edit_score(),
            RenameOrProperties => match scope {
                DetailRackPanel | DetailRackPatchbay | DetailRackZones => {
                    return editor.rename_rack_target(playback, assets, voice()?)
                }
                DetailEffect | DetailFilterEffect => Reply::command(StudioCommand::RenameEffect),
                Mixer | DetailRackBus => return w.rename_mix_target(selected_row()),
                _ => Reply::command(StudioCommand::SONG_PROPERTIES),
            },
            AuditionTarget if material => Reply::command(Action::Audition {
                node: selected_node()?,
                length: None,
            }),
            AuditionTarget if is_score || scope == Orbit => placement
                .map(AuditionRequest::Placement)
                .or_else(|| selected.lane().map(AuditionRequest::Lane))
                .map_or(Reply::Done, Reply::Audition),
            AuditionTarget => w.active_voice_rack(project).map_or(Reply::Done, |rack| {
                Reply::Audition(AuditionRequest::Rack(rack))
            }),
            DuplicateOrDerive if is_score && w.arrange().selection().has_placements() => {
                Reply::Select(SelectionEdit::DuplicatePlacements)
            }
            DuplicateOrDerive | DeriveTransform if is_score => {
                let Some(placement) = placement else {
                    return Ok(Reply::Message("No placement under cursor".into()));
                };
                Reply::Select(SelectionEdit::DuplicatePlacement {
                    placement,
                    lane: None,
                    step: None,
                })
            }
            DuplicateOrDerive if is_pattern && w.has_pattern_multi_selection() => {
                Reply::Select(SelectionEdit::DuplicateMaterial)
            }
            DuplicateOrDerive | DeriveTransform if material => {
                Reply::command(if self == DeriveTransform {
                    StudioCommand::DeriveNode
                } else {
                    StudioCommand::ForkNode
                })
            }
            DuplicateOrDerive | DeriveTransform => match scope {
                DetailRackZones => Reply::command(Action::ZoneDuplicate {
                    rack: Some(voice()?),
                    name: None,
                }),
                DetailRackPatchbay => {
                    return editor.patch_command(project, voice()?, rack::PatchCommand::Connect)
                }
                DetailFilterEffect => Reply::command(StudioCommand::ForkFilterGroove),
                _ => Reply::Done,
            },
            DeleteContainer if material => Reply::command(StudioCommand::DeleteEntity(
                EntityRef::Node(selected_node()?),
            )),
            DeleteContainer if is_score => {
                Reply::command(StudioCommand::DeleteEntity(score_target()?))
            }
            DeleteContainer => match scope {
                Mixer | DetailRackBus | DetailRackPanel | DetailRackPatchbay | DetailRackZones => {
                    Reply::command(StudioCommand::DeleteEntity(EntityRef::Rack(track())))
                }
                DetailEffect | DetailFilterEffect => Reply::command(StudioCommand::DeleteEntity(
                    EntityRef::Effect(w.focused_effect(project).context("Select an effect")?),
                )),
                Take => Reply::command(Action::DiscardTake),
                _ => Reply::Done,
            },
            ComposeOrCreate => match scope {
                PatternNotes => return Ok(editor.toggle_composition(project)),
                DetailRackPanel | DetailRackPatchbay => {
                    return editor.open_rack_add_module_picker(project, voice()?)
                }
                DetailRackZones => return editor.open_rack_add_zone_picker(project, voice()?),
                Mixer | DetailRackBus => return editor.open_mixer_add_picker(project, track()),
                Bank => Reply::Radial(RadialTarget::NewMaterial { tile: None }, w.radial_origin()),
                ArrangePlacements if project.lanes.is_empty() => {
                    Reply::Select(SelectionEdit::AddLane)
                }
                _ => Reply::command(StudioCommand::CreateNode),
            },
            ActivateOrOpen => match scope {
                Take => Reply::KeepMarkedTake,
                DetailRackPatchbay => {
                    return editor.patch_command(project, voice()?, rack::PatchCommand::Open)
                }
                _ => Reply::OpenCurrent,
            },
            ResetDefault if scope == DetailRackPatchbay => {
                return editor.patch_command(project, voice()?, rack::PatchCommand::Reset)
            }
            ResetDefault if scope == Mixer => ControlTarget::reset_mix_target(selected_row()),
            ResetDefault if commands::ScopeSet::ObjectDeck.matches(scope) => {
                Reply::Control(w.control_cursor(), RowAction::Reset)
            }
            ResetDefault if scope == PatternValues => {
                return w.delete_value_at(project, selected_node()?, cursor.step())
            }
            ResetDefault
                if scope == PatternNotes
                    && (matches!(w.pattern_scope(), EditScope::Placement(_))
                        || selected
                            .node()
                            .and_then(|id| project.node(id))
                            .is_some_and(|n| matches!(n.body, NodeBody::Variation { .. }))) =>
            {
                Reply::Select(SelectionEdit::Step {
                    node: selected_node()?,
                    step: cursor.step(),
                    change: editing::StepEdit::Inherit,
                })
            }
            ResetDefault => Reply::Zoom(workspace::Zoom::Reset),
            DeleteOrClear if scope == Take => Reply::command(Command::Take(TakeGesture::Clear)),
            DeleteOrClear if is_score => {
                if w.arrange().selection().has_placements() {
                    return Ok(Reply::Select(SelectionEdit::DeletePlacements));
                }
                if let Some(lane) = selected.lane() {
                    let live = playback.performance();
                    if live.lane_state(lane).is_some()
                        || live.pending_for_lane(lane).next().is_some()
                        || playback.stage().staged_launch(lane).is_some()
                    {
                        return Ok(Reply::command(Action::Release { lane, at: None }));
                    }
                }
                placement.map_or(Reply::Done, |placement| {
                    Reply::command(Action::DeletePlacement { placement })
                })
            }
            DeleteOrClear if scope == Bank => Reply::command(StudioCommand::DeleteEntity(
                EntityRef::Node(selected_node()?),
            )),
            DeleteOrClear if is_pattern => {
                if w.has_pattern_multi_selection() {
                    return Ok(Reply::Select(SelectionEdit::DeleteMaterial));
                }
                match scope {
                    PatternValues => {
                        return w.delete_value_at(project, selected_node()?, cursor.step())
                    }
                    PatternNotes => Reply::Select(SelectionEdit::DeleteVoice {
                        step: cursor.step(),
                        voice: cursor.voice(),
                        midi: None,
                    }),
                    PatternDerived => {
                        Reply::Message("Derived node · choose a source to edit".into())
                    }
                    _ => Reply::Select(SelectionEdit::Step {
                        node: selected_node()?,
                        step: cursor.step(),
                        change: editing::StepEdit::Toggle,
                    }),
                }
            }
            DeleteOrClear if scope == DetailRackPatchbay => {
                return editor.patch_command(project, voice()?, rack::PatchCommand::Delete)
            }
            DeleteOrClear => {
                if commands::ScopeSet::ObjectDeck.matches(scope) {
                    if let Some(reply) = selected_row().and_then(|row| row.unlink(doc)) {
                        return Ok(reply);
                    }
                }
                match scope {
                    Mixer | DetailRackBus => ControlTarget::remove_mix_target(selected_row()),
                    DetailRackPanel | DetailRackZones => {
                        let rack = voice()?;
                        let zone = w.active_rack_zone(project, rack).context("Select a zone")?;
                        if scope == DetailRackZones {
                            Reply::ZoneEdit(rack, zone.id, zones::ZoneEdit::Remove)
                        } else {
                            let module = w
                                .rack_ui_for_rack(rack)
                                .focused_module(zone)
                                .context("Select a module")?;
                            Reply::command(StudioCommand::DeleteEntity(EntityRef::Module {
                                rack,
                                zone: zone.id,
                                module,
                            }))
                        }
                    }
                    DetailEffect | DetailFilterEffect => {
                        Reply::Message("Choose Bypass to silence this effect".into())
                    }
                    _ => Reply::Done,
                }
            }
        })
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
        app.apply(StudioCommand::GoDeck(DeckKind::Arrange)).unwrap();
        let lane_id = app.document().project().lanes[0].id;
        let sections = app.document().project().sections.clone();
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            crate::pointer::HoveredContext {
                cursor_pos: [0.0, 0.0],
                tile: app.layout().find_kind(DeckKind::Arrange),
                deck: Some(DeckKind::Arrange),
                entity: Some(HoveredEntity::ArrangeLane { lane_id }),
                param: None,
                radial_target: None,
            },
        ));
        app.press_keys(["r"]).unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .title,
            "RENAME · Lane"
        );
        app.press_keys([KeyStep::text("Lead take"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.document().project().lane(lane_id).unwrap().name,
            "Lead take"
        );
        assert_eq!(app.document().project().sections, sections);
    }

    #[test]
    fn learn_key_prefers_the_hovered_parameter_and_rejects_key_repeat() {
        let mut app = App::new_in_memory(Project::demo(), "learn.json".into()).unwrap();
        let hovered = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            crate::pointer::HoveredContext {
                cursor_pos: [0.0, 0.0],
                tile: None,
                deck: None,
                entity: None,
                param: Some(hovered),
                radial_target: None,
            },
        ));
        app.press_keys(["m"]).unwrap();
        assert!(app.midi().is_param_learning(hovered));
        let mut repeat = KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE);
        repeat.kind = KeyEventKind::Repeat;
        app.apply(repeat).unwrap();
        assert!(app.midi().is_param_learning(hovered));
        app.press_keys(["M"]).unwrap();
        assert!(app.midi().learn_target().is_none());

        app.observe_pointer(crate::pointer::PointerObservation::Leave);
        app.apply(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.press_keys(["m"]).unwrap();
        assert!(app.midi().is_macro_learning(0));
        app.press_keys(["Esc"]).unwrap();
        assert!(app.midi().learn_target().is_none());
    }

    #[test]
    fn midi_record_palette_action_is_independent_of_audio_and_take_recording() {
        let mut app = App::new_in_memory(Project::demo(), "midi-record.json".into()).unwrap();
        let armed = app.playback().takes().is_armed();
        for expected in [true, false] {
            app.apply(crate::StudioCommand::OpenPalette).unwrap();
            app.press_keys([crate::KeyStep::text("Toggle MIDI Note + CC Recording")])
                .unwrap();
            app.press_keys(["Enter"]).unwrap();
            assert_eq!(app.midi().recording(), expected);
            assert_eq!(app.playback().takes().is_armed(), armed);
            assert!(!app.recording().is_active());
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
        let scope_val = app.editor().workspace().selection().node().unwrap();
        app.apply(Action::CreateNode {
            name: Some("ScopeRhy".into()),
            body: NodeBody::Rhythm {
                steps: (0..16).map(|i| i % 2 == 0).collect(),
            },
        })
        .unwrap();
        let scope_rhy = app.editor().workspace().selection().node().unwrap();
        app.apply(Action::CreateNode {
            name: Some("ScopeEuc".into()),
            body: NodeBody::Euclidean {
                pulses: 5,
                steps: 16,
                rotation: 0,
            },
        })
        .unwrap();
        let scope_euc = app.editor().workspace().selection().node().unwrap();
        app.apply(Action::CreateRack {
            name: "ScopeKit".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Kit)),
        })
        .unwrap();
        let scope_kit = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "ScopeKit")
            .unwrap()
            .id;
        app.apply(Action::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        app.apply(Action::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Delay,
        })
        .unwrap();
        let _section_instance_id = app.document().project().instances[0].id;

        let mut observed = HashSet::new();
        let mut record = |app: &App, expected: NormalScope| {
            let actual = app.bindings().scope;
            assert_eq!(
                actual, expected,
                "Expected scope {expected:?}, got {actual:?}"
            );
            observed.insert(actual);
        };

        // 1-2. ArrangePlacements & ArrangeEvaluated
        app.press_keys(["1"]).unwrap();
        app.apply(crate::Action::SetArrangeView {
            view: ArrangeView::Placements,
        })
        .unwrap();
        record(&app, NormalScope::ArrangePlacements);
        app.apply(crate::Action::SetArrangeView {
            view: ArrangeView::Overview,
        })
        .unwrap();
        record(&app, NormalScope::ArrangeEvaluated);
        app.apply(crate::Action::SetArrangeView {
            view: ArrangeView::Placements,
        })
        .unwrap();

        // 3-7. All 5 Pattern scopes
        let motif_id = app
            .document()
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
            .document()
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
        app.apply(crate::StudioCommand::GoDeck(layout::DeckKind::Bank))
            .unwrap();
        record(&app, NormalScope::Bank);

        // 11. Take
        app.apply(crate::StudioCommand::GoDeck(layout::DeckKind::Take))
            .unwrap();
        record(&app, NormalScope::Take);

        // 12-13. GraphSignal & GraphComposition
        app.apply(crate::StudioCommand::GoDeck(layout::DeckKind::Graph))
            .unwrap();
        app.apply(StudioCommand::SetGraphMode(GraphMode::Signal))
            .unwrap();
        record(&app, NormalScope::GraphSignal);
        app.apply(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        record(&app, NormalScope::GraphComposition);

        // 14. Sample
        app.apply(StudioCommand::OpenRack(RackRef::Rack(scope_kit)))
            .unwrap();
        app.apply(crate::StudioCommand::GoDeck(layout::DeckKind::Sample))
            .unwrap();
        record(&app, NormalScope::Sample);

        // 15. Macros
        app.apply(crate::StudioCommand::GoDeck(layout::DeckKind::Macros))
            .unwrap();
        record(&app, NormalScope::Macros);

        // 16-17. DevicesAudio & DevicesMidi
        app.apply(StudioCommand::GoDevices(DevicesTab::Audio))
            .unwrap();
        record(&app, NormalScope::DevicesAudio);
        app.apply(StudioCommand::GoDevices(DevicesTab::Midi))
            .unwrap();
        record(&app, NormalScope::DevicesMidi);

        // 18. DetailRackBus
        app.apply(StudioCommand::OpenRack(RackRef::Master)).unwrap();
        record(&app, NormalScope::DetailRackBus);

        // 22-23. DetailEffect & DetailFilterEffect
        let filter_id = app
            .document()
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(app.document().project().master.chain.iter())
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
            .expect("filter effect")
            .id;
        let delay_id = app
            .document()
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(app.document().project().master.chain.iter())
            .find(|d| matches!(d.kind, EffectKind::Delay(_)))
            .expect("delay effect")
            .id;
        app.apply(crate::StudioCommand::OpenEffect(delay_id))
            .unwrap();
        record(&app, NormalScope::DetailEffect);
        app.apply(crate::StudioCommand::OpenEffect(filter_id))
            .unwrap();
        record(&app, NormalScope::DetailFilterEffect);

        // 24-26. DetailRackPanel, DetailRackPatchbay, DetailRackZones
        let voice_rack_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.is_voice())
            .unwrap()
            .id;
        app.apply(StudioCommand::OpenRack(RackRef::Rack(voice_rack_id)))
            .unwrap();
        app.apply(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        record(&app, NormalScope::DetailRackPanel);
        app.apply(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        record(&app, NormalScope::DetailRackPatchbay);
        app.apply(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        record(&app, NormalScope::DetailRackZones);

        // Orbit Lens (opened by activating a section)
        let first_inst = app.document().project().instances[0].id;
        app.apply(crate::StudioCommand::OpenSection(first_inst))
            .unwrap();
        record(&app, NormalScope::Orbit);

        // Global (Output monitor)
        app.apply(crate::StudioCommand::GoDeck(layout::DeckKind::Output))
            .unwrap();
        let output = app.layout().find_kind(DeckKind::Output).unwrap();
        app.apply(WorkspaceOp::FocusTile(output)).unwrap();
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
