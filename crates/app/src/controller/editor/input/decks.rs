//! Typed operations on bank slots and graph subjects.
use super::*;
use crate::commands::TargetVerb;
use crate::controller::dispatch::SelectionEdit;
use crate::live_session::MixFlag;
use crate::view::{CompositionTarget, GraphTarget};

impl Editor {
    pub(in crate::controller) fn bank_verb(
        &mut self,
        doc: &Document,
        verb: TargetVerb,
        immediate: bool,
    ) -> Result<Reply> {
        use TargetVerb::*;
        let Some(slot) = self.workspace().bank_slot(doc.project()) else {
            return Ok(if verb == ComposeOrCreate {
                Reply::Select(SelectionEdit::AddLane)
            } else {
                Reply::Message("Create a lane first".into())
            });
        };
        let lane = slot.lane;
        Ok(match verb {
            ComposeOrCreate => return self.open_bank_add_launchable_picker(doc, lane),
            DeleteOrClear => Reply::command(Action::Release { lane, at: None }),
            MuteOrBypass | SoloTarget => {
                Reply::command(MixTarget::Lane(lane).toggle(if verb == SoloTarget {
                    MixFlag::Solo
                } else {
                    MixFlag::Mute
                }))
            }
            ActivateOrOpen | ExactValueEntry | RenameOrProperties | DeleteContainer
            | AuditionTarget => {
                let Some(entry) = slot.entry else {
                    return Ok(Reply::Message(
                        "No launch slot selected on this lane".into(),
                    ));
                };
                match verb {
                    ActivateOrOpen => Reply::command(Action::Launch {
                        lane,
                        entry,
                        at: immediate.then_some(cadence_core::material::Boundary::Now),
                    }),
                    DeleteContainer => Reply::command(Action::DropLaunchable {
                        lane,
                        node: entry.node,
                    }),
                    AuditionTarget => Reply::Audition(AuditionRequest::ToggleNode {
                        node: entry.node,
                        rack: Some(slot.rack),
                    }),
                    _ => Reply::command(StudioCommand::Workflow(WorkflowKind::EditLaunchable {
                        lane,
                        node: entry.node,
                    })),
                }
            }
            _ => Reply::Done,
        })
    }

    pub(in crate::controller) fn graph_verb(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        verb: TargetVerb,
    ) -> Result<Reply> {
        use TargetVerb::*;
        let doc = playback.document();
        let project = doc.project();
        let w = self.workspace();
        if verb == ActivateOrOpen {
            return Ok(w
                .focused_graph_entity(project)
                .map_or(Reply::Done, |target| {
                    Reply::command(StudioCommand::from(target))
                }));
        }
        if w.graph().mode() == GraphMode::Composition {
            let Some(target) = w.selected_composition_target(project) else {
                return Ok(Reply::Done);
            };
            return Ok(match (verb, target) {
                (ComposeOrCreate | DeleteOrClear, CompositionTarget::Node(stage)) => {
                    let site = match doc.sole_reader_site(stage) {
                        Ok(site) => site,
                        Err(reason) => return Ok(Reply::Message(reason)),
                    };
                    if verb == DeleteOrClear {
                        Reply::command(Action::Unwrap { site, stage })
                    } else {
                        self.wrap_site(doc, site, verbs::Wrap::Choose)?
                    }
                }
                (ComposeOrCreate, CompositionTarget::Lane(lane)) => self.wrap_lane(doc, lane)?,
                (RenameOrProperties | ExactValueEntry, CompositionTarget::Node(id)) => {
                    self.begin_authoring(Draft::edit(project, id)?)?
                }
                (RenameOrProperties | ExactValueEntry, CompositionTarget::Lane(id)) => {
                    Reply::command(StudioCommand::RenameEntity(EntityRef::Lane(id)))
                }
                (DeleteOrClear, _) => Reply::Message("Select a transform node to unwrap".into()),
                (ComposeOrCreate, _) => {
                    Reply::Message("Add a transform on a lane or a node".into())
                }
                _ => Reply::Done,
            });
        }
        if verb == ComposeOrCreate {
            return self.open_graph_add_picker();
        }
        let Some(target) = w.selected_graph_target(project) else {
            return Ok(Reply::Done);
        };
        if verb == RenameOrProperties {
            let rack = match target {
                GraphTarget::Rack(rack) => rack,
                GraphTarget::Effect(id) => project.device(id).context("Effect missing")?.0,
                _ => {
                    return Ok(Reply::Message(
                        "Select a rack or effect to route its output".into(),
                    ))
                }
            };
            return match rack {
                RackRef::Rack(id) => self.open_graph_route_rack_picker(doc, id),
                RackRef::Master => Ok(Reply::Message("Master is the final output Rack".into())),
            };
        }
        let cables = Parameters::for_edit(playback, assets, w.arrange().step).graph_cables(target);
        let remove = verb != ExactValueEntry;
        match cables.as_slice() {
            [] => Ok(Reply::Message(
                if remove {
                    "No removable cables attached to selected node"
                } else {
                    "No editable cables on this node · add a connection first"
                }
                .into(),
            )),
            [(cable, _, _)] if !remove => self.edit_graph_cable(playback, assets, *cable),
            [(cable, _, _)] => Ok(Reply::command(cable.unlink())),
            _ if verb == DeleteContainer => Ok(Reply::Select(SelectionEdit::Unlink(
                cables.into_iter().map(|(c, _, _)| c).collect(),
            ))),
            _ => self.open_graph_cable_picker(
                if remove {
                    "UNLINK GRAPH CABLE"
                } else {
                    "EDIT GRAPH CABLE"
                }
                .into(),
                cables,
                remove,
            ),
        }
    }

    pub(in crate::controller) fn wrap_lane(&mut self, doc: &Document, lane: Id) -> Result<Reply> {
        let project = doc.project();
        let site = if let Some(id) = self
            .workspace()
            .selection()
            .placement()
            .filter(|&id| project.placement(id).is_some_and(|(l, _)| l.id == lane))
        {
            ChainSite::Placement(id)
        } else if project.lane(lane).is_some_and(|l| !l.launch.is_empty()) {
            ChainSite::Launch { lane, slot: 0 }
        } else {
            return Ok(Reply::Message(
                "Select a placement or launch slot on this lane".into(),
            ));
        };
        self.wrap_site(doc, site, verbs::Wrap::Choose)
    }
}

impl Editor {
    pub(in crate::controller) fn device_verb(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        hardware: &Hardware,
        verb: TargetVerb,
    ) -> Result<Reply> {
        use crate::devices::{DeviceChoice, MappingEdit};
        use crate::midi::MidiDeckRow;
        use crate::preferences::{InputEdit, OutputEdit};
        use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
        use TargetVerb::*;
        let capture = hardware.capture();
        let config = hardware.config();
        let reset = verb == ResetDefault;
        if capture.devices().tab == DevicesTab::Midi {
            let midi = capture.midi();
            let pickup = || Reply::Device(DeviceChoice::Pickup(!config.midi_pickup));
            return Ok(match verb {
                ResetDefault => Reply::Device(midi.reset_choice()),
                ComposeOrCreate => self.open_midi_add_mapping_picker(playback, assets)?,
                DeleteOrClear => Reply::Device(DeviceChoice::Mapping(MappingEdit::Remove)),
                DeleteContainer => Reply::Device(DeviceChoice::ClearMappings),
                MuteOrBypass if midi.selected_row() == Some(MidiDeckRow::Pickup) => pickup(),
                MuteOrBypass => Reply::Device(DeviceChoice::Mapping(MappingEdit::Invert)),
                RenameOrProperties => Reply::Device(DeviceChoice::RescanMidi),
                ActivateOrOpen | ExactValueEntry => match midi.selected_row() {
                    Some(MidiDeckRow::In) => self.open_midi_port_picker(hardware, true)?,
                    Some(MidiDeckRow::Out) => self.open_midi_port_picker(hardware, false)?,
                    Some(MidiDeckRow::Profile) => self.open_midi_profile_picker(hardware)?,
                    Some(MidiDeckRow::Pads) => self.open_midi_pad_mode_picker(hardware)?,
                    Some(MidiDeckRow::Pickup) => pickup(),
                    None => Reply::Learn(None),
                },
                _ => Reply::Done,
            });
        }
        if verb == RenameOrProperties {
            return Ok(Reply::command(Action::RescanAudio));
        }
        if !matches!(verb, ExactValueEntry | ActivateOrOpen | ResetDefault) {
            return Ok(Reply::Done);
        }
        use AudioDeckRow::*;
        let choice = match capture.selected_audio_row() {
            Output if reset => DeviceChoice::Output(OutputEdit::Device(None)),
            Output => return self.open_audio_output_picker(hardware),
            Input if reset => InputEdit::Device(None).into(),
            Input => return self.open_audio_input_picker(hardware),
            InputMode => InputEdit::Mode(if reset {
                AudioInputMode::Stereo
            } else {
                config.audio_input_mode.cycle(1)
            })
            .into(),
            InputMonitor => InputEdit::Monitor(if reset {
                InputMonitorMode::Off
            } else {
                config.audio_input_monitor.cycle(1)
            })
            .into(),
            LatencyTrim if reset => InputEdit::Latency(0.0).into(),
            LatencyTrim => {
                return value_editor::Fields::new(playback, self.workspace(), assets)
                    .begin_audio_latency_trim_value_input(config)
            }
            SampleRate if reset => DeviceChoice::Output(OutputEdit::SampleRate(None)),
            SampleRate => return self.open_audio_sample_rate_picker(hardware),
            BufferSize if reset => DeviceChoice::Output(OutputEdit::BufferSize(None)),
            BufferSize => return self.open_audio_buffer_size_picker(hardware),
            AudioPanic | RestartAudio | RescanDevices if reset => return Ok(Reply::Done),
            AudioPanic => return Ok(Reply::command(Action::AudioPanic)),
            RestartAudio => return Ok(Reply::command(Action::RestartAudio)),
            RescanDevices => return Ok(Reply::command(Action::RescanAudio)),
        };
        Ok(Reply::Device(choice))
    }
}
