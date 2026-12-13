//! Pure MIDI controller routing, 1-key MIDI Learn, device profiles, Focused Smart Macros,
//! soft-pickup takeover, live MIDI note recording (step & quantized), and semantic
//! bi-directional hardware feedback (RGB pad LEDs, OLED display, transport LEDs, CC echo).
mod deck_ui;
mod dispatch;
mod feedback;
mod learn;
#[cfg(test)]
mod tests;

use crate::live_session::MixFlag;
use crate::*;
use cadence_core::midi_map::{FeedbackProtocol, MidiMapping, MidiPadMode, MidiProfile};
use cadence_core::music::note_name;
use cadence_core::runtime::{MidiMessage, MidiPortScan};

pub(in crate::controller) use dispatch::{
    MidiInputOutcome, MidiLearnOutcome, MidiStep, MidiTransportOp, MidiUnlearnOutcome,
};
pub(in crate::controller) use feedback::Feedback;
use std::cell::OnceCell;

pub struct Surface<'a> {
    editor: &'a Editor,
    workspace: &'a workspace::Workspace,
    playback: &'a Playback,
    project: &'a Project,
    parameters: Parameters<'a>,
    hardware: &'a Hardware,
    mappings: OnceCell<Vec<(MidiMapping, bool)>>,
    focused: OnceCell<Vec<(String, ParamRef)>>,
}

impl<'a> Surface<'a> {
    pub(crate) fn new(
        editor: &'a Editor,
        playback: &'a Playback,
        hardware: &'a Hardware,
        parameters: Parameters<'a>,
    ) -> Self {
        Self {
            editor,
            workspace: editor.workspace(),
            playback,
            project: playback.document().project(),
            parameters,
            hardware,
            mappings: OnceCell::new(),
            focused: OnceCell::new(),
        }
    }

    pub(in crate::controller::hardware) fn new_authored(
        editor: &'a Editor,
        playback: &'a Playback,
        hardware: &'a Hardware,
        parameters: Parameters<'a>,
    ) -> Self {
        Self {
            editor,
            workspace: editor.workspace(),
            playback,
            project: playback.document().authored_project(),
            parameters,
            hardware,
            mappings: OnceCell::new(),
            focused: OnceCell::new(),
        }
    }
    fn controls(&self) -> Controls<'a> {
        Controls::new(
            self.workspace,
            self.parameters,
            self.playback.document().flags(),
        )
    }
    pub fn profile(&self) -> MidiProfile {
        self.hardware.active_midi_profile()
    }

    pub(crate) fn mappings(&self) -> &[(MidiMapping, bool)] {
        self.mappings
            .get_or_init(|| self.hardware.effective_midi_mappings())
    }
}

pub(crate) const RELATIVE_STEP: f32 = 0.015;

/// Typed rows of the `DEVICE & PROFILE` section on the MIDI Devices tab,
/// mirroring [`crate::AudioDeckRow`] and [`crate::SettingsCoreRow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiDeckRow {
    In,
    Out,
    Profile,
    Pads,
    Pickup,
}

impl MidiDeckRow {
    const ROWS: &'static [Self] = &[Self::In, Self::Out, Self::Profile, Self::Pads, Self::Pickup];
    pub const COUNT: usize = Self::ROWS.len();

    pub const fn last_index(mappings: usize) -> usize {
        Self::COUNT - 1 + mappings
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(idx: usize) -> Option<Self> {
        Self::ROWS.get(idx).copied()
    }
}

/// One recent incoming MIDI message displayed in the MIDI Deck activity monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiLogEntry {
    pub source: String,
    pub value: String,
    pub action: String,
}

/// The connection requested or observed for one direction. Only a previously
/// configured or connected port may reconnect after a hardware change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MidiPort {
    #[default]
    Off,
    Connected(String),
    Missing(String),
}

impl MidiPort {
    pub fn active(&self) -> Option<&str> {
        match self {
            Self::Connected(name) => Some(name),
            Self::Off | Self::Missing(_) => None,
        }
    }

    pub(crate) fn reconcile(&self, scan: &MidiPortScan) -> Option<Self> {
        let name = match self {
            Self::Off => return None,
            Self::Connected(name) if !scan.connection_lost && scan.names.contains(name) => {
                return None
            }
            Self::Connected(name) | Self::Missing(name) => name,
        };
        if scan.names.iter().filter(|other| *other == name).count() == 1 {
            Some(Self::Connected(name.clone()))
        } else if matches!(self, Self::Connected(_)) {
            Some(Self::Missing(name.clone()))
        } else {
            None
        }
    }
}

impl From<Option<String>> for MidiPort {
    fn from(port: Option<String>) -> Self {
        port.map_or(Self::Off, Self::Connected)
    }
}

/// An absent direction leaves its current connection intact.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiConnectRequest {
    pub input: Option<MidiPort>,
    pub output: Option<MidiPort>,
}

impl MidiConnectRequest {
    pub fn is_empty(&self) -> bool {
        self.input.is_none() && self.output.is_none()
    }

    pub fn merge(&mut self, next: Self) {
        if next.input.is_some() {
            self.input = next.input;
        }
        if next.output.is_some() {
            self.output = next.output;
        }
    }
}

impl crate::Hardware {
    /// Active device profile (custom loaded JSON overrides built-in ID).
    pub fn active_midi_profile(&self) -> MidiProfile {
        if let Some(custom) = self.capture().midi().custom_profile() {
            return custom.clone();
        }
        MidiProfile::by_id(&self.config().midi_profile)
    }

    /// Active feedback wire protocol from the current device profile.
    pub fn active_midi_feedback_protocol(&self) -> FeedbackProtocol {
        self.active_midi_profile().feedback
    }

    /// Merged effective MIDI mappings: user-learned mappings take precedence over profile defaults.
    /// Returns `(mapping, is_user_mapping)`.
    pub fn effective_midi_mappings(&self) -> Vec<(MidiMapping, bool)> {
        self.preferences()
            .effective_mappings(self.active_midi_profile())
    }
}
pub(super) use dispatch::tapped_tempo;
pub(in crate::controller) use dispatch::{ControlMove, Operation, Turn};
pub(super) use learn::mode as learning_mode;

pub(super) fn describe(message: MidiMessage) -> (String, String) {
    match message {
        MidiMessage::NoteOn {
            channel,
            note,
            velocity,
        } => (
            format!("{} ch{}", note_name(note), channel + 1),
            format!("vel {velocity}"),
        ),
        MidiMessage::NoteOff { channel, note } => (
            format!("{} ch{}", note_name(note), channel + 1),
            "off".into(),
        ),
        MidiMessage::ProgramChange { channel, program } => (
            format!("PC ch{}", channel + 1),
            format!("#{}", usize::from(program) + 1),
        ),
        MidiMessage::Control {
            channel,
            controller,
            value,
        } => (
            format!("CC {controller:3} ch{}", channel + 1),
            format!("{value:3}"),
        ),
        MidiMessage::PitchBend { channel, value } => {
            (format!("Bend ch{}", channel + 1), format!("{value:+5}"))
        }
        MidiMessage::Mmc { command } => (
            "MMC".into(),
            match command {
                0x01 => "Stop".into(),
                0x02 | 0x03 => "Play".into(),
                0x06 => "Rec".into(),
                0x09 => "Pause".into(),
                other => format!("0x{other:02X}"),
            },
        ),
    }
}

pub(in crate::controller) enum Incoming {
    Lost(Outcome),
    Released(Outcome),
    Learned(devices::DeviceUpdate),
    Message {
        source: String,
        value: String,
        message: MidiMessage,
    },
}

impl Surface<'_> {
    pub(in crate::controller) fn routes(&self, message: MidiMessage) -> Vec<Operation> {
        let mut operations = Vec::new();
        if let MidiMessage::Mmc { command } = message {
            let op = match command {
                0x01 => Operation::Transport {
                    op: MidiTransportOp::Stop,
                    label: "MIDI",
                },
                0x02 | 0x03 => Operation::Transport {
                    op: MidiTransportOp::Play,
                    label: "MIDI",
                },
                0x06 => Operation::Transport {
                    op: MidiTransportOp::ToggleRecord,
                    label: "MIDI",
                },
                0x09 => Operation::Transport {
                    op: MidiTransportOp::PlayPause,
                    label: "MIDI",
                },
                _ => return operations,
            };
            operations.push(op);
            return operations;
        }
        let hits: Vec<(&MidiMapping, bool)> = self
            .mappings()
            .iter()
            .filter(|(mapping, _)| mapping.source.matches_message(message))
            .map(|(mapping, is_user)| (mapping, *is_user))
            .collect();
        let matched = !hits.is_empty();
        if matched {
            let has_user = hits.iter().any(|&(_, is_user)| is_user);
            let has_exact = hits
                .iter()
                .filter(|&&(_, is_user)| !has_user || is_user)
                .any(|&(mapping, _)| mapping.source.is_exact_channel());
            for (mapping, is_user) in hits {
                if (has_user && !is_user) || (has_exact && !mapping.source.is_exact_channel()) {
                    continue;
                }
                operations.extend(self.mapping(mapping, message));
            }
        }
        if !matched {
            let op = match message {
                MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity,
                } => {
                    let profile = self.hardware.active_midi_profile();
                    let pad = profile
                        .pad_channel
                        .is_none_or(|c| c == channel)
                        .then(|| profile.pad_notes.iter().position(|&n| n == note))
                        .flatten();
                    match (pad, self.hardware.config().midi_pad_mode) {
                        (Some(index), MidiPadMode::Sections) => Operation::Section(index),
                        (Some(index), MidiPadMode::Mutes) if index < self.project.lanes.len() => {
                            Operation::Switch {
                                lane: self.project.lanes[index].id,
                                flag: MixFlag::Mute,
                                intent: crate::live_session::SwitchIntent::Toggle,
                            }
                        }
                        _ => Operation::Note {
                            channel,
                            note,
                            velocity: cadence_core::domain::Velocity::from_midi_u7(velocity),
                        },
                    }
                }
                MidiMessage::ProgramChange { program, .. } => {
                    Operation::Section(usize::from(program))
                }
                MidiMessage::Control { .. } | MidiMessage::PitchBend { .. } => Operation::Unmapped,
                _ => return operations,
            };
            operations.push(op);
        }
        operations
    }
}
