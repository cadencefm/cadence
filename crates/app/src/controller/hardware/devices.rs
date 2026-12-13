//! Unified Devices Deck (`G` Go Pie / `Ctrl+D` — `Audio | MIDI` tabs), hardware audio interface
//! configuration, recovery actions, edge-triggered audio health alerts, and audio panic/restart.
use crate::preferences::{InputEdit, OutputEdit};
use crate::*;
use cadence_core::runtime::{
    default_auto_buffer_frames, AudioDeviceInfo, AudioHealth, AudioInputMode, AudioInventory,
    InputMonitorMode, STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};

cadence_core::define_choice_enum! {
    /// Active tab of the unified Devices Deck (`H`/`L` switches `Audio ↔ MIDI`).
    #[derive(Default)]
    pub enum DevicesTab [array] {
        Audio => ("audio", "Audio", ["interface", "engine"]),
        #[default]
        Midi => ("midi", "MIDI", ["controller", "cc"]),
    }
}

pub(crate) enum Row {
    At(usize),
    First,
    Last,
}

impl Row {
    pub(super) fn index(self, last: usize) -> Option<usize> {
        match self {
            Self::At(index) => (index <= last).then_some(index),
            Self::First => Some(0),
            Self::Last => Some(last),
        }
    }
}

/// Typed vertical rows on the `Devices · Audio` tab (zero raw `usize` row indices).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioDeckRow {
    Output,
    SampleRate,
    BufferSize,
    Input,
    InputMode,
    InputMonitor,
    LatencyTrim,
    AudioPanic,
    RestartAudio,
    RescanDevices,
}

impl AudioDeckRow {
    pub const ALL: [Self; 10] = [
        Self::Output,
        Self::SampleRate,
        Self::BufferSize,
        Self::Input,
        Self::InputMode,
        Self::InputMonitor,
        Self::LatencyTrim,
        Self::AudioPanic,
        Self::RestartAudio,
        Self::RescanDevices,
    ];

    pub const GROUPS: [&'static str; 10] = [
        "AUDIO INTERFACE",
        "AUDIO INTERFACE",
        "AUDIO INTERFACE",
        "AUDIO INPUT & RECORDING",
        "AUDIO INPUT & RECORDING",
        "AUDIO INPUT & RECORDING",
        "AUDIO INPUT & RECORDING",
        "ENGINE & RECOVERY",
        "ENGINE & RECOVERY",
        "ENGINE & RECOVERY",
    ];

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    pub fn group(self) -> &'static str {
        match self {
            Self::Output | Self::SampleRate | Self::BufferSize => "AUDIO INTERFACE",
            Self::Input | Self::InputMode | Self::InputMonitor | Self::LatencyTrim => {
                "AUDIO INPUT & RECORDING"
            }
            Self::AudioPanic | Self::RestartAudio | Self::RescanDevices => "ENGINE & RECOVERY",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Output => "Output",
            Self::SampleRate => "Sample Rate",
            Self::BufferSize => "Buffer Size",
            Self::Input => "Input",
            Self::InputMode => "Input Mode",
            Self::InputMonitor => "Input Monitor",
            Self::LatencyTrim => "Latency Trim",
            Self::AudioPanic => "Audio Panic",
            Self::RestartAudio => "Restart Audio",
            Self::RescanDevices => "Rescan Devices",
        }
    }

    pub fn is_action(self) -> bool {
        matches!(
            self,
            Self::AudioPanic | Self::RestartAudio | Self::RescanDevices
        )
    }
}

/// Pure session state for the unified `Devices` deck (`Audio | MIDI` tabs),
/// live OS audio inventory, MIDI output error diagnostics, and edge-triggered alert latches.
#[derive(Clone, Debug, Default)]
pub struct AudioDevicesState {
    pub tab: DevicesTab,
    pub inventory: AudioInventory,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub midi_out_error: Option<String>,
    pub(crate) last_overloaded: bool,
    pub(crate) last_failed: bool,
}

/// Format an audio sample rate in Hz cleanly (e.g. `44100` -> `"44.1 kHz"`, `48000` -> `"48 kHz"`).
pub fn format_sample_rate(sample_rate: u32) -> String {
    if sample_rate == 0 {
        return "—".into();
    }
    format!("{} kHz", f64::from(sample_rate) / 1_000.0)
}

/// Format a callback buffer size with exact one-way latency in milliseconds (e.g. `"512 fr · 10.7 ms"`).
pub fn format_buffer_latency(frames: u32, sample_rate: u32) -> String {
    if frames == 0 {
        return "—".into();
    }
    if sample_rate == 0 {
        return format!("{frames} fr");
    }
    let ms = frames as f32 * 1000.0 / sample_rate as f32;
    format!("{frames} fr · {ms:.1} ms")
}

/// Canonical label for the automatic buffer size option (`None` in `UserConfig`).
pub(crate) const fn auto_buffer_label() -> &'static str {
    "Auto (SR-scaled)"
}

impl App {
    /// Update the discovered OS audio hardware inventory and active stream metadata from the host.
    pub fn set_audio_inventory(&mut self, inv: AudioInventory) {
        self.hardware.capture.update_inventory(inv);
    }

    /// Update or clear the active MIDI output error diagnostic surfaced on the `Devices · MIDI` tab.
    pub fn set_midi_out_error(&mut self, err: Option<String>) {
        self.hardware.capture.report_midi_out_error(err);
    }

    /// Returns true if `health` has an unobserved overload/failure state transition.
    pub fn audio_health_alert_changed(&self, health: &AudioHealth) -> bool {
        self.hardware.capture.health_changed(health)
    }

    /// Report a transition once, leaving later user feedback intact.
    pub fn observe_audio_health(&mut self, health: &AudioHealth) {
        if let Some(alert) = self.hardware.capture.observe_health(health) {
            self.set_status(alert);
        }
    }

    /// Resolve the active output [`AudioDeviceInfo`] matching user selection, active OS device, or default.
    pub(crate) fn active_output_device_info(&self) -> Option<&AudioDeviceInfo> {
        let outputs = &self.devices().inventory.outputs;
        if let Some(pref) = self.config().audio_output_device.as_deref() {
            if let Some(dev) = outputs.iter().find(|d| d.name == pref) {
                return Some(dev);
            }
        }
        if let Some(active) = self.devices().inventory.active_output.as_deref() {
            if let Some(dev) = outputs.iter().find(|d| d.name == active) {
                return Some(dev);
            }
        }
        outputs
            .iter()
            .find(|d| d.is_default)
            .or_else(|| outputs.first())
    }

    /// Effective sample rate in Hz used for computing buffer latency estimates in UI & pickers.
    pub(crate) fn effective_audio_sample_rate(&self, snapshot_sample_rate: u32) -> u32 {
        if let Some(sr) = self.config().audio_sample_rate.filter(|&r| r > 0) {
            return sr;
        }
        if snapshot_sample_rate > 0 {
            return snapshot_sample_rate;
        }
        if self.devices().inventory.active_sample_rate > 0 {
            return self.devices().inventory.active_sample_rate;
        }
        if let Some(dev) = self.active_output_device_info() {
            if dev.default_sample_rate > 0 {
                return dev.default_sample_rate;
            }
        }
        48_000
    }

    /// Sorted list of discrete sample rates offered on the `Sample Rate` row & picker.
    pub(crate) fn available_sample_rates(&self) -> Vec<u32> {
        let mut rates: Vec<u32> = self
            .active_output_device_info()
            .filter(|d| !d.supported_sample_rates.is_empty())
            .map(|d| d.supported_sample_rates.clone())
            .unwrap_or_else(|| STANDARD_SAMPLE_RATES.to_vec());
        if let Some(cur) = self.config().audio_sample_rate {
            if !rates.contains(&cur) {
                rates.push(cur);
            }
        }
        rates.sort_unstable();
        rates.dedup();
        rates
    }

    /// Sorted list of discrete buffer sizes offered on the `Buffer Size` row & picker,
    /// filtered to the active output device's `[min_buffer_frames, max_buffer_frames]` when known.
    pub(crate) fn available_buffer_sizes(&self) -> Vec<u32> {
        let (min_b, max_b) = self
            .active_output_device_info()
            .map_or((None, None), |d| (d.min_buffer_frames, d.max_buffer_frames));
        let mut sizes: Vec<u32> = STANDARD_BUFFER_SIZES
            .iter()
            .copied()
            .filter(|&sz| min_b.is_none_or(|lo| sz >= lo) && max_b.is_none_or(|hi| sz <= hi))
            .collect();
        if sizes.is_empty() {
            sizes = STANDARD_BUFFER_SIZES.to_vec();
        }
        if let Some(cur) = self.config().audio_buffer_size {
            if !sizes.contains(&cur) {
                sizes.push(cur);
            }
        }
        sizes.sort_unstable();
        sizes.dedup();
        sizes
    }

    pub(crate) fn select_devices_tab(&mut self, tab: DevicesTab) {
        self.hardware.capture.select_devices_tab(tab);
        self.set_control_cursor(0);
        self.set_status(format!("Devices · {}", tab.label()));
    }

    /// Open the unified Devices deck directly on `tab`.
    pub(crate) fn open_devices_deck(&mut self, tab: DevicesTab) {
        match self.go_to_deck(layout::Deck::song(layout::DeckKind::Midi)) {
            Ok(()) => self.hardware.capture.select_devices_tab(tab),
            Err(error) => self.set_status(error.to_string()),
        }
    }

    pub(crate) fn configure_audio_output(&mut self, edit: OutputEdit) -> Result<Outcome> {
        self.hardware
            .preferences
            .configure_output(&edit, self.hardware.capture.recording())?;
        self.maybe_persist_config();
        let message = match edit {
            OutputEdit::Device(next) => {
                self.hardware.capture.output_changed();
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
        };
        self.set_status(message);
        Ok(Outcome {
            audio_reconfigure: Some(self.config().audio_stream_request()),
            ..Outcome::default()
        })
    }

    pub(crate) fn configure_audio_input(
        &mut self,
        edits: impl IntoIterator<Item = InputEdit>,
    ) -> Result<Outcome> {
        let Some(update) = self
            .hardware
            .preferences
            .configure_input(edits, self.hardware.capture.recording())?
        else {
            return Ok(Outcome::default());
        };
        self.maybe_persist_config();
        if update.device_changed {
            self.hardware.capture.input_changed();
        }
        self.set_status(update.message);
        Ok(Outcome {
            audio_input_reconfigure: update.reconfigure,
            ..Outcome::default()
        })
    }

    /// Immediately silence all ringing voices & FX tails at the current step and clear overload latches.
    pub(crate) fn apply_audio_panic(&mut self) -> Result<Outcome> {
        let mut out = self.release_all_notes();
        if self.is_any_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }
        out.merge(self.stop_preview_audition_silent());
        let step = self.transport().step;
        self.pause_transport();
        if let Some(command) = self.hardware.capture.audio_panic() {
            out.recording_command = Some(command);
        }
        out.transport.push(TransportIntent::Reset { step });
        self.set_status("Audio Panic · silenced all voices & FX tails · overload latch cleared");
        Ok(out)
    }

    pub(crate) fn apply_restart_audio(&mut self) -> Result<Outcome> {
        self.recording().require_inactive()?;
        self.hardware.capture.restart_audio();
        self.set_status("Restarting audio engine stream…");
        Ok(Outcome {
            audio_restart: true,
            ..Outcome::default()
        })
    }

    pub(crate) fn apply_rescan_audio(&mut self) -> Result<Outcome> {
        self.set_status("Rescanning OS audio & MIDI devices…");
        Ok(Outcome {
            audio_rescan: true,
            midi_rescan: true,
            ..Outcome::default()
        })
    }

    /// Reset the focused `Devices · Audio` row to its default configuration.
    pub(crate) fn reset_audio_deck_row(&mut self) -> Result<Outcome> {
        match self.hardware.capture.selected_audio_row() {
            AudioDeckRow::Output => self.configure_audio_output(OutputEdit::Device(None)),
            AudioDeckRow::Input => self.configure_audio_input([InputEdit::Device(None)]),
            AudioDeckRow::InputMode => {
                self.configure_audio_input([InputEdit::Mode(AudioInputMode::Stereo)])
            }
            AudioDeckRow::InputMonitor => {
                self.configure_audio_input([InputEdit::Monitor(InputMonitorMode::Off)])
            }
            AudioDeckRow::LatencyTrim => self.configure_audio_input([InputEdit::Latency(0.0)]),
            AudioDeckRow::SampleRate => self.configure_audio_output(OutputEdit::SampleRate(None)),
            AudioDeckRow::BufferSize => self.configure_audio_output(OutputEdit::BufferSize(None)),
            AudioDeckRow::AudioPanic | AudioDeckRow::RestartAudio | AudioDeckRow::RescanDevices => {
                Ok(Outcome::default())
            }
        }
    }

    /// Primary `Enter` action on the focused `Devices · Audio` row.
    pub(crate) fn activate_audio_deck_row(&mut self) -> Result<Outcome> {
        match self.hardware.capture.selected_audio_row() {
            AudioDeckRow::Output => self.open_audio_output_picker(),
            AudioDeckRow::Input => self.open_audio_input_picker(),
            AudioDeckRow::InputMode => {
                let next = self.config().audio_input_mode.cycle(1);
                self.configure_audio_input([InputEdit::Mode(next)])
            }
            AudioDeckRow::InputMonitor => {
                let next = self.config().audio_input_monitor.cycle(1);
                self.configure_audio_input([InputEdit::Monitor(next)])
            }
            AudioDeckRow::LatencyTrim => self.begin_audio_latency_trim_value_input(),
            AudioDeckRow::SampleRate => self.open_audio_sample_rate_picker(),
            AudioDeckRow::BufferSize => self.open_audio_buffer_size_picker(),
            AudioDeckRow::AudioPanic => self.apply_audio_panic(),
            AudioDeckRow::RestartAudio => self.apply_restart_audio(),
            AudioDeckRow::RescanDevices => self.apply_rescan_audio(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::config::UserConfig;

    #[test]
    fn recording_protects_stream_settings_without_blocking_monitor_and_trim() {
        for mode in [RecordingMode::CountIn, RecordingMode::Free] {
            let io = Arc::new(MemoryHostIo::new("/studio"));
            let mut app =
                App::new_with_host_io(Project::demo(), "/studio/score.json".into(), io.clone())
                    .unwrap();
            app.apply_config(UserConfig {
                audio_input_device: Some("Mic".into()),
                audio_output_device: Some("Speakers".into()),
                ..app.config().clone()
            })
            .unwrap();
            let arm = app
                .apply(Action::StartAudioRecord {
                    mode: Some(mode),
                    target: Some(BounceTarget::NewSampler),
                    bars: None,
                    name: None,
                    place_in_arrange: Some(false),
                })
                .unwrap();
            let Some(RecordingHostCommand::Arm { request }) = arm.recording_command else {
                panic!("expected an arm request")
            };
            app.claim_recording_arm(&request).unwrap();
            let before = app.config().clone();
            let saved = io.saved_config();
            let change = |device, mode| Action::ConfigureAudioInput {
                device,
                mode,
                latency_ms: Some(4.0),
                monitor: Some(InputMonitorMode::On),
            };
            assert!(app.apply(change(Some(None), None)).is_err());
            assert!(app.apply(change(Some(Some("Other".into())), None)).is_err());
            assert!(app
                .apply(change(None, Some(AudioInputMode::MonoRight)))
                .is_err());
            assert!(app.apply(Action::RestartAudio).is_err());
            assert!(app.apply_config(UserConfig::default()).is_err());
            app.open_audio_output_picker().unwrap();
            assert!(app.press_key("Enter").is_err());
            app.open_audio_sample_rate_picker().unwrap();
            assert!(app.press_keys(["Down", "Enter"]).is_err());
            app.open_audio_buffer_size_picker().unwrap();
            assert!(app.press_keys(["Down", "Enter"]).is_err());
            assert_eq!(app.config(), &before);
            assert_eq!(io.saved_config(), saved);

            let update = app.apply(change(None, None)).unwrap();
            assert_eq!(
                update.audio_input_reconfigure.unwrap().monitor,
                InputMonitorMode::On
            );
            assert_eq!(app.config().audio_input_latency_ms, 4.0);
            assert!(app.recording().is_active());
            app.apply(Action::StopAudioRecord).unwrap();
            assert!(app.apply(Action::RestartAudio).is_err());
        }
    }
}
