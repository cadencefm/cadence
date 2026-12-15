//! Devices: audio output and input streams, MIDI ports, and what there is to choose
//! from.
//!
//! This crate puts an engine on a device. The engine itself knows nothing of devices,
//! so an offline render builds none of this.
//!
//! An output stream is opened by asking the device what it offers and settling on what to
//! play in, its own rate before anything; whatever plays is then made at the rate settled
//! on, off the audio thread, and moved into the callback. The callback renders a block at
//! a time through a block made when the stream opens, however many frames the device asks
//! for, and holds every level to full scale as it writes it: this is the one place sound
//! is brought into range on its way to a device. Nothing the callback does allocates,
//! frees, locks, waits or stops. What befalls a stream while it plays reaches whoever
//! holds it on a bounded ring, without waiting.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

mod sample;
mod stream;

use cadence_playback::link::Far;
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{ErrorKind, SampleFormat};
use std::num::NonZeroU16;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Why a device could not be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unopened {
    /// There is no such device: no output is the default, or the one chosen has gone.
    Missing,
    /// The system's audio service is not running, so no device can be reached.
    NoAudioService,
    /// Another program holds the device for itself.
    Busy,
    /// The system does not let this program use the device.
    Denied,
    /// The device refused every format the engine can play in.
    Unsupported,
    /// The system has run out of something a stream needs, such as threads or memory.
    Exhausted,
    /// The audio system failed and did not say why.
    Failed,
}

/// Why a device could not be opened, by what the backend reported.
fn unopened(error: cpal::Error) -> Unopened {
    match error.kind() {
        ErrorKind::DeviceNotAvailable => Unopened::Missing,
        ErrorKind::HostUnavailable => Unopened::NoAudioService,
        ErrorKind::DeviceBusy => Unopened::Busy,
        ErrorKind::PermissionDenied => Unopened::Denied,
        ErrorKind::UnsupportedConfig => Unopened::Unsupported,
        ErrorKind::ResourceExhausted => Unopened::Exhausted,
        _ => Unopened::Failed,
    }
}

/// An output device the system offers.
pub struct OutputDevice {
    device: cpal::Device,
    name: String,
    default: bool,
}

impl OutputDevice {
    /// Its name, as the system gives it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the system plays through it unless told otherwise.
    pub const fn is_default(&self) -> bool {
        self.default
    }
}

/// Every output device the system offers, the default among them. One that goes away
/// while they are listed is left out.
pub fn outputs() -> Result<Vec<OutputDevice>, Unopened> {
    let host = cpal::default_host();
    let default = host.default_output_device();
    let devices = host.output_devices().map_err(unopened)?;
    let listed = devices.filter_map(|device| {
        let name = device.description().ok()?.name().to_owned();
        let default = default.as_ref() == Some(&device);
        Some(OutputDevice {
            device,
            name,
            default,
        })
    });
    Ok(listed.collect())
}

/// The output device the system plays through unless told otherwise.
pub fn default_output() -> Result<OutputDevice, Unopened> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(Unopened::Missing)?;
    let name = device.description().map_err(unopened)?.name().to_owned();
    Ok(OutputDevice {
        device,
        name,
        default: true,
    })
}

/// What a stream settled on of what its device offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    /// Frames a second: the rate whatever plays is made at.
    pub rate: u32,
    /// How many channels the device has to a frame. The stream plays on the first two, or
    /// on one with the two at half each.
    pub channels: NonZeroU16,
    /// How the device takes a sample.
    pub format: SampleFormat,
}

/// Something that befell a stream while it played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device asked for frames that were not ready in time, and played a gap.
    Underrun,
    /// The device went away, and the stream plays nothing more.
    DeviceLost,
    /// The system moved the stream to another device, which plays it now.
    Rerouted,
    /// What the stream was opened with no longer holds, and it is to be opened again.
    Invalidated,
    /// The audio system failed and did not say why.
    Failed,
}

/// Sound played on an output device for as long as this is kept. Dropping it stops the
/// stream.
pub struct Stream {
    /// What plays; kept for as long as it is to play.
    _playing: cpal::Stream,
    settled: Settled,
    faults: rtrb::Consumer<Fault>,
    missed: Arc<AtomicU64>,
}

impl Stream {
    /// What it settled on of what its device offers.
    pub const fn settled(&self) -> Settled {
        self.settled
    }

    /// The faults reported since the last call, oldest first.
    pub fn faults(&mut self) -> Vec<Fault> {
        let waiting = self.faults.slots();
        (0..waiting).map_while(|_| self.faults.pop().ok()).collect()
    }

    /// How many faults were not reported since it opened, because they found the ring
    /// full.
    pub fn missed(&self) -> u64 {
        self.missed.load(Ordering::Relaxed)
    }
}

/// Plays what arrives over a link on an output device, until the stream is dropped.
pub fn play(device: &OutputDevice, link: Far) -> Result<Stream, Unopened> {
    let _ = (device, link);
    todo!("the engine's live player on the far ends of the link, made at the rate `stream::open` settles on")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_says_why_the_device_was_not_opened() {
        let refusals = [
            (ErrorKind::DeviceNotAvailable, Unopened::Missing),
            (ErrorKind::HostUnavailable, Unopened::NoAudioService),
            (ErrorKind::DeviceBusy, Unopened::Busy),
            (ErrorKind::PermissionDenied, Unopened::Denied),
            (ErrorKind::UnsupportedConfig, Unopened::Unsupported),
            (ErrorKind::ResourceExhausted, Unopened::Exhausted),
            (ErrorKind::BackendError, Unopened::Failed),
            (ErrorKind::InvalidInput, Unopened::Failed),
        ];
        for (kind, why) in refusals {
            assert_eq!(unopened(cpal::Error::new(kind)), why, "{kind:?}");
        }
    }
}
