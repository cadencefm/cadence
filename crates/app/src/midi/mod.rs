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

use crate::verbs::ObjectVerb;
use crate::*;
use cadence_core::midi_map::{
    FeedbackProtocol, MidiFeedback, MidiMapping, MidiPadMode, MidiProfile, MidiProfileCatalog,
};
use cadence_core::music::note_name;
use cadence_core::runtime::{MidiInputEvent, MidiMessage, MidiPortScan};

pub(super) const RELATIVE_STEP: f32 = 0.015;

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

    /// The controller profiles there are to choose from.
    pub fn controllers(&self) -> &MidiProfileCatalog {
        self.assets().controllers()
    }

    /// The profile loaded from a file of the musician's choice, else the chosen one from the
    /// list. Generic MIDI stands in while a chosen profile is missing.
    pub fn active_midi_profile(&self) -> MidiProfile {
        let controllers = self.controllers();
        self.midi()
            .custom_profile()
            .or_else(|| controllers.find(&self.config().midi_profile))
            .unwrap_or_else(|| controllers.generic())
            .clone()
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

    /// Update the discovered OS MIDI input/output port lists from the host bridge.
    #[must_use = "apply the connection changes on the host"]
    pub fn observe_midi_ports(
        &mut self,
        inputs: impl Into<MidiPortScan>,
        outputs: impl Into<MidiPortScan>,
    ) -> MidiConnectRequest {
        self.capture_mut()
            .discover_midi_ports(inputs.into(), outputs.into())
    }

    pub fn reset_midi_pickup(&mut self) {
        self.capture_mut().reset_midi_pickup();
    }

    pub(crate) fn activate_midi_profile(&mut self, profile: Option<MidiProfile>) {
        self.capture_mut().activate_midi_profile(profile);
        self.constrain_midi_rows();
    }

    /// Why the chosen controller profile isn't in use, or is running from an older copy.
    pub fn midi_profile_problem(&self) -> Option<String> {
        if self.config().midi_profile_path.is_some() {
            return self.midi().custom_profile_error().map(str::to_owned);
        }
        let chosen = &self.config().midi_profile;
        let controllers = self.controllers();
        match controllers.problem(chosen) {
            Some(problem) => Some(problem.to_owned()),
            None if controllers.find(chosen).is_some() => None,
            None => Some(format!("No profile '{chosen}' in controllers")),
        }
    }

    /// The file that the active profile came from.
    pub(crate) fn active_midi_profile_file(&self) -> Option<PathBuf> {
        let custom = self.midi().custom_profile().is_some();
        let custom = self.config().midi_profile_path.clone().filter(|_| custom);
        custom.or_else(|| {
            let id = self.active_midi_profile().id;
            self.controllers().file(&id).map(Path::to_owned)
        })
    }

    /// Whether the active profile's file has gone, so that leaving it would lose it.
    pub(crate) fn midi_profile_is_the_only_copy(&self) -> bool {
        let file = self.active_midi_profile_file();
        file.is_some_and(|file| !self.io().exists(&file))
    }

    /// Where the active profile is saved unless the musician chooses another place. Controls
    /// learned on Generic MIDI make a new controller, which leaves Generic as it was.
    pub(crate) fn own_midi_profile_file(&self) -> Option<PathBuf> {
        let controllers = self.controllers();
        let id = self.active_midi_profile().id;
        if id != MidiProfile::GENERIC_ID || controllers.file(&id).is_some() {
            return controllers.own_file(&id);
        }
        let taken = |file: &PathBuf| self.io().exists(file);
        std::iter::once("my_controller".to_owned())
            .chain((2..).map(|n| format!("my_controller_{n}")))
            .map(|id| controllers.own_file(&id))
            .find(|file| !file.as_ref().is_some_and(taken))?
    }

    /// Take up controller profiles added or edited since the last look. Knobs and lights are
    /// disturbed only if the profile in use has changed.
    pub(crate) fn rescan_controllers(&mut self) {
        let before = self.active_midi_profile();
        let listed = self.midi().custom_profile().is_none();
        let in_use = listed.then_some(before.id.as_str());
        let owners = self.owners();
        owners.assets.rescan_controllers(owners.io, in_use);
        self.reread_custom_midi_profile();
        if self.active_midi_profile() != before {
            self.capture_mut().midi_profile_changed();
            self.constrain_midi_rows();
        }
    }

    pub(crate) fn reread_custom_midi_profile(&mut self) {
        let Some(path) = &self.config().midi_profile_path else {
            return;
        };
        let read = self
            .io()
            .load_midi_profile(path)
            .map_err(|err| format!("Cannot read {}: {}", path.display(), err.root_cause()));
        self.capture_mut().reread_custom_midi_profile(read);
    }

    /// Keep the MIDI deck's cursor on a row that exists.
    pub(crate) fn constrain_midi_rows(&mut self) {
        let mappings = self.effective_midi_mappings().len();
        self.capture_mut().constrain_midi_rows(mappings);
    }

    fn midi_bindings_changed(&mut self) {
        self.capture_mut().reset_midi_pickup();
        self.constrain_midi_rows();
        self.maybe_persist_config();
    }

    /// Dispatch an incoming MIDI message through Learn, live recording, profile bindings, or note playback.
    pub fn handle_midi(&mut self, event: impl Into<MidiInputEvent>) -> Result<Outcome> {
        let res = match event.into() {
            MidiInputEvent::Message(message) => self.handle_midi_event_inner(message),
            MidiInputEvent::Lost(count) => {
                let mut out = Outcome::releasing(self.capture_mut().lost_midi_events(count));
                self.break_coalesce();
                if let Some(warning) = self.capture().midi().input_warning() {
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
            .capture_mut()
            .observe_midi_message(message, &src_text, &val_text)
        {
            return Ok(self.complete_midi_learn(target, source));
        }

        // A key already sounding belongs to the rack that received its attack,
        // even if a mapping has since been installed for that note.
        if let MidiMessage::NoteOff { channel, note } = message {
            if let Some(mut out) = self.capture_mut().release_midi_note(channel, note) {
                self.sync_midi_feedback(&mut out);
                return Ok(out);
            }
        }

        if let MidiMessage::Mmc { command } = message {
            let mut out = match command {
                0x01 => self.apply_stop()?,
                0x02 | 0x03 => self.apply_play(true)?,
                0x06 => self.toggle_midi_record(),
                0x09 => self.apply_play(!self.session().performance().playing)?,
                _ => Outcome::default(),
            };
            let status = self.status().to_owned();
            self.capture_mut().push_midi_log(src_text, val_text, status);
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
            self.capture_mut()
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
                            let mut out = self.trigger_section_jump(pad_idx)?;
                            let sec_name = self
                                .doc()
                                .project()
                                .sections
                                .get(pad_idx)
                                .map_or("Section", |s| s.name.as_str())
                                .to_string();
                            self.capture_mut().push_midi_log(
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
                            if let Some(lane) = self.doc().project().lanes.get(pad_idx) {
                                let lane_id = lane.id;
                                let lane_name = lane.name.clone();
                                let switch = ObjectVerb::Switch.on(EntityRef::Lane(lane_id));
                                let mut out = self.run_object_command(switch)?;
                                let muted = self.effective_lane_muted(lane_id);
                                let state = if muted { "MUTED" } else { "ACTIVE" };
                                self.capture_mut().push_midi_log(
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
                let rack = self
                    .jam_rack()
                    .context("MIDI note: select a lane or Voice Rack to play")?;
                let velocity = cadence_core::domain::Velocity::from_midi_u7(velocity);
                let attack = RackNoteOn {
                    rack_id: rack,
                    midi: note,
                    velocity: velocity.as_f32(),
                    sustain: true,
                    lane_id: self
                        .selected_lane()
                        .filter(|&id| self.lane(id).is_some_and(|l| l.rack == rack)),
                };
                let mut out = self.capture_mut().press_midi_note(channel, attack);
                let mut action = format!("Play {}", note_name(note));
                if self.midi().recording() {
                    match self.record_midi_note(note, velocity) {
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
                self.capture_mut().push_midi_log(src_text, val_text, action);
                out
            }
            MidiMessage::NoteOff { .. } => return Ok(Outcome::default()),
            MidiMessage::ProgramChange { program, .. } => {
                let out = self.trigger_section_jump(usize::from(program))?;
                self.capture_mut().push_midi_log(
                    src_text,
                    val_text,
                    format!("Section {}", program + 1),
                );
                out
            }
            MidiMessage::Control { .. } | MidiMessage::PitchBend { .. } => {
                self.capture_mut()
                    .push_midi_log(src_text, val_text, "unmapped".into());
                Outcome::default()
            }
            MidiMessage::Mmc { .. } => Outcome::default(),
        };
        self.sync_midi_feedback(&mut out);
        Ok(out)
    }
}
