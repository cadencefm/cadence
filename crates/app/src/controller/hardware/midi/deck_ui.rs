//! Resolve a selected controller row into a typed interaction.
use super::MidiDeckRow as Row;
use crate::devices::{DeviceChoice, MappingEdit};
use crate::*;
use cadence_core::midi_map::MidiPadMode;

impl MidiState {
    pub(in crate::controller) fn selected_mapping(&self) -> Option<usize> {
        self.cursor().checked_sub(Row::COUNT)
    }

    pub(in crate::controller) fn selected_row(&self) -> Option<Row> {
        Row::from_index(self.cursor())
    }

    pub(in crate::controller) fn reset_choice(&self) -> DeviceChoice {
        match self.selected_row() {
            Some(Row::In) => DeviceChoice::MidiIn(None),
            Some(Row::Out) => DeviceChoice::MidiOut(None),
            Some(Row::Profile) => DeviceChoice::Profile("generic".into()),
            Some(Row::Pads) => DeviceChoice::PadMode(MidiPadMode::Notes),
            Some(Row::Pickup) => DeviceChoice::Pickup(true),
            None => DeviceChoice::Mapping(MappingEdit::Reset),
        }
    }
}

impl Hardware {
    pub(in crate::controller::hardware) fn selected_device_label(&self) -> (String, String) {
        if self.capture().devices().tab == DevicesTab::Audio {
            return (
                "Audio Device".into(),
                self.capture().selected_audio_row().label().into(),
            );
        }
        let midi = self.capture().midi();
        match midi.selected_row() {
            Some(Row::In) => ("MIDI IN".into(), midi.input_port().unwrap_or("Off").into()),
            Some(Row::Out) => (
                "MIDI OUT".into(),
                midi.output_port().unwrap_or("Off").into(),
            ),
            Some(Row::Profile) => ("Profile".into(), self.active_midi_profile().name),
            Some(Row::Pads) => (
                "Pad Mode".into(),
                self.config().midi_pad_mode.label().into(),
            ),
            Some(Row::Pickup) => (
                "Soft Pickup".into(),
                if self.config().midi_pickup {
                    "On"
                } else {
                    "Off"
                }
                .into(),
            ),
            None => midi
                .selected_mapping()
                .and_then(|i| self.effective_midi_mappings().into_iter().nth(i))
                .map(|(m, _)| (m.source.short_badge(), m.label))
                .unwrap_or_else(|| ("MIDI".into(), String::new())),
        }
    }
}

// ─── Audio & MIDI Device Pickers ─────────────────────────────────────────────
mod device_pickers {
    use crate::controller::editor::picker::{Pick, Picker};
    use crate::devices::DeviceChoice;
    use crate::preferences::{InputEdit, OutputEdit};
    use crate::*;
    use cadence_core::midi_map::{MidiPadMode, MidiTarget};

    fn audio_device_rows<'a>(
        devices: &'a [cadence_core::runtime::AudioDeviceInfo],
        active: Option<&'a str>,
    ) -> impl Iterator<Item = (Option<String>, String, String)> + 'a {
        devices.iter().map(move |device| {
            let mut tags = vec![format!("{} ch", device.channels)];
            if device.default_sample_rate > 0 {
                tags.push(crate::devices::format_sample_rate(
                    device.default_sample_rate,
                ));
            }
            if device.is_default {
                tags.push("OS Default".into());
            }
            if active == Some(device.name.as_str()) {
                tags.push("Active".into());
            }
            (
                Some(device.name.clone()),
                device.name.clone(),
                tags.join(" · "),
            )
        })
    }

    impl crate::Editor {
        pub(in crate::controller) fn open_midi_port_picker(
            &mut self,
            hardware: &Hardware,
            is_input: bool,
        ) -> Result<String> {
            let midi = hardware.capture().midi();
            let (available, connected, title, off) = if is_input {
                (
                    midi.input_ports(),
                    midi.input_port(),
                    "MIDI INPUT PORT",
                    "Disable MIDI input device",
                )
            } else {
                (
                    midi.output_ports(),
                    midi.output_port(),
                    "MIDI OUTPUT PORT",
                    "Disable MIDI output LED/OLED feedback",
                )
            };
            let rows = std::iter::once((None, "Off (Disconnected)".into(), off.into())).chain(
                available.iter().map(|name| {
                    let detail = if connected == Some(name.as_str()) {
                        "Connected"
                    } else {
                        "Available OS MIDI port"
                    };
                    (Some(name.clone()), name.clone(), detail.into())
                }),
            );
            Ok(self.open_picker(Picker::choices(
                title,
                "MIDI settings unchanged",
                rows,
                Some(&connected.map(str::to_owned)),
                |port| {
                    Pick::Device(if is_input {
                        DeviceChoice::MidiIn(port)
                    } else {
                        DeviceChoice::MidiOut(port)
                    })
                },
            )))
        }

        pub(in crate::controller) fn open_midi_profile_picker(
            &mut self,
            hardware: &Hardware,
        ) -> Result<String> {
            use cadence_core::midi_map::MidiProfile;
            let current = hardware
                .capture()
                .midi()
                .custom_profile()
                .is_none()
                .then(|| {
                    MidiProfile::BUILTIN_IDS
                        .iter()
                        .copied()
                        .find(|&id| id == hardware.config().midi_profile)
                })
                .flatten();
            let rows = MidiProfile::BUILTIN_IDS.iter().map(|&id| {
                let profile = MidiProfile::by_id(id);
                (
                    id,
                    profile.name,
                    format!(
                        "{} bindings · feedback {}",
                        profile.mappings.len(),
                        profile.feedback.label()
                    ),
                )
            });
            let mut picker = Picker::choices(
                "MIDI CONTROLLER PROFILE",
                "MIDI settings unchanged",
                rows,
                current.as_ref(),
                |id| Pick::Device(DeviceChoice::Profile(id.to_owned())),
            );
            for (target, name, detail) in [
                (
                    FileHubTarget::LoadMidiProfile,
                    "Load Custom Profile (.midi.json)…",
                    "Browse or import a custom controller profile JSON via File Hub",
                ),
                (
                    FileHubTarget::SaveMidiProfile,
                    "Save Active Profile (.midi.json)…",
                    "Export active profile and user MIDI Learn mappings via File Hub",
                ),
            ] {
                picker.push_action(Pick::FileHub(target), name, detail);
            }
            Ok(self.open_picker(picker))
        }

        pub(in crate::controller) fn open_midi_pad_mode_picker(
            &mut self,
            hardware: &Hardware,
        ) -> Result<String> {
            let rows = MidiPadMode::ALL.iter().copied().map(|mode| {
                let desc = match mode {
                    MidiPadMode::Notes => "Play Rack kits & instruments directly with pad velocity",
                    MidiPadMode::Sections => "Pads 1–8 jump directly to Song Sections 1–8",
                    MidiPadMode::Mutes => "Pads 1–8 toggle Lane Mutes 1–8",
                };
                (mode, mode.label().into(), desc.into())
            });
            Ok(self.open_picker(Picker::choices(
                "PERFORMANCE PAD MODE",
                "MIDI settings unchanged",
                rows,
                Some(&hardware.config().midi_pad_mode),
                |mode| Pick::Device(DeviceChoice::PadMode(mode)),
            )))
        }

        pub(in crate::controller) fn open_midi_add_mapping_picker(
            &mut self,
            playback: &Playback,
            assets: &AssetCatalogs,
        ) -> Result<String> {
            use cadence_core::midi_map::MidiTransportAction;
            let project = playback.document().project();
            let params = Parameters::for_edit(playback, assets, self.workspace().arrange().step);
            let mut items = Vec::new();
            let mut push_target = |target: MidiTarget, name: String, detail: String| {
                items.push((
                    Pick::Device(DeviceChoice::Learn(target, name.clone())),
                    name,
                    detail,
                ));
            };
            // 1. Transport actions
            for action in MidiTransportAction::ALL {
                push_target(
                    MidiTarget::Transport { action },
                    format!("Transport · {}", action.label()),
                    "Hardware button / encoder transport control".into(),
                );
            }

            // 2. Smart Macros (Project Macros M1–M8 + Focused Smart Macros 1–8)
            for slot in 0..cadence_core::macros::MAX_PROJECT_MACROS {
                let mname = project.macro_control(slot as u8).map_or_else(
                    || cadence_core::macros::MacroControl::default_name(slot as u8),
                    |m| m.name.clone(),
                );
                push_target(
                    MidiTarget::ProjectMacro { slot },
                    format!("Project Macro M{} · {mname}", slot + 1),
                    "Fixed Project Macro dial M1–M8".into(),
                );
            }
            for slot in 0..cadence_core::macros::MAX_PROJECT_MACROS {
                push_target(
                    MidiTarget::FocusedMacro { slot },
                    format!("Smart Macro {} (Focused)", slot + 1),
                    "Tracks focused Instrument/Effect/Channel or Project Macros".into(),
                );
            }

            // 3. Sections (all project sections, or slots 1–8)
            let sec_count = project.sections.len().max(8);
            for index in 0..sec_count {
                let label = project.sections.get(index).map_or_else(
                    || format!("Section {}", index + 1),
                    |s| format!("Section {} · {}", index + 1, s.name),
                );
                push_target(
                    MidiTarget::LaunchSection { index },
                    label,
                    "Trigger section jump on launch boundary".into(),
                );
            }

            // 4. Master & Lanes (Gain / Mute / Solo / Bank Part launch)
            let master_gain = ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Gain,
            };
            push_target(
                MidiTarget::Param {
                    address: master_gain,
                },
                "Master · Gain".into(),
                "Master Rack output fader".into(),
            );
            let lane_count = project.lanes.len().max(4);
            for lane_index in 0..lane_count {
                let lane_name = project
                    .lanes
                    .get(lane_index)
                    .map_or_else(|| format!("Lane {}", lane_index + 1), |l| l.name.clone());
                push_target(
                    MidiTarget::LaneGain { lane_index },
                    format!("Lane {} Gain · {lane_name}", lane_index + 1),
                    "Rack fader following arrangement lane order".into(),
                );
                push_target(
                    MidiTarget::MuteLane { lane_index },
                    format!("Mute Lane {} · {lane_name}", lane_index + 1),
                    "Toggle lane mute".into(),
                );
                push_target(
                    MidiTarget::SoloLane { lane_index },
                    format!("Solo Lane {} · {lane_name}", lane_index + 1),
                    "Toggle lane solo".into(),
                );
                if let Some(lane) = project.lanes.get(lane_index) {
                    for (slot_index, launch) in lane.launch.iter().enumerate() {
                        let nname = playback.lane_launch_label(lane.id, launch.node);
                        push_target(
                            MidiTarget::LaunchLaneSlot {
                                lane_index,
                                slot_index,
                            },
                            format!("Launch {lane_name} · {nname}"),
                            format!("Lane {} · Launch slot {}", lane_index + 1, slot_index + 1),
                        );
                    }
                }
            }

            // 5. All automatable ParamRef targets across Rack, Zone, Module, Cable, Out,
            //    Send, Effect, Node, Lane, Song, and Section (shared SPOT with Macro Bind picker).
            for (address, label, current) in params.all_bindable_macro_targets() {
                if address == master_gain {
                    continue;
                }
                push_target(
                    MidiTarget::Param { address },
                    label,
                    format!("Direct parameter · {current}"),
                );
            }

            Ok(self.open_picker(Picker::actions(
                "ADD MIDI MAPPING",
                "No MIDI mapping added",
                items,
            )))
        }

        pub(in crate::controller) fn open_audio_output_picker(
            &mut self,
            hardware: &Hardware,
        ) -> Result<String> {
            let inventory = &hardware.capture().devices().inventory;
            let detail = match &inventory.active_output {
                Some(active) => format!("Follow OS default output (active: {active})"),
                None => "Follow OS default audio output device".into(),
            };
            let rows = std::iter::once((None, "System Default".into(), detail)).chain(
                audio_device_rows(&inventory.outputs, inventory.active_output.as_deref()),
            );
            Ok(self.open_picker(Picker::choices(
                "AUDIO OUTPUT DEVICE",
                "Audio device settings unchanged",
                rows,
                Some(&hardware.config().audio_output_device),
                |value| Pick::Device(DeviceChoice::Output(OutputEdit::Device(value))),
            )))
        }

        pub(in crate::controller) fn open_audio_input_picker(
            &mut self,
            hardware: &Hardware,
        ) -> Result<String> {
            let rows = std::iter::once((
                None,
                "None".into(),
                "Disable audio input (no OS microphone stream opened)".into(),
            ))
            .chain(audio_device_rows(
                &hardware.capture().devices().inventory.inputs,
                None,
            ));
            Ok(self.open_picker(Picker::choices(
                "AUDIO INPUT DEVICE",
                "Audio device settings unchanged",
                rows,
                Some(&hardware.config().audio_input_device),
                |value| Pick::Device(DeviceChoice::from(InputEdit::Device(value))),
            )))
        }

        pub(in crate::controller) fn open_audio_sample_rate_picker(
            &mut self,
            hardware: &Hardware,
        ) -> Result<String> {
            let active = hardware.capture().devices().inventory.active_sample_rate;
            let detail = if active > 0 {
                format!(
                    "Use hardware device default (active: {})",
                    crate::devices::format_sample_rate(active)
                )
            } else {
                "Use hardware device default sample rate".into()
            };
            let rows = std::iter::once((None, "Auto (Device)".into(), detail)).chain(
                hardware.available_sample_rates().into_iter().map(|rate| {
                    let suffix = if active == rate { " · Active" } else { "" };
                    (
                        Some(rate),
                        crate::devices::format_sample_rate(rate),
                        format!("{rate} Hz{suffix}"),
                    )
                }),
            );
            Ok(self.open_picker(Picker::choices(
                "AUDIO SAMPLE RATE",
                "Audio device settings unchanged",
                rows,
                Some(&hardware.config().audio_sample_rate),
                |value| Pick::Device(DeviceChoice::Output(OutputEdit::SampleRate(value))),
            )))
        }

        pub(in crate::controller) fn open_audio_buffer_size_picker(
            &mut self,
            hardware: &Hardware,
        ) -> Result<String> {
            let sr = hardware.effective_audio_sample_rate(0);
            let auto_fr = cadence_core::runtime::default_auto_buffer_frames(sr);
            let rows = std::iter::once((
                None,
                crate::devices::auto_buffer_label().into(),
                format!(
                    "Default: {} at {}",
                    crate::devices::format_buffer_latency(auto_fr, sr),
                    crate::devices::format_sample_rate(sr)
                ),
            ))
            .chain(hardware.available_buffer_sizes().into_iter().map(|frames| {
                let detail = match frames {
                    0..=128 => "Ultra-low latency · higher CPU sensitivity",
                    129..=256 => "Low latency · responsive live performance",
                    257..=512 => "Balanced studio latency & headroom",
                    _ => "High safety headroom · prevents xruns",
                };
                (
                    Some(frames),
                    crate::devices::format_buffer_latency(frames, sr),
                    detail.into(),
                )
            }));
            Ok(self.open_picker(Picker::choices(
                "AUDIO BUFFER SIZE",
                "Audio device settings unchanged",
                rows,
                Some(&hardware.config().audio_buffer_size),
                |value| Pick::Device(DeviceChoice::Output(OutputEdit::BufferSize(value))),
            )))
        }
    }
}
