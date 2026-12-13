use crate::*;
pub(crate) mod capture_session;
pub(crate) mod devices;
pub(crate) mod midi;
pub(crate) mod preferences;

/// Device configuration and the active capture state must agree at handoff.
pub(super) struct Hardware {
    preferences: preferences::Preferences,
    capture: CaptureSession,
}

impl Hardware {
    pub(super) fn new(preferences: preferences::Preferences) -> Self {
        Self {
            preferences,
            capture: CaptureSession::default(),
        }
    }

    pub(super) fn select_devices_tab(&mut self, tab: DevicesTab) {
        self.capture.select_devices_tab(tab);
    }

    pub(super) fn audio_panic(&mut self) -> Option<RecordingHostCommand> {
        self.capture.audio_panic()
    }

    pub(super) fn restart_audio(&mut self) -> Result<()> {
        self.capture.recording().require_inactive()?;
        self.capture.restart_audio();
        Ok(())
    }

    pub(super) fn arm(&mut self, request: RecordingRequest) -> Result<RecordingHostCommand> {
        self.capture.begin_recording(request)
    }

    pub(super) fn stop_capture(&mut self) -> Option<RecordingHostCommand> {
        self.capture.stop_recording()
    }

    pub(super) fn stop_synced_capture(&mut self) -> Option<RecordingHostCommand> {
        self.capture.stop_synced_recording()
    }

    pub(super) fn cancel_capture(&mut self) -> Option<RecordingHostCommand> {
        self.capture.cancel_recording()
    }

    pub(super) fn config(&self) -> &cadence_core::config::UserConfig {
        self.preferences.get()
    }
}

impl App {
    /// Sync live `RecordingState` with [`cadence_core::runtime::AudioSnapshot::input`] each frame.
    pub fn observe_audio_recording(&mut self, snapshot: &cadence_core::runtime::AudioSnapshot) {
        if let Some(message) = self.hardware.capture.observe_input(snapshot.input) {
            self.set_status(message);
        }
    }

    pub(crate) fn capture(&self) -> &CaptureSession {
        &self.hardware.capture
    }

    pub(crate) fn preferences(&self) -> &preferences::Preferences {
        &self.hardware.preferences
    }

    pub fn config(&self) -> &cadence_core::config::UserConfig {
        self.hardware.preferences.get()
    }

    pub fn devices(&self) -> &AudioDevicesState {
        self.hardware.capture.devices()
    }

    pub fn recording(&self) -> &RecordingState {
        self.hardware.capture.recording()
    }

    pub fn midi(&self) -> &MidiState {
        self.hardware.capture.midi()
    }

    /// Publish the actual connection, including a failed or closed input.
    #[must_use = "release the previous input's sounding notes on the audio engine"]
    pub fn replace_midi_input(&mut self, port: MidiPort) -> Vec<RackNoteOff> {
        self.finish_gesture();
        self.hardware.capture.replace_midi_input(port)
    }

    pub fn set_midi_out_port(&mut self, port: MidiPort) {
        self.hardware.capture.connect_midi_output(port);
    }

    /// Update the recent-project list through the host's path and preferences policy.
    /// The in-memory change remains available for a manual save after an I/O error.
    pub fn record_recent_project(&mut self, path: &Path) -> Result<()> {
        let canonical = self
            .io
            .canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf());
        self.hardware.preferences.record_recent(canonical);
        self.hardware
            .preferences
            .persist_if_enabled(self.io.as_ref())
            .context("Could not save recent project to config")
    }

    /// Once a project operation has succeeded, a preferences failure is a
    /// warning, not a failure of the project operation itself.
    pub(crate) fn note_project_success(&mut self, path: &Path) {
        if let Err(error) = self.record_recent_project(path) {
            self.prepend_status_warning(format!("{error:#}"));
        }
    }

    pub(crate) fn install_midi_profile(
        &mut self,
        profile: cadence_core::midi_map::MidiProfile,
        path: &Path,
        mut message: String,
    ) -> String {
        self.activate_midi_profile(Some(profile));
        self.hardware.preferences.profile_path(path);
        if let Err(error) = self
            .hardware
            .preferences
            .persist_if_enabled(self.io.as_ref())
        {
            message.push_str(&format!(" · settings not saved: {error:#}"));
        }
        message
    }

    /// Activate a loaded profile and retain pending settings on a configuration write error.
    pub(crate) fn load_midi_profile_from_path(&mut self, path: &Path) -> Result<Outcome> {
        let profile = self.io.as_ref().load_midi_profile(path)?;
        let message = format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            profile.name,
            profile.mappings.len()
        );
        let status = self.install_midi_profile(profile, path, message);
        self.set_status(status);
        Ok(Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        })
    }

    /// An unassigned keyboard note previews the default sound. Only a real
    /// rack takes ownership of a held key.
    pub(crate) fn play_jam_key(
        &mut self,
        key: char,
        midi: u8,
        velocity: f32,
        sustain: bool,
    ) -> Result<Outcome> {
        let Some(attack) = self.jam_attack(midi, velocity, sustain)? else {
            return self.apply(AuditionRequest::JamNote { midi, velocity });
        };
        self.rack_samples_ready(attack.rack_id)?;
        Ok(self.hardware.capture.press_jam_key(key, attack))
    }

    pub(crate) fn release_note_key(&mut self, key: KeyCode) -> Outcome {
        match key {
            KeyCode::Char(key) => self.hardware.capture.release_jam_key(key),
            _ => Outcome::default(),
        }
    }

    pub fn release_held(&mut self) -> Outcome {
        self.hardware.capture.release_jam_notes()
    }

    /// An addressed row must still exist when the input arrives. An edge
    /// navigation command resolves against the currently visible tab.
    pub(crate) fn select_device_row(&mut self, target: devices::Row) -> Option<DevicesTab> {
        let tab = self.devices().tab;
        match tab {
            DevicesTab::Audio => {
                let index = target.index(AudioDeckRow::ALL.len() - 1)?;
                self.hardware.capture.select_audio_row(index);
            }
            DevicesTab::Midi => {
                let mappings = self.effective_midi_mappings().len();
                let index = target.index(midi::MidiDeckRow::last_index(mappings))?;
                self.hardware.capture.select_midi_row(index, mappings);
            }
        }
        Some(tab)
    }

    pub(crate) fn visit_device_row(&mut self, row: usize, activate: bool) -> Result<Outcome> {
        match self.select_device_row(devices::Row::At(row)) {
            Some(DevicesTab::Audio) if activate => self.activate_audio_deck_row(),
            Some(DevicesTab::Midi) if activate => self.activate_midi_deck_row(),
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn scroll_device_rows(&mut self, delta: isize) {
        match self.devices().tab {
            DevicesTab::Audio => self.hardware.capture.scroll_audio_rows(delta),
            DevicesTab::Midi => {
                let mappings = self.effective_midi_mappings().len();
                self.hardware.capture.scroll_midi_rows(delta, mappings);
            }
        }
    }

    /// Currently held MIDI notes across keyboard Jam + hardware MIDI (for Jam keyboard HUD).
    pub fn held_midi_notes(&self) -> Vec<u8> {
        self.hardware.capture.held_pitches()
    }
    pub(crate) fn release_all_notes(&mut self) -> Outcome {
        self.hardware.capture.release_all_notes()
    }
}
