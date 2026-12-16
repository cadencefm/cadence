//! Devices: audio output and input streams, MIDI ports, and what there is to choose
//! from.
//!
//! This crate puts an engine on a device. The engine itself knows nothing of devices,
//! so an offline render builds none of this.
//!
//! An output stream is opened by asking the device what it offers and settling on what to
//! play in, its own rate before anything; whatever plays is then made at the rate settled
//! on, off the audio thread, and moved into the callback. The callback runs with
//! flush-to-zero and denormals-are-zero active for its duration, renders a block at a
//! time through a block made when the stream opens, however many frames the device asks
//! for, and holds every level to full scale as it writes it through the one quantization
//! rule in [`cadence_dsp::level::quantize_pcm`]. Nothing the callback does allocates,
//! frees, locks, waits or stops. What befalls a stream while it plays reaches whoever
//! holds it on a bounded ring, without waiting.
//!
//! On macOS CoreAudio, `cpal` 0.18 unconditionally attempts to set the hardware physical
//! stream format (`set_physical_format`) to match the stream configuration and exposes no
//! option to skip it; settling on the device's own sample rate avoids changing the device
//! clock rate for other programs, though a device currently running an integer physical
//! format may still be switched to `F32` when CoreAudio advertises a matching `F32`
//! physical format.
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

mod denormals;
mod sample;
mod stream;

#[cfg(test)]
cadence_testkit::install_heap_probe!();

use cadence_playback::link::{ControllerSink, Drained, Far};
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::ErrorKind;
use std::num::{NonZeroU16, NonZeroU32};
use std::time::Duration;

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
///
/// An output obtained from [`default_output`] follows the system's default output when it
/// changes. One obtained by listing [`outputs`] is pinned to that named device and does
/// not follow the system default, even when [`Self::is_default`] was true at the moment
/// it was listed.
pub struct OutputDevice {
    device: cpal::Device,
    name: String,
    default: bool,
    follows_default: bool,
}

impl OutputDevice {
    /// Its name, as the system gives it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the system played through this device when it was queried.
    pub const fn is_default(&self) -> bool {
        self.default
    }

    /// Whether a stream opened on this device follows changes to the system default
    /// output (`true` for [`default_output`], `false` for a specific device from
    /// [`outputs`]).
    pub const fn follows_default(&self) -> bool {
        self.follows_default
    }
}

/// Every specific output device the system offers, each pinned to that device by name.
/// One that goes away while they are listed is left out.
///
/// To open a stream that follows changes to the system default output, use
/// [`default_output`] instead.
pub fn outputs() -> Result<Vec<OutputDevice>, Unopened> {
    let host = cpal::default_host();
    let default = host.default_output_device();
    let default_id = default.as_ref().and_then(|device| device.id().ok());
    let devices = host.output_devices().map_err(unopened)?;
    let listed = devices.filter_map(|device| {
        let name = device.description().ok()?.name().to_owned();
        let default = match (&default_id, device.id().ok()) {
            (Some(default_id), Some(id)) => *default_id == id,
            _ => default.as_ref() == Some(&device),
        };
        Some(OutputDevice {
            device,
            name,
            default,
            follows_default: false,
        })
    });
    Ok(listed.collect())
}

/// The system's default output device, following changes to the system default when
/// opened.
pub fn default_output() -> Result<OutputDevice, Unopened> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(Unopened::Missing)?;
    let name = device.description().map_err(unopened)?.name().to_owned();
    Ok(OutputDevice {
        device,
        name,
        default: true,
        follows_default: true,
    })
}

/// How a stream writes each sample to its device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleFormat {
    /// 32-bit IEEE float.
    F32,
    /// Signed 32-bit integer PCM.
    I32,
    /// Unsigned 32-bit integer PCM.
    U32,
    /// Signed 24-bit integer PCM.
    I24,
    /// Unsigned 24-bit integer PCM.
    U24,
    /// Signed 16-bit integer PCM.
    I16,
    /// Unsigned 16-bit integer PCM.
    U16,
    /// Signed 8-bit integer PCM.
    I8,
    /// Unsigned 8-bit integer PCM.
    U8,
}

/// The buffer size asked of an output device when opening a stream.
///
/// What default size the editor asks for belongs to the program and its settings, not
/// this crate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BufferSize {
    /// Use the device's own default buffer size.
    #[default]
    Default,
    /// Aim for this many frames per callback, held to the range the device offers when it
    /// reports one.
    Frames(NonZeroU32),
}

/// The inclusive range of buffer sizes a device reports offering, in frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferRange {
    min: NonZeroU32,
    max: NonZeroU32,
}

impl BufferRange {
    /// Constructs a valid buffer range where `min <= max`.
    pub const fn new(min: NonZeroU32, max: NonZeroU32) -> Option<Self> {
        if min.get() <= max.get() {
            Some(Self { min, max })
        } else {
            None
        }
    }

    /// Fewest frames per callback the device offers.
    pub const fn min(self) -> NonZeroU32 {
        self.min
    }

    /// Most frames per callback the device offers.
    pub const fn max(self) -> NonZeroU32 {
        self.max
    }

    /// Holds `frames` within `self.min()..=self.max()`.
    pub const fn clamp(self, frames: NonZeroU32) -> NonZeroU32 {
        if frames.get() < self.min.get() {
            self.min
        } else if frames.get() > self.max.get() {
            self.max
        } else {
            frames
        }
    }
}

/// Duration of `frames` at `rate` frames per second, rounded to the nearest nanosecond.
const fn frames_duration(frames: NonZeroU32, rate: NonZeroU32) -> Duration {
    let rate = rate.get() as u128;
    let nanos = (frames.get() as u128 * 1_000_000_000 + rate / 2) / rate;
    Duration::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    )
}

/// What a stream settled on of what its device offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    /// Frames a second: the rate whatever plays is made at.
    pub rate: NonZeroU32,
    /// How many channels the device has to a frame. The stream plays on the first two, or
    /// on one with the two at half each.
    pub channels: NonZeroU16,
    /// How the device takes a sample.
    pub format: SampleFormat,
    /// The range of buffer sizes the device reports offering, in frames, when known.
    pub buffer_range: Option<BufferRange>,
    /// The buffer size in use, in frames, when reported by the device or settled from the
    /// request.
    pub buffer_frames: Option<NonZeroU32>,
}

impl Settled {
    /// The latency one buffer of [`Self::buffer_frames`] gives at [`Self::rate`], when
    /// the buffer size is known. Total hardware output latency also includes driver
    /// buffering, safety offset and converter delay outside the callback period.
    pub const fn latency(&self) -> Option<Duration> {
        let Some(frames) = self.buffer_frames else {
            return None;
        };
        Some(frames_duration(frames, self.rate))
    }
}

/// Something that befell a stream while it played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device asked for frames that were not ready in time, and played a gap.
    ///
    /// Host reporting via `cpal` 0.18:
    /// - **macOS (CoreAudio):** reported via `kAudioDeviceProcessorOverload`.
    /// - **Linux (ALSA):** reported on buffer xrun (`EPIPE` / `POLLERR`); also reported
    ///   when built with PipeWire or JACK.
    /// - **Windows (WASAPI):** **not reported** on output streams (`cpal` emits `Xrun`
    ///   only on WASAPI capture, and WASAPI render timestamps cannot reliably separate an
    ///   underrun from OS scheduler wakeup jitter or opaque driver latency).
    Underrun,
    /// Real-time scheduling was refused for the audio thread; sound continues without
    /// real-time priority and may glitch under load.
    RealtimeDenied,
    /// The device went away; this stream is over and another must be opened.
    DeviceLost,
    /// The system's default output changed; this stream is over and another must be
    /// opened. The new device may run at a different rate or buffer size leaving
    /// [`Settled`] stale, and `cpal` does not resume a stream it paused while no default
    /// device was present.
    DeviceChanged,
    /// What the stream was opened with no longer holds; this stream is over and another
    /// must be opened.
    Invalidated,
    /// The audio system failed and did not say why.
    Failed,
}

/// Sound played on an output device for as long as this is kept. Dropping it stops the
/// stream.
pub struct Stream {
    /// What plays; kept for as long as it is to play. Dropped first so the OS audio
    /// callback stops completely before the preparation thread is stopped and joined.
    _playing: cpal::Stream,
    /// Background preparation worker that builds ready-to-swap engine bundles and drops
    /// replaced bundles off the audio thread. Dropped after `_playing`.
    _prep: stream::PrepThread,
    /// Kept alive for the lifetime of the stream so the link's controller feed does not
    /// observe a premature disconnect.
    _controllers: ControllerSink,
    settled: Settled,
    faults: stream::FaultFeed,
}

impl Stream {
    /// What it settled on of what its device offers.
    pub const fn settled(&self) -> Settled {
        self.settled
    }

    /// The faults reported since the last call, oldest first, together with how many
    /// faults were lost since the last call because the ring was full.
    pub fn faults(&mut self) -> Drained<Fault> {
        self.faults.faults()
    }

    /// How many faults were not reported since the stream opened, because they found the
    /// ring full.
    pub fn lost(&self) -> u64 {
        self.faults.lost()
    }
}

/// Plays what arrives over a link on an output device, asking for `buffer` frames per
/// callback (held to what the device offers), until the stream is dropped.
pub fn play(device: &OutputDevice, buffer: BufferSize, link: Far) -> Result<Stream, Unopened> {
    stream::open_live(device, buffer, link)
}

/// An audio input device the system offers.
pub struct InputDevice {
    _private: (),
}

/// Audio captured from an input device for as long as this is kept.
pub struct InputStream {
    _private: (),
}

/// Every audio input device the system offers.
pub fn inputs() -> Result<Vec<InputDevice>, Unopened> {
    todo!("audio input device enumeration")
}

/// Opens an audio input stream on `device`, asking for `buffer` frames per callback.
pub fn record(device: &InputDevice, buffer: BufferSize) -> Result<InputStream, Unopened> {
    let _ = (device, buffer);
    todo!("audio input capture streams")
}

/// A MIDI input port the system offers.
pub struct MidiPort {
    _private: (),
}

/// Controller messages read from a MIDI port for as long as this is kept.
pub struct MidiStream {
    _private: (),
}

/// Every MIDI input port the system offers.
pub fn midi_inputs() -> Result<Vec<MidiPort>, Unopened> {
    todo!("MIDI input port enumeration")
}

/// Reads controller messages from `port` into `sink` until the returned stream is dropped.
pub fn open_midi(port: &MidiPort, sink: ControllerSink) -> Result<MidiStream, Unopened> {
    let _ = (port, sink);
    todo!("MIDI input ports feeding controller messages into `ControllerSink`")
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

    #[test]
    fn buffer_range_refuses_inverted_bounds_and_clamps_requests() {
        let n = |v| NonZeroU32::new(v).unwrap();
        assert_eq!(BufferRange::new(n(512), n(256)), None);
        let range = BufferRange::new(n(64), n(512)).unwrap();
        assert_eq!(range.min(), n(64));
        assert_eq!(range.max(), n(512));
        assert_eq!(range.clamp(n(32)), n(64));
        assert_eq!(range.clamp(n(256)), n(256));
        assert_eq!(range.clamp(n(1024)), n(512));
    }

    #[test]
    fn settled_latency_computes_exact_buffer_duration() {
        let n = |v| NonZeroU32::new(v).unwrap();
        let mut settled = Settled {
            rate: n(48_000),
            channels: NonZeroU16::new(2).unwrap(),
            format: SampleFormat::F32,
            buffer_range: BufferRange::new(n(16), n(4096)),
            buffer_frames: Some(n(480)),
        };
        assert_eq!(settled.latency(), Some(Duration::from_millis(10)));
        settled.buffer_frames = Some(n(512));
        assert_eq!(settled.latency(), Some(Duration::from_nanos(10_666_667)));
        settled.buffer_frames = None;
        assert_eq!(settled.latency(), None);
    }
}
