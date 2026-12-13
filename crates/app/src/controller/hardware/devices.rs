//! Unified Devices Deck (`G` Go Pie / `Ctrl+D` — `Audio | MIDI` tabs), hardware audio interface
//! configuration, recovery actions, edge-triggered audio health alerts, and audio panic/restart.
use crate::preferences::{InputEdit, OutputEdit};
use crate::*;
use cadence_core::runtime::{
    AudioDeviceInfo, AudioInventory, STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};

use cadence_core::midi_map::{MidiPadMode, MidiTarget};

pub(crate) enum DeviceChoice {
    Output(OutputEdit),
    Input(Vec<InputEdit>),
    MidiIn(Option<String>),
    MidiOut(Option<String>),
    Profile(String),
    ClearMappings,
    Pickup(bool),
    Mapping(MappingEdit),
    RescanMidi,
    PadMode(MidiPadMode),
    Learn(MidiTarget, String),
}

pub(crate) enum MappingEdit {
    Reset,
    Invert,
    Remove,
}

impl From<InputEdit> for DeviceChoice {
    fn from(edit: InputEdit) -> Self {
        Self::Input(vec![edit])
    }
}

pub(in crate::controller) struct DeviceUpdate {
    pub(in crate::controller) outcome: Outcome,
    pub(in crate::controller) message: String,
    pub(in crate::controller) refresh_feedback: bool,
}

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

impl crate::Hardware {
    /// Resolve the active output [`AudioDeviceInfo`] matching user selection, active OS device, or default.
    pub(crate) fn active_output_device_info(&self) -> Option<&AudioDeviceInfo> {
        let outputs = &self.capture().devices().inventory.outputs;
        if let Some(pref) = self.config().audio_output_device.as_deref() {
            if let Some(dev) = outputs.iter().find(|d| d.name == pref) {
                return Some(dev);
            }
        }
        if let Some(active) = self.capture().devices().inventory.active_output.as_deref() {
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
        if self.capture().devices().inventory.active_sample_rate > 0 {
            return self.capture().devices().inventory.active_sample_rate;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::config::UserConfig;
    use cadence_core::runtime::{AudioInputMode, InputMonitorMode};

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
                .hardware(crate::HardwareOp::StartAudioRecord(
                    crate::StartRecordingOpts {
                        mode: Some(mode),
                        target: Some(BounceTarget::NewSampler),
                        bars: None,
                        name: None,
                        place_in_arrange: Some(false),
                    },
                ))
                .unwrap();
            let Some(RecordingHostCommand::Arm { request }) = arm.recording_command else {
                panic!("expected an arm request")
            };
            app.recording_input().claim(&request).unwrap();
            let before = app.config().clone();
            let saved = io.saved_config();
            let change = |device, mode| crate::HardwareOp::ConfigureAudioInput {
                device,
                mode,
                latency_ms: Some(4.0),
                monitor: Some(InputMonitorMode::On),
            };
            assert!(app
                .hardware(change(crate::AudioInputDeviceChoice::Disabled, None))
                .is_err());
            assert!(app
                .hardware(change(
                    crate::AudioInputDeviceChoice::Named("Other".into()),
                    None
                ))
                .is_err());
            assert!(app
                .hardware(change(
                    crate::AudioInputDeviceChoice::Unchanged,
                    Some(AudioInputMode::MonoRight)
                ))
                .is_err());
            assert!(app.hardware(crate::HardwareOp::RestartAudio).is_err());
            assert!(app.apply_config(UserConfig::default()).is_err());
            app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
                .unwrap();
            app.pointer_performance(crate::pointer::PerformanceOp::SelectDevicesRow {
                row: AudioDeckRow::Output as usize,
                activate: true,
            })
            .unwrap();
            assert!(app.press_key("Enter").is_err());
            app.pointer_performance(crate::pointer::PerformanceOp::SelectDevicesRow {
                row: AudioDeckRow::SampleRate as usize,
                activate: true,
            })
            .unwrap();
            assert!(app.press_keys(["Down", "Enter"]).is_err());
            app.pointer_performance(crate::pointer::PerformanceOp::SelectDevicesRow {
                row: AudioDeckRow::BufferSize as usize,
                activate: true,
            })
            .unwrap();
            assert!(app.press_keys(["Down", "Enter"]).is_err());
            assert_eq!(app.config(), &before);
            assert_eq!(io.saved_config(), saved);

            let update = app
                .hardware(change(crate::AudioInputDeviceChoice::Unchanged, None))
                .unwrap();
            assert_eq!(
                update.audio_input_reconfigure.unwrap().monitor,
                InputMonitorMode::On
            );
            assert_eq!(app.config().audio_input_latency_ms, 4.0);
            assert!(app.recording().is_active());
            app.hardware(crate::HardwareOp::StopAudioRecord).unwrap();
            assert!(app.hardware(crate::HardwareOp::RestartAudio).is_err());
        }
    }
}
