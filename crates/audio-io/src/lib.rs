//! Devices: audio output and input streams, MIDI ports, and what there is to choose
//! from.
//!
//! This crate puts an engine on a device. The engine itself knows nothing of devices,
//! so an offline render builds none of this.

use cadence_playback::link::Far;

/// Why a device could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unopened {
    /// There is no such device.
    Missing,
    /// The device refused every format the engine can play in.
    Unsupported,
}

/// An engine playing on an output device for as long as this is kept.
pub struct Stream {}

/// Plays what arrives over a link on the default output device.
pub fn play(link: Far) -> Result<Stream, Unopened> {
    let _ = link;
    todo!("an engine on an output stream of the default device, its level brought into range once as it leaves")
}
