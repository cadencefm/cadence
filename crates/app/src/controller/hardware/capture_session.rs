//! Encapsulated hardware I/O capture sub-controller owned by [`crate::App`].
//!
//! Groups audio device inventory/health, 24-bit live audio recording/monitoring, and
//! bi-directional hardware MIDI port/learn/recording/feedback state behind one owner.

mod audio;
mod midi;
mod notes;

use crate::AudioDevicesState;
pub(in crate::controller) use audio::Arm;
pub use audio::{CapturedAudio, RecordingInput, RecordingState, RecordingWrite};
pub(crate) use midi::MidiRecordingStep;
pub use midi::MidiState;

/// Hardware capture, audio device inventory, and MIDI I/O sub-controller.
#[derive(Default)]
pub(crate) struct CaptureSession {
    devices: AudioDevicesState,
    recording: RecordingState,
    last_input_failed: bool,
    midi: MidiState,
    notes: notes::HeldNotes,
}
