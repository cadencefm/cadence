//! Typed operations on bank slots, graph subjects, and device rows.
use super::*;
use crate::commands::TargetVerb;
use crate::controller::dispatch::SelectionEdit;
use crate::live_session::MixFlag;
use crate::view::{CompositionTarget, GraphTarget};

/// Narrow outcome of resolving a target verb on the Bank deck.
pub(in crate::controller) enum BankVerbOutcome {
    Done,
    Message(String),
    Select(SelectionEdit),
    Live(LiveOp),
    ToggleLaneMix(Id, MixFlag),
    DropLaunchable { lane: Id, node: Id },
    Audition(AuditionRequest),
    EditLaunchable { lane: Id, node: Id },
}

/// Narrow outcome of resolving a target verb on the Signal/Composition Graph deck.
pub(in crate::controller) enum GraphVerbOutcome {
    Done,
    Message(String),
    FocusTarget(GraphTarget),
    Author(SongOp),
    PresentSheet(Box<PropertySheet>),
    RenameLane(Id),
    Select(SelectionEdit),
    EditCable(picker::GraphCableOutcome),
}

/// Narrow outcome of resolving a target verb on the Audio/MIDI Devices deck.
pub(in crate::controller) enum DeviceVerbOutcome {
    Done,
    Message(String),
    Device(crate::devices::DeviceChoice),
    Learn,
    Prompt(value_editor::ValuePrompt),
    Hardware(HardwareOp),
    AudioPanic,
}

impl Editor {
    pub(in crate::controller) fn bank_verb(
        &mut self,
        doc: &Document,
        verb: TargetVerb,
        immediate: bool,
    ) -> Result<BankVerbOutcome> {
        use TargetVerb::*;
        let Some(slot) = self.workspace().bank_slot(doc.project()) else {
            return Ok(if verb == ComposeOrCreate {
                BankVerbOutcome::Select(SelectionEdit::AddLane)
            } else {
                BankVerbOutcome::Message("Create a lane first".into())
            });
        };
        let lane = slot.lane;
        Ok(match verb {
            ComposeOrCreate => {
                BankVerbOutcome::Message(self.open_bank_add_launchable_picker(doc, lane)?)
            }
            DeleteOrClear => BankVerbOutcome::Live(LiveOp::Release { lane, at: None }),
            MuteOrBypass | SoloTarget => BankVerbOutcome::ToggleLaneMix(
                lane,
                if verb == SoloTarget {
                    MixFlag::Solo
                } else {
                    MixFlag::Mute
                },
            ),
            ActivateOrOpen | ExactValueEntry | RenameOrProperties | DeleteContainer
            | AuditionTarget => {
                let Some(entry) = slot.entry else {
                    return Ok(BankVerbOutcome::Message(
                        "No launch slot selected on this lane".into(),
                    ));
                };
                match verb {
                    ActivateOrOpen => BankVerbOutcome::Live(LiveOp::Launch {
                        lane,
                        entry,
                        at: immediate.then_some(cadence_core::material::Boundary::Now),
                    }),
                    DeleteContainer => BankVerbOutcome::DropLaunchable {
                        lane,
                        node: entry.node,
                    },
                    AuditionTarget => BankVerbOutcome::Audition(AuditionRequest::ToggleNode {
                        node: entry.node,
                        rack: Some(slot.rack),
                    }),
                    _ => BankVerbOutcome::EditLaunchable {
                        lane,
                        node: entry.node,
                    },
                }
            }
            _ => BankVerbOutcome::Done,
        })
    }

    pub(in crate::controller) fn graph_verb(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        verb: TargetVerb,
    ) -> Result<GraphVerbOutcome> {
        use TargetVerb::*;
        let doc = playback.document();
        let project = doc.project();
        let w = self.workspace();
        if verb == ActivateOrOpen {
            return Ok(w
                .focused_graph_entity(project)
                .map_or(GraphVerbOutcome::Done, GraphVerbOutcome::FocusTarget));
        }
        if w.graph().mode() == GraphMode::Composition {
            let Some(target) = w.selected_composition_target(project) else {
                return Ok(GraphVerbOutcome::Done);
            };
            return Ok(match (verb, target) {
                (ComposeOrCreate | DeleteOrClear, CompositionTarget::Node(stage)) => {
                    let site = match doc.sole_reader_site(stage) {
                        Ok(site) => site,
                        Err(reason) => return Ok(GraphVerbOutcome::Message(reason)),
                    };
                    if verb == DeleteOrClear {
                        GraphVerbOutcome::Author(MaterialEdit::Unwrap { site, stage }.into())
                    } else {
                        GraphVerbOutcome::PresentSheet(self.wrap_site(
                            doc,
                            site,
                            verbs::Wrap::Choose,
                        )?)
                    }
                }
                (ComposeOrCreate, CompositionTarget::Lane(lane)) => {
                    match self.wrap_lane(doc, lane)? {
                        Some(sheet) => GraphVerbOutcome::PresentSheet(sheet),
                        None => GraphVerbOutcome::Message(
                            "Select a placement or launch slot on this lane".into(),
                        ),
                    }
                }
                (RenameOrProperties | ExactValueEntry, CompositionTarget::Node(id)) => {
                    GraphVerbOutcome::PresentSheet(self.begin_authoring(Draft::edit(project, id)?))
                }
                (RenameOrProperties | ExactValueEntry, CompositionTarget::Lane(id)) => {
                    GraphVerbOutcome::RenameLane(id)
                }
                (DeleteOrClear, _) => {
                    GraphVerbOutcome::Message("Select a transform node to unwrap".into())
                }
                (ComposeOrCreate, _) => {
                    GraphVerbOutcome::Message("Add a transform on a lane or a node".into())
                }
                _ => GraphVerbOutcome::Done,
            });
        }
        if verb == ComposeOrCreate {
            return self.open_graph_add_picker().map(GraphVerbOutcome::Message);
        }
        let Some(target) = w.selected_graph_target(project) else {
            return Ok(GraphVerbOutcome::Done);
        };
        if verb == RenameOrProperties {
            let rack = match target {
                GraphTarget::Rack(rack) => rack,
                GraphTarget::Effect(id) => project.device(id).context("Effect missing")?.0,
                _ => {
                    return Ok(GraphVerbOutcome::Message(
                        "Select a rack or effect to route its output".into(),
                    ))
                }
            };
            return match rack {
                RackRef::Rack(id) => self
                    .open_graph_route_rack_picker(doc, id)
                    .map(GraphVerbOutcome::Message),
                RackRef::Master => Ok(GraphVerbOutcome::Message(
                    "Master is the final output Rack".into(),
                )),
            };
        }
        let cables = Parameters::for_edit(playback, assets, w.arrange().step).graph_cables(target);
        let remove = verb != ExactValueEntry;
        match cables.as_slice() {
            [] => Ok(GraphVerbOutcome::Message(
                if remove {
                    "No removable cables attached to selected node"
                } else {
                    "No editable cables on this node · add a connection first"
                }
                .into(),
            )),
            [(cable, _, _)] if !remove => self
                .edit_graph_cable(playback, assets, *cable)
                .map(GraphVerbOutcome::EditCable),
            [(cable, _, _)] => Ok(GraphVerbOutcome::Author(cable.unlink())),
            _ if verb == DeleteContainer => Ok(GraphVerbOutcome::Select(SelectionEdit::Unlink(
                cables.into_iter().map(|(c, _, _)| c).collect(),
            ))),
            _ => self
                .open_graph_cable_picker(
                    if remove {
                        "UNLINK GRAPH CABLE"
                    } else {
                        "EDIT GRAPH CABLE"
                    }
                    .into(),
                    cables,
                    remove,
                )
                .map(GraphVerbOutcome::Message),
        }
    }

    pub(in crate::controller) fn wrap_lane(
        &mut self,
        doc: &Document,
        lane: Id,
    ) -> Result<Option<Box<PropertySheet>>> {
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
            return Ok(None);
        };
        self.wrap_site(doc, site, verbs::Wrap::Choose).map(Some)
    }
}

impl Editor {
    pub(in crate::controller) fn device_verb(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        hardware: &Hardware,
        verb: TargetVerb,
    ) -> Result<DeviceVerbOutcome> {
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
            let pickup = || DeviceVerbOutcome::Device(DeviceChoice::Pickup(!config.midi_pickup));
            return Ok(match verb {
                ResetDefault => DeviceVerbOutcome::Device(midi.reset_choice()),
                ComposeOrCreate => {
                    DeviceVerbOutcome::Message(self.open_midi_add_mapping_picker(playback, assets)?)
                }
                DeleteOrClear => {
                    DeviceVerbOutcome::Device(DeviceChoice::Mapping(MappingEdit::Remove))
                }
                DeleteContainer => DeviceVerbOutcome::Device(DeviceChoice::ClearMappings),
                MuteOrBypass if midi.selected_row() == Some(MidiDeckRow::Pickup) => pickup(),
                MuteOrBypass => {
                    DeviceVerbOutcome::Device(DeviceChoice::Mapping(MappingEdit::Invert))
                }
                RenameOrProperties => DeviceVerbOutcome::Device(DeviceChoice::RescanMidi),
                ActivateOrOpen | ExactValueEntry => match midi.selected_row() {
                    Some(MidiDeckRow::In) => {
                        DeviceVerbOutcome::Message(self.open_midi_port_picker(hardware, true)?)
                    }
                    Some(MidiDeckRow::Out) => {
                        DeviceVerbOutcome::Message(self.open_midi_port_picker(hardware, false)?)
                    }
                    Some(MidiDeckRow::Profile) => {
                        DeviceVerbOutcome::Message(self.open_midi_profile_picker(hardware)?)
                    }
                    Some(MidiDeckRow::Pads) => {
                        DeviceVerbOutcome::Message(self.open_midi_pad_mode_picker(hardware)?)
                    }
                    Some(MidiDeckRow::Pickup) => pickup(),
                    None => DeviceVerbOutcome::Learn,
                },
                _ => DeviceVerbOutcome::Done,
            });
        }
        if verb == RenameOrProperties {
            return Ok(DeviceVerbOutcome::Hardware(HardwareOp::RescanAudio));
        }
        if !matches!(verb, ExactValueEntry | ActivateOrOpen | ResetDefault) {
            return Ok(DeviceVerbOutcome::Done);
        }
        use AudioDeckRow::*;
        let choice = match capture.selected_audio_row() {
            Output if reset => DeviceChoice::Output(OutputEdit::Device(None)),
            Output => {
                return self
                    .open_audio_output_picker(hardware)
                    .map(DeviceVerbOutcome::Message)
            }
            Input if reset => InputEdit::Device(None).into(),
            Input => {
                return self
                    .open_audio_input_picker(hardware)
                    .map(DeviceVerbOutcome::Message)
            }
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
                    .map(DeviceVerbOutcome::Prompt)
            }
            SampleRate if reset => DeviceChoice::Output(OutputEdit::SampleRate(None)),
            SampleRate => {
                return self
                    .open_audio_sample_rate_picker(hardware)
                    .map(DeviceVerbOutcome::Message)
            }
            BufferSize if reset => DeviceChoice::Output(OutputEdit::BufferSize(None)),
            BufferSize => {
                return self
                    .open_audio_buffer_size_picker(hardware)
                    .map(DeviceVerbOutcome::Message)
            }
            AudioPanic | RestartAudio | RescanDevices if reset => {
                return Ok(DeviceVerbOutcome::Done)
            }
            AudioPanic => return Ok(DeviceVerbOutcome::AudioPanic),
            RestartAudio => return Ok(DeviceVerbOutcome::Hardware(HardwareOp::RestartAudio)),
            RescanDevices => return Ok(DeviceVerbOutcome::Hardware(HardwareOp::RescanAudio)),
        };
        Ok(DeviceVerbOutcome::Device(choice))
    }
}
