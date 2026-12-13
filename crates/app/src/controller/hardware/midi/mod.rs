//! Pure MIDI controller routing, 1-key MIDI Learn, device profiles, Focused Smart Macros,
//! soft-pickup takeover, live MIDI note recording (step & quantized), and semantic
//! bi-directional hardware feedback (RGB pad LEDs, OLED display, transport LEDs, CC echo).
mod deck_ui;
mod dispatch;
mod feedback;
mod learn;
mod record;
#[cfg(test)]
mod tests;

use crate::live_session::{MixFlag, SwitchIntent};
use crate::*;
use cadence_core::midi_map::{
    FeedbackProtocol, MidiFeedback, MidiMapping, MidiPadMode, MidiProfile,
};
use cadence_core::music::note_name;
use cadence_core::runtime::{MidiInputEvent, MidiMessage, MidiPortScan};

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

impl App {
    /// Whether the Devices lens currently has focus.
    pub fn devices_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Midi)
    }

    /// Active device profile (custom loaded JSON overrides built-in ID).
    pub fn active_midi_profile(&self) -> MidiProfile {
        if let Some(custom) = self.midi().custom_profile() {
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
        self.hardware
            .preferences
            .effective_mappings(self.active_midi_profile())
    }

    /// Update the discovered OS MIDI input/output port lists from the host bridge.
    #[must_use = "apply the connection changes on the host"]
    pub fn observe_midi_ports(
        &mut self,
        inputs: impl Into<MidiPortScan>,
        outputs: impl Into<MidiPortScan>,
    ) -> MidiConnectRequest {
        self.hardware
            .capture
            .discover_midi_ports(inputs.into(), outputs.into())
    }

    pub fn reset_midi_pickup(&mut self) {
        self.hardware.capture.reset_midi_pickup();
    }

    pub(crate) fn activate_midi_profile(&mut self, profile: Option<MidiProfile>) {
        self.hardware.capture.activate_midi_profile(profile);
        self.hardware
            .capture
            .constrain_midi_rows(self.effective_midi_mappings().len());
    }

    fn midi_bindings_changed(&mut self) {
        self.hardware.capture.reset_midi_pickup();
        self.hardware
            .capture
            .constrain_midi_rows(self.effective_midi_mappings().len());
        self.maybe_persist_config();
    }

    /// Dispatch an incoming MIDI message through Learn, live recording, profile bindings, or note playback.
    pub fn handle_midi(&mut self, event: impl Into<MidiInputEvent>) -> Result<Outcome> {
        let res = match event.into() {
            MidiInputEvent::Message(message) => self.handle_midi_event_inner(message),
            MidiInputEvent::Lost(count) => {
                let mut out = Outcome::releasing(self.hardware.capture.lost_midi_events(count));
                self.finish_gesture();
                if let Some(warning) = self.midi().input_warning() {
                    self.set_status(warning.to_owned());
                }
                self.sync_midi_feedback(&mut out);
                Ok(out)
            }
        };
        self.sync_viewports();
        res
    }

    fn handle_midi_event_inner(&mut self, message: MidiMessage) -> Result<Outcome> {
        let (src_text, val_text) = match message {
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
            MidiMessage::ProgramChange { channel, program } => {
                (format!("PC ch{}", channel + 1), format!("#{}", program + 1))
            }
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
        };
        if let Some((target, source)) = self
            .hardware
            .capture
            .observe_midi_message(message, &src_text, &val_text)
        {
            return Ok(self.complete_midi_learn(target, source));
        }

        // A key already sounding belongs to the rack that received its attack,
        // even if a mapping has since been installed for that note.
        if let MidiMessage::NoteOff { channel, note } = message {
            if let Some(mut out) = self.hardware.capture.release_midi_note(channel, note) {
                self.sync_midi_feedback(&mut out);
                return Ok(out);
            }
        }

        if let MidiMessage::Mmc { command } = message {
            let mut out = match command {
                0x01 => self.apply(Action::Stop)?,
                0x02 | 0x03 => self.apply(Action::Play { playing: true })?,
                0x06 => self.toggle_midi_record(),
                0x09 => self.apply(Request::TogglePlay)?,
                _ => Outcome::default(),
            };
            self.hardware
                .capture
                .push_midi_log(src_text, val_text, self.status().to_owned());
            self.sync_midi_feedback(&mut out);
            return Ok(out);
        }

        let mappings = self.effective_midi_mappings();
        let matched: Vec<MidiMapping> = mappings
            .into_iter()
            .filter_map(|(m, _)| {
                let hit = match message {
                    MidiMessage::Control {
                        channel,
                        controller,
                        ..
                    } => m.source.matches_cc(channel, controller),
                    MidiMessage::NoteOn { channel, note, .. }
                    | MidiMessage::NoteOff { channel, note } => {
                        m.source.matches_note(channel, note)
                    }
                    MidiMessage::PitchBend { channel, .. } => m.source.matches_pitch_bend(channel),
                    _ => false,
                };
                hit.then_some(m)
            })
            .collect();

        if !matched.is_empty() {
            let mut total_out = Outcome::default();
            let mut action_desc = String::new();
            for mapping in matched {
                let res = self.dispatch_midi_mapping(&mapping, message)?;
                if !res.1.is_empty() {
                    action_desc = res.1;
                }
                total_out.merge(res.0);
            }
            self.hardware
                .capture
                .push_midi_log(src_text, val_text, action_desc);
            self.sync_midi_feedback(&mut total_out);
            return Ok(total_out);
        }

        let profile = self.active_midi_profile();
        if let MidiMessage::NoteOn { channel, note, .. } = message {
            let channel_ok = profile.pad_channel.is_none_or(|pc| pc == channel);
            if channel_ok {
                if let Some(pad_idx) = profile.pad_notes.iter().position(|&n| n == note) {
                    match self.config().midi_pad_mode {
                        MidiPadMode::Sections => {
                            let mut out = self.apply(Request::SongSection(pad_idx))?;
                            let sec_name = self
                                .project()
                                .sections
                                .get(pad_idx)
                                .map_or("Section", |s| s.name.as_str())
                                .to_string();
                            self.hardware.capture.push_midi_log(
                                src_text,
                                val_text,
                                format!("Pad {} → {sec_name}", pad_idx + 1),
                            );
                            out.midi_feedback.push(MidiFeedback::Display {
                                line1: format!("Section {}", pad_idx + 1),
                                line2: sec_name,
                                value_bar: None,
                            });
                            self.sync_midi_feedback(&mut out);
                            return Ok(out);
                        }
                        MidiPadMode::Mutes => {
                            if let Some(lane) = self.project().lanes.get(pad_idx) {
                                let lane_id = lane.id;
                                let lane_name = lane.name.clone();
                                let mut out = self.apply(Request::LaneSwitch(
                                    lane_id,
                                    MixFlag::Mute,
                                    SwitchIntent::Toggle,
                                ))?;
                                let state = if self.effective_lane_muted(lane_id) {
                                    "MUTED"
                                } else {
                                    "ACTIVE"
                                };
                                self.hardware.capture.push_midi_log(
                                    src_text,
                                    val_text,
                                    format!("{lane_name} {state}"),
                                );
                                out.midi_feedback.push(MidiFeedback::Display {
                                    line1: lane_name,
                                    line2: state.into(),
                                    value_bar: None,
                                });
                                self.sync_midi_feedback(&mut out);
                                return Ok(out);
                            }
                        }
                        MidiPadMode::Notes => {}
                    }
                }
            }
        }

        let mut out = match message {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => {
                let velocity = cadence_core::domain::Velocity::from_midi_u7(velocity);
                let attack = self
                    .jam_attack(note, velocity.as_f32(), true)?
                    .context("MIDI note: select a lane or Voice Rack to play")?;
                let mut out = self.hardware.capture.press_midi_note(channel, attack);
                let mut action = format!("Play {}", note_name(note));
                if self.midi().recording() {
                    match self.record_midi_note(note, velocity, attack.lane_id) {
                        Ok((rec_out, rec_label)) => {
                            out.merge(rec_out);
                            action = rec_label;
                        }
                        Err(err) => {
                            let msg = format!("MIDI Rec skipped: {err:#}");
                            self.set_status(msg.clone());
                            action = msg;
                        }
                    }
                }
                self.hardware
                    .capture
                    .push_midi_log(src_text, val_text, action);
                out
            }
            MidiMessage::NoteOff { .. } => return Ok(Outcome::default()),
            MidiMessage::ProgramChange { program, .. } => {
                let out = self.apply(Request::SongSection(usize::from(program)))?;
                self.hardware.capture.push_midi_log(
                    src_text,
                    val_text,
                    format!("Section {}", program + 1),
                );
                out
            }
            MidiMessage::Control { .. } | MidiMessage::PitchBend { .. } => {
                self.hardware
                    .capture
                    .push_midi_log(src_text, val_text, "unmapped".into());
                Outcome::default()
            }
            MidiMessage::Mmc { .. } => Outcome::default(),
        };
        self.sync_midi_feedback(&mut out);
        Ok(out)
    }
}
