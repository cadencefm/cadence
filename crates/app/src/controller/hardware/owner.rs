use super::*;
use cadence_core::midi_map::{MidiFeedback, MidiProfile};
use cadence_core::runtime::{default_auto_buffer_frames, MidiPortScan};
use devices::{format_buffer_latency, format_sample_rate, DeviceChoice, DeviceUpdate};
use preferences::OutputEdit;

pub(in crate::controller) enum DeviceResolution {
    Applied(Box<DeviceUpdate>),
    Review(Arc<MappingReview>),
}

/// A decision about the exact set of user bindings offered to the musician.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MappingReview {
    generation: crate::generation::Generation,
    mappings: usize,
    custom: Option<String>,
    change: MappingChange,
}

#[derive(Clone, Debug, PartialEq)]
enum MappingChange {
    Clear,
    Switch(MidiProfile),
}

impl MappingReview {
    pub(crate) fn label(&self) -> &'static str {
        match self.change {
            MappingChange::Clear => "Clear All",
            MappingChange::Switch(_) => "Switch",
        }
    }

    pub(crate) fn prompt(&self) -> (&'static str, String) {
        let count = self.mappings;
        let plural = if count == 1 { "" } else { "s" };
        let bindings = format!("{count} user MIDI mapping{plural}");
        match &self.change {
            MappingChange::Clear => (
                "CLEAR USER MIDI MAPPINGS",
                format!("Clear {bindings}? Built-in profile bindings remain."),
            ),
            MappingChange::Switch(profile) => {
                let mut detail = format!("Switch profile to {}?", profile.name);
                if let Some(custom) = &self.custom {
                    detail.push_str(&format!(" Unloads custom profile '{custom}'."));
                }
                if count > 0 {
                    detail.push_str(&format!(" Clears {bindings}."));
                }
                ("SWITCH MIDI PROFILE", detail)
            }
        }
    }
}

/// Device configuration and the active capture state must agree at handoff.
pub(crate) struct Hardware {
    preferences: preferences::Preferences,
    capture: CaptureSession,
}

impl Hardware {
    pub(in crate::controller) fn new(preferences: preferences::Preferences) -> Self {
        Self {
            preferences,
            capture: CaptureSession::default(),
        }
    }

    pub(crate) fn capture(&self) -> &CaptureSession {
        &self.capture
    }

    pub(crate) fn preferences(&self) -> &preferences::Preferences {
        &self.preferences
    }

    pub(in crate::controller) fn accept_preferences(
        &mut self,
        io: &dyn HostIo,
        next: preferences::Preferences,
    ) -> Option<preferences::PresetRootsChanged> {
        let changed = self.preferences.replace(next);
        let profile = self
            .config()
            .midi_profile_path
            .as_deref()
            .and_then(|path| io.load_midi_profile(path).ok());
        self.activate_midi_profile(profile);
        changed
    }

    pub(in crate::controller) fn check_config(
        &self,
        next: &cadence_core::config::UserConfig,
    ) -> Result<()> {
        self.preferences
            .check_replacement(next, self.capture.recording())
    }

    pub(in crate::controller) fn reset_preferences(&self) -> preferences::Preferences {
        self.preferences.defaults_for_reset()
    }

    pub(in crate::controller) fn persist_automatically(&mut self, enabled: bool) {
        self.preferences.automatic(enabled);
    }

    pub(in crate::controller) fn remember_window(
        &mut self,
        io: &dyn HostIo,
        width: u32,
        height: u32,
        maximized: bool,
        fullscreen: bool,
    ) -> Result<()> {
        if self
            .preferences
            .remember_window(width, height, maximized, fullscreen)
        {
            self.preferences.persist_if_enabled(io)?;
        }
        Ok(())
    }

    pub(in crate::controller) fn adjust_preference(
        &mut self,
        io: &dyn HostIo,
        change: preferences::Change,
        monitor: bool,
    ) -> Result<preferences::Effect> {
        self.preferences.change(io, change, monitor)
    }

    pub(in crate::controller) fn remember_monitor(&mut self, visible: bool) {
        self.preferences.show_output(visible)
    }
    pub(in crate::controller) fn remember_take_arming(&mut self, armed: bool) {
        self.preferences.record_takes(armed)
    }

    pub(in crate::controller) fn show_device_tab(&mut self, tab: DevicesTab) -> String {
        self.capture.select_devices_tab(tab);
        format!("Devices · {}", tab.label())
    }

    pub(crate) fn config(&self) -> &cadence_core::config::UserConfig {
        self.preferences.get()
    }

    /// Capture records every device transition. A recording interruption
    /// takes precedence when two alerts share the same snapshot.
    pub(in crate::controller) fn observe_audio(
        &mut self,
        health: &cadence_core::runtime::AudioHealth,
        input: cadence_core::runtime::AudioInputTelemetry,
    ) -> Option<String> {
        let alert = self.capture.observe_health(health);
        self.capture
            .observe_input(input)
            .or_else(|| alert.map(str::to_owned))
    }

    pub(in crate::controller) fn observe_inventory(
        &mut self,
        inventory: cadence_core::runtime::AudioInventory,
    ) {
        self.capture.update_inventory(inventory)
    }
    pub(in crate::controller) fn report_output_failure(&mut self, error: Option<String>) {
        self.capture.report_midi_out_error(error)
    }

    pub(in crate::controller) fn recording_input(&mut self) -> RecordingInput<'_> {
        RecordingInput::bind(&mut self.capture)
    }

    pub(in crate::controller) fn reserve_capture(&mut self) -> Result<capture_session::Arm<'_>> {
        ensure!(
            self.config().audio_input_device.is_some(),
            "{}",
            recording::INPUT_REQUIRED
        );
        self.capture.reserve_recording()
    }

    pub(in crate::controller) fn finish_recording(
        &mut self,
        cancel: bool,
    ) -> (Outcome, &'static str) {
        let command = if cancel {
            self.capture.cancel_recording()
        } else {
            self.capture.stop_recording()
        };
        let message = if cancel && command.is_some() {
            "Audio recording cancelled"
        } else if cancel {
            "No audio recording to cancel"
        } else if self.capture.recording().is_active() {
            "Finalizing audio recording…"
        } else {
            "No audio recording is active"
        };
        (
            Outcome {
                recording_command: command,
                ..Outcome::default()
            },
            message,
        )
    }

    pub(in crate::controller) fn transport_stopped(&mut self, out: &mut Outcome) {
        if let Some(command) = self.capture.stop_synced_recording() {
            out.recording_command = Some(command);
        }
    }

    pub(in crate::controller) fn audio_panic(&mut self) -> Option<RecordingHostCommand> {
        self.capture.audio_panic()
    }

    fn activate_midi_profile(&mut self, profile: Option<MidiProfile>) {
        self.capture.activate_midi_profile(profile);
        self.capture
            .constrain_midi_rows(self.effective_midi_mappings().len());
    }

    /// Update the recent-project list through the host's path and preferences policy.
    /// The in-memory change remains available for a manual save after an I/O error.
    pub(in crate::controller) fn record_recent_project(
        &mut self,
        io: &dyn HostIo,
        path: &Path,
    ) -> Result<()> {
        let canonical = io.canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.preferences.record_recent(canonical);
        self.preferences
            .persist_if_enabled(io)
            .context("Could not save recent project to config")
    }

    pub(in crate::controller) fn install_midi_profile(
        &mut self,
        io: &dyn HostIo,
        profile: cadence_core::midi_map::MidiProfile,
        path: &Path,
        mut message: String,
    ) -> String {
        self.activate_midi_profile(Some(profile));
        self.preferences.profile_path(path);
        if let Err(error) = self.preferences.persist_if_enabled(io) {
            message.push_str(&format!(" · settings not saved: {error:#}"));
        }
        message
    }

    pub(in crate::controller) fn update_lights(
        &mut self,
        lights: midi::Feedback,
        out: &mut Vec<MidiFeedback>,
    ) {
        lights.emit(&mut self.capture, out)
    }
    pub(in crate::controller) fn finish_learning(
        &mut self,
    ) -> Option<cadence_core::midi_map::MidiTarget> {
        self.capture.take_midi_learn()
    }
    pub(in crate::controller) fn unlearn(
        &mut self,
        io: &dyn HostIo,
        target: cadence_core::midi_map::MidiTarget,
    ) -> DeviceUpdate {
        let mut out = Outcome::default();
        if self.preferences.unlearn(target) {
            self.mappings_changed();
            out.midi_feedback.push(MidiFeedback::Display {
                line1: "MIDI Unlearned".into(),
                line2: target.default_label(),
                value_bar: None,
            });
            self.persist_device(
                io,
                format!("Unlearned MIDI mapping for {}", target.default_label()),
                out,
                false,
            )
        } else {
            DeviceUpdate {
                message: format!("No user MIDI mapping on {}", target.default_label()),
                outcome: out,
                refresh_feedback: false,
            }
        }
    }
    pub(in crate::controller) fn reset_midi_pickup(&mut self) {
        self.capture.reset_midi_pickup();
    }

    pub(in crate::controller) fn receive_midi(
        &mut self,
        io: &dyn HostIo,
        event: cadence_core::runtime::MidiInputEvent,
    ) -> Result<midi::Incoming> {
        use cadence_core::runtime::{MidiInputEvent, MidiMessage};
        use midi::Incoming;
        let message = match event {
            MidiInputEvent::Lost(count) => {
                return Ok(Incoming::Lost(Outcome::releasing(
                    self.capture.lost_midi_events(count),
                )))
            }
            MidiInputEvent::Message(m) => m,
        };
        let (source, value) = midi::describe(message);
        if let Some((target, learned)) = self.capture.observe_midi_message(message, &source, &value)
        {
            let label =
                self.preferences
                    .learn(learned, midi::learning_mode(learned, target), target)?;
            self.mappings_changed();
            self.capture.push_midi_log(
                learned.short_badge(),
                "LEARN".into(),
                format!("Bound → {label}"),
            );
            let status = format!("Learned {} → {label}", learned.display_label());
            let feedback = MidiFeedback::Display {
                line1: format!("Bound {}", learned.short_badge()),
                line2: label,
                value_bar: None,
            };
            let out = Outcome {
                midi_feedback: vec![feedback],
                ..Outcome::default()
            };
            return Ok(Incoming::Learned(
                self.persist_device(io, status, out, false),
            ));
        }
        if let MidiMessage::NoteOff { channel, note } = message {
            if let Some(out) = self.capture.release_midi_note(channel, note) {
                return Ok(Incoming::Released(out));
            }
        }
        Ok(Incoming::Message {
            source,
            value,
            message,
        })
    }

    pub(in crate::controller) fn press_note(&mut self, channel: u8, attack: RackNoteOn) -> Outcome {
        self.capture.press_midi_note(channel, attack)
    }

    pub(in crate::controller) fn log_message(
        &mut self,
        source: String,
        value: String,
        label: String,
    ) {
        self.capture.push_midi_log(source, value, label);
    }

    pub(in crate::controller) fn turn(
        &mut self,
        mapping: &cadence_core::midi_map::MidiMapping,
        raw: u8,
        params: Parameters<'_>,
        address: ParamRef,
    ) -> midi::Turn {
        let name = match address {
            ParamRef::Macro { index } => Some((
                index,
                params.project().macro_control(index).map_or_else(
                    || cadence_core::macros::MacroControl::default_name(index),
                    |m| m.name.clone(),
                ),
            )),
            _ => None,
        };
        let current = match address {
            ParamRef::Macro { index } => params.macro_position(index),
            _ => params.hand_position(address).unwrap_or(0.5),
        };
        let pickup = self.config().midi_pickup;
        midi::Turn::decode(
            &mut self.capture,
            pickup,
            mapping,
            raw,
            current,
            name.as_ref().map(|(index, label)| (*index, label.as_str())),
        )
    }

    pub(in crate::controller) fn tap(&mut self) -> Option<f64> {
        midi::tapped_tempo(self.capture.tap_tempo(std::time::Instant::now()))
    }

    pub(in crate::controller) fn step_device_row(&mut self, delta: isize) {
        match self.capture.devices().tab {
            DevicesTab::Audio => {
                self.capture.step_audio_row(delta);
            }
            DevicesTab::Midi => {
                let index = self.capture.midi().cursor().saturating_add_signed(delta);
                self.capture
                    .select_midi_row(index, self.effective_midi_mappings().len());
            }
        }
    }

    pub(in crate::controller) fn toggle_midi_record(&mut self, playing: bool) -> DeviceUpdate {
        let recording = self.capture.toggle_midi_record();
        let message = if recording {
            if playing {
                "● REC · NOTE+CC ON · play notes or move MIDI CCs to record automation".into()
            } else {
                "● MIDI STEP REC ON · play notes for step entry · start playback to record automation".into()
            }
        } else {
            self.capture().midi().input_warning().map_or_else(
                || "MIDI Record off".into(),
                |warning| format!("MIDI Record off · {warning}"),
            )
        };
        let mut out = Outcome::default();
        out.midi_feedback.push(MidiFeedback::Display {
            line1: if recording {
                "REC NOTE+CC ON"
            } else {
                "MIDI REC OFF"
            }
            .into(),
            line2: if playing {
                "Live Notes + CC"
            } else {
                "Step Entry"
            }
            .into(),
            value_bar: None,
        });
        DeviceUpdate {
            outcome: out,
            message,
            refresh_feedback: false,
        }
    }

    pub(in crate::controller) fn finish_midi_step(
        &mut self,
        step: Option<capture_session::MidiRecordingStep>,
    ) {
        self.capture.record_midi_step(step);
    }

    pub(in crate::controller) fn accept_midi_control(
        &mut self,
        now: std::time::Instant,
        recorded: Option<String>,
    ) {
        self.capture.accept_midi_gesture(now, recorded)
    }
    pub(in crate::controller) fn end_midi_gesture(&mut self) {
        self.capture.end_midi_gesture();
    }
    pub(in crate::controller) fn play_jam_key(&mut self, key: char, attack: RackNoteOn) -> Outcome {
        self.capture.press_jam_key(key, attack)
    }

    pub(in crate::controller) fn release_note_key(&mut self, key: KeyCode) -> Outcome {
        match key {
            KeyCode::Char(key) => self.capture.release_jam_key(key),
            _ => Outcome::default(),
        }
    }

    pub(in crate::controller) fn release_held(&mut self) -> Outcome {
        self.capture.release_jam_notes()
    }

    pub(in crate::controller) fn release_all_notes(&mut self) -> Outcome {
        self.capture.release_all_notes()
    }
    pub(in crate::controller) fn restart_audio(&mut self) -> Result<()> {
        self.capture.recording().require_inactive()?;
        self.capture.restart_audio();
        Ok(())
    }
    /// Publish the actual connection, including a failed or closed input.
    #[must_use = "release the previous input's sounding notes on the audio engine"]
    pub(in crate::controller) fn replace_midi_input(&mut self, port: MidiPort) -> Vec<RackNoteOff> {
        self.capture.replace_midi_input(port)
    }

    pub(in crate::controller) fn set_midi_out_port(&mut self, port: MidiPort) {
        self.capture.connect_midi_output(port);
    }

    /// An addressed row must still exist when the input arrives. An edge
    /// navigation command resolves against the currently visible tab.
    pub(crate) fn select_device_row(&mut self, target: devices::Row) -> Option<DevicesTab> {
        let tab = self.capture().devices().tab;
        match tab {
            DevicesTab::Audio => {
                let index = target.index(AudioDeckRow::ALL.len() - 1)?;
                self.capture.select_audio_row(index);
            }
            DevicesTab::Midi => {
                let mappings = self.effective_midi_mappings().len();
                let index = target.index(midi::MidiDeckRow::last_index(mappings))?;
                self.capture.select_midi_row(index, mappings);
            }
        }
        Some(tab)
    }

    pub(crate) fn scroll_device_rows(&mut self, delta: isize) {
        match self.capture().devices().tab {
            DevicesTab::Audio => self.capture.scroll_audio_rows(delta),
            DevicesTab::Midi => {
                let mappings = self.effective_midi_mappings().len();
                self.capture.scroll_midi_rows(delta, mappings);
            }
        }
    }

    /// Update the discovered OS MIDI input/output port lists from the host bridge.
    #[must_use = "apply the connection changes on the host"]
    pub fn observe_midi_ports(
        &mut self,
        inputs: impl Into<MidiPortScan>,
        outputs: impl Into<MidiPortScan>,
    ) -> MidiConnectRequest {
        self.capture
            .discover_midi_ports(inputs.into(), outputs.into())
    }

    fn mappings_changed(&mut self) {
        self.capture.reset_midi_pickup();
        self.capture
            .constrain_midi_rows(self.effective_midi_mappings().len());
    }

    fn persist_device(
        &mut self,
        io: &dyn HostIo,
        mut message: String,
        outcome: Outcome,
        refresh_feedback: bool,
    ) -> DeviceUpdate {
        if let Err(err) = self.preferences.persist_if_enabled(io) {
            message.push_str(&format!(" · settings not saved: {err:#}"));
        }
        DeviceUpdate {
            message,
            outcome,
            refresh_feedback,
        }
    }

    fn request_mappings(&mut self, io: &dyn HostIo, change: MappingChange) -> DeviceResolution {
        let mappings = self.config().midi_mappings.len();
        let custom = self.capture.midi().custom_profile();
        if mappings == 0 {
            match &change {
                MappingChange::Clear => {
                    return DeviceResolution::Applied(Box::new(DeviceUpdate {
                        message: "No user MIDI mappings to clear".into(),
                        outcome: Outcome::default(),
                        refresh_feedback: false,
                    }))
                }
                MappingChange::Switch(_) if custom.is_none() => {
                    return DeviceResolution::Applied(Box::new(self.apply_mappings(io, &change)))
                }
                MappingChange::Switch(_) => {}
            }
        }
        DeviceResolution::Review(Arc::new(MappingReview {
            generation: self.preferences.midi_generation(),
            mappings,
            custom: custom.map(|profile| profile.name.clone()),
            change,
        }))
    }

    pub(in crate::controller) fn approve_mappings(
        &mut self,
        io: &dyn HostIo,
        approval: crate::confirmation::ApprovedReplacement<MappingReview>,
    ) -> Result<DeviceUpdate> {
        let plan = approval.plan();
        ensure!(
            plan.generation == self.preferences.midi_generation(),
            "MIDI mappings changed. Review them again."
        );
        Ok(self.apply_mappings(io, &plan.change))
    }

    fn apply_mappings(&mut self, io: &dyn HostIo, change: &MappingChange) -> DeviceUpdate {
        let message = match change {
            MappingChange::Clear => {
                let count = self.preferences.clear_mappings();
                self.mappings_changed();
                format!(
                    "Cleared {count} user MIDI mapping{}",
                    if count == 1 { "" } else { "s" }
                )
            }
            MappingChange::Switch(profile) => {
                self.preferences.builtin_profile(profile);
                self.activate_midi_profile(None);
                format!(
                    "MIDI Profile → {} ({} bindings · feedback: {})",
                    profile.name,
                    profile.mappings.len(),
                    profile.feedback.label()
                )
            }
        };
        self.persist_device(io, message, Outcome::default(), true)
    }

    pub(in crate::controller) fn choose_device(
        &mut self,
        io: &dyn HostIo,
        choice: DeviceChoice,
    ) -> Result<DeviceResolution> {
        use devices::MappingEdit;
        use DeviceResolution::Applied;
        let mut out = Outcome::default();
        let mut refresh = false;
        let input = matches!(choice, DeviceChoice::MidiIn(_));
        let message = match choice {
            DeviceChoice::Input(edits) => {
                let Some(update) = self
                    .preferences
                    .configure_input(edits, self.capture.recording())?
                else {
                    return Ok(Applied(Box::new(DeviceUpdate {
                        message: String::new(),
                        outcome: out,
                        refresh_feedback: false,
                    })));
                };
                if update.device_changed {
                    self.capture.input_changed()
                }
                out.audio_input_reconfigure = update.reconfigure;
                update.message
            }
            DeviceChoice::Output(edit) => {
                self.preferences
                    .configure_output(&edit, self.capture.recording())?;
                out.audio_reconfigure = Some(self.config().audio_stream_request());
                match edit {
                    OutputEdit::Device(next) => {
                        self.capture.output_changed();
                        match next {
                            Some(name) => format!("Audio Output → {name}"),
                            None => "Audio Output → System Default".into(),
                        }
                    }
                    OutputEdit::SampleRate(Some(rate)) => {
                        format!("Audio Sample Rate → {}", format_sample_rate(rate))
                    }
                    OutputEdit::SampleRate(None) => "Audio Sample Rate → Auto (Device)".into(),
                    OutputEdit::BufferSize(next) => {
                        let sr = self.effective_audio_sample_rate(0);
                        match next {
                            Some(frames) => {
                                format!("Audio Buffer Size → {}", format_buffer_latency(frames, sr))
                            }
                            None => format!(
                                "Audio Buffer Size → Auto ({})",
                                format_buffer_latency(default_auto_buffer_frames(sr), sr)
                            ),
                        }
                    }
                }
            }
            DeviceChoice::MidiIn(port) | DeviceChoice::MidiOut(port) => {
                let role = if input { "input" } else { "output" };
                let message = match &port {
                    Some(name) => format!("Connecting MIDI {role} → {name}"),
                    None => format!("Disconnecting MIDI {role}"),
                };
                if input {
                    self.preferences.midi_input(port.clone());
                    out.midi_connect.input = Some(port.into());
                } else {
                    self.preferences.midi_output(port.clone());
                    out.midi_connect.output = Some(port.into());
                }
                message
            }
            DeviceChoice::PadMode(mode) => {
                self.preferences.pad_mode(mode);
                out.midi_feedback.push(MidiFeedback::Display {
                    line1: "Pad Mode".into(),
                    line2: mode.label().into(),
                    value_bar: None,
                });
                refresh = true;
                format!("MIDI Pads → {}", mode.label())
            }
            DeviceChoice::Pickup(enabled) => {
                self.preferences.pickup(enabled);
                self.capture.reset_midi_pickup();
                format!("MIDI Soft Pickup → {}", if enabled { "On" } else { "Off" })
            }
            DeviceChoice::ClearMappings => {
                return Ok(self.request_mappings(io, MappingChange::Clear))
            }
            DeviceChoice::Profile(id) => {
                let profile = MidiProfile::by_id(&id);
                ensure!(
                    profile.id != "generic" || id.trim().eq_ignore_ascii_case("generic"),
                    "Unknown MIDI profile '{id}'"
                );
                return Ok(self.request_mappings(io, MappingChange::Switch(profile)));
            }
            DeviceChoice::Mapping(edit) => {
                let index = self
                    .capture
                    .midi()
                    .selected_mapping()
                    .context("Select a MIDI mapping")?;
                let (mapping, user) = self
                    .effective_midi_mappings()
                    .into_iter()
                    .nth(index)
                    .context("Mapping missing")?;
                let message = match edit {
                    MappingEdit::Invert => {
                        let inv = self.preferences.invert_mapping(mapping, user)?;
                        format!("Mapping invert → {}", if inv { "On" } else { "Off" })
                    }
                    MappingEdit::Remove if user => {
                        self.preferences.remove_mapping(mapping.id);
                        format!("Removed user mapping: {}", mapping.label)
                    }
                    MappingEdit::Reset if user => {
                        self.preferences.reset_mapping(mapping.id);
                        "Reset mapping mode → Abs (normal)".into()
                    }
                    _ => {
                        return Ok(Applied(Box::new(DeviceUpdate {
                            outcome: out,
                            message: "Built-in mapping · relearn the control or switch profiles"
                                .into(),
                            refresh_feedback: false,
                        })))
                    }
                };
                self.mappings_changed();
                refresh = true;
                message
            }
            DeviceChoice::RescanMidi => {
                out.midi_rescan = true;
                return Ok(Applied(Box::new(DeviceUpdate {
                    message: "Rescanning OS MIDI ports…".into(),
                    outcome: out,
                    refresh_feedback: false,
                })));
            }
            DeviceChoice::Learn(target, label) => {
                self.capture.arm_midi_learn(target);
                let message = format!("MIDI LEARN armed → {label} · move a control or play a note");
                out.midi_feedback.push(MidiFeedback::Display {
                    line1: "MIDI LEARN".into(),
                    line2: label,
                    value_bar: None,
                });
                return Ok(Applied(Box::new(DeviceUpdate {
                    message,
                    outcome: out,
                    refresh_feedback: false,
                })));
            }
        };
        Ok(Applied(Box::new(
            self.persist_device(io, message, out, refresh),
        )))
    }
}
