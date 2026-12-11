//! Encapsulated hardware I/O capture sub-controller owned by [`crate::App`].
//!
//! Groups audio device inventory/health, 24-bit live audio recording/monitoring, and
//! bi-directional hardware MIDI port/learn/recording/feedback state behind one owner.

use crate::state::MidiState;
use crate::{AudioDevicesState, RecordingState};

/// Hardware capture, audio device inventory, and MIDI I/O sub-controller.
#[derive(Default)]
pub(crate) struct CaptureSession {
    pub(crate) devices: AudioDevicesState,
    pub(crate) recording: RecordingState,
    pub(crate) midi: MidiState,
}
