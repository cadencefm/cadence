//! Hardware, MIDI, audio-input, recording-capture, and user-preference operations.
//!
//! `HardwareOp` targets [`crate::controller::hardware::Hardware`]. It cannot
//! mutate the authored document, cancel a browser preview trial, or save files.

use crate::StartRecordingOpts;
use cadence_core::midi_map::MidiPadMode;
use cadence_core::runtime::{AudioInputMode, InputMonitorMode, MidiInputEvent, MidiMessage};

/// Explicit domain intent for changing the active audio input device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AudioInputDeviceChoice {
    /// Leave the configured audio input device unchanged.
    #[default]
    Unchanged,
    /// Disable audio input selection.
    Disabled,
    /// Select a named OS audio input device.
    Named(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum HardwareOp {
    Midi(MidiInputEvent),
    /// Request the host to restart/reopen the active hardware audio stream.
    RestartAudio,
    /// Request the host to rescan hot-plugged OS audio and MIDI devices.
    RescanAudio,
    /// Configure live audio input device, channel routing mode, latency trim, and monitoring.
    ConfigureAudioInput {
        device: AudioInputDeviceChoice,
        mode: Option<AudioInputMode>,
        latency_ms: Option<f32>,
        monitor: Option<InputMonitorMode>,
    },
    /// Cycle software input monitoring (`Off` -> `Auto (Armed)` -> `On`).
    CycleInputMonitor,
    /// Switch the active built-in MIDI controller profile (`generic`, `standard_cc`, `minilab3_daw`).
    SetMidiProfile {
        profile: String,
    },
    /// Set the hardware MIDI pad performance mode (`Notes`, `Sections`, or `Mutes`).
    SetMidiPadMode {
        mode: MidiPadMode,
    },
    /// Enable or disable soft MIDI parameter pickup (value catch-up).
    SetMidiPickup {
        enabled: bool,
    },
    /// Toggle live hardware audio recording (`Idle` -> arm/start, `Armed` -> disarm, `Recording` -> stop).
    ToggleAudioRecord,
    /// Arm or start live hardware audio input recording with explicit or smart-default options.
    StartAudioRecord(StartRecordingOpts),
    /// Stop an active audio recording cleanly and finalize the 24-bit WAV clip.
    StopAudioRecord,
    /// Cancel an armed or active audio recording immediately without writing a WAV.
    CancelAudioRecord,
}

impl From<MidiInputEvent> for HardwareOp {
    fn from(value: MidiInputEvent) -> Self {
        Self::Midi(value)
    }
}

impl From<MidiMessage> for HardwareOp {
    fn from(value: MidiMessage) -> Self {
        Self::Midi(value.into())
    }
}
