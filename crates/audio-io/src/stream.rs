//! An output stream: what it settles on of what a device offers, the callback that fills
//! the device's buffer, and where its faults go.

use crate::sample::{deliver, DeviceSample};
use crate::{unopened, Fault, OutputDevice, Settled, Stream, Unopened};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    BufferSize, Data, ErrorKind, OutputCallbackInfo, SampleFormat, StreamConfig,
    SupportedStreamConfigRange, I24, U24,
};
use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// How many frames a source renders at a time. A device that asks for more is given them
/// a block at a time, so this is room for what most devices ask for at once, and is no
/// more than stays near the processor: eight kilobytes.
const BLOCK_FRAMES: usize = 1024;

/// How many faults can wait for whoever holds the stream, who reads them every turn of
/// its loop. A device reports an underrun at most once each time it asks for frames,
/// some hundreds of times a second at the shortest buffers, so this is room for a loop
/// held up for seconds.
const FAULTS: usize = 1024;

/// What a stream plays.
pub(crate) trait Source: Send + 'static {
    /// Renders the next frames, as many as `out` holds. It is called on the audio
    /// thread, so it neither allocates, frees, locks, waits nor stops.
    fn render(&mut self, out: &mut [[f32; 2]]);
}

/// How a stream that writes one kind of sample is built.
type Build =
    fn(&cpal::Device, &Settled, Box<dyn Source>, Reporter) -> Result<cpal::Stream, cpal::Error>;

/// The formats a stream writes, in the order one is preferred, each with how a stream of
/// it is built: a float of 32 bits, which is what is rendered, then whole numbers, the
/// widest first, and of two as wide the one with a sign.
const FORMATS: [(SampleFormat, Build); 9] = [
    (SampleFormat::F32, build::<f32>),
    (SampleFormat::I32, build::<i32>),
    (SampleFormat::U32, build::<u32>),
    (SampleFormat::I24, build::<I24>),
    (SampleFormat::U24, build::<U24>),
    (SampleFormat::I16, build::<i16>),
    (SampleFormat::U16, build::<u16>),
    (SampleFormat::I8, build::<i8>),
    (SampleFormat::U8, build::<u8>),
];

/// What a stream settles on of what a device offers, and how it is built, when the device
/// offers anything a stream writes.
///
/// First the device's own rate, `own_rate`, since a stream at another has the system
/// convert it or changes the device's rate under every other program; where nothing is
/// offered at it, the rate offered nearest it. Then two channels or more over one, since
/// one loses the two sides. Then the format preferred, and then the fewest channels.
fn settle(
    offers: impl IntoIterator<Item = SupportedStreamConfigRange>,
    own_rate: u32,
) -> Option<(Settled, Build)> {
    let offered = offers.into_iter().filter_map(|offer| {
        let format = offer.sample_format();
        let (rank, &(_, build)) = FORMATS
            .iter()
            .enumerate()
            .find(|(_, (of, _))| *of == format)?;
        let channels = NonZeroU16::new(offer.channels())?;
        let rate = own_rate
            .max(offer.min_sample_rate())
            .min(offer.max_sample_rate());
        let preference = (rate.abs_diff(own_rate), channels.get() == 1, rank, channels);
        let settled = Settled {
            rate,
            channels,
            format,
        };
        Some((preference, settled, build))
    });
    let (_, settled, build) = offered.min_by_key(|(preference, ..)| *preference)?;
    Some((settled, build))
}

impl Fault {
    /// The fault a backend reports as being of this kind.
    fn of(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::Xrun => Self::Underrun,
            ErrorKind::DeviceNotAvailable => Self::DeviceLost,
            ErrorKind::DeviceChanged => Self::Rerouted,
            ErrorKind::StreamInvalidated => Self::Invalidated,
            _ => Self::Failed,
        }
    }
}

/// Where a stream's faults go, from whatever thread the system reports them on.
struct Reporter {
    faults: rtrb::Producer<Fault>,
    missed: Arc<AtomicU64>,
}

impl Reporter {
    /// Sends `fault` to whoever holds the stream. When the ring is full it is not sent,
    /// and is counted as missed.
    fn report(&mut self, fault: Fault) {
        if self.faults.push(fault).is_err() {
            self.missed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// A ring for a stream's faults: the end they are reported to, the end the stream's
/// holder reads, and the count of those that found it full.
fn faults() -> (Reporter, rtrb::Consumer<Fault>, Arc<AtomicU64>) {
    let (faults, read) = rtrb::RingBuffer::new(FAULTS);
    let missed = Arc::new(AtomicU64::new(0));
    let reporter = Reporter {
        faults,
        missed: Arc::clone(&missed),
    };
    (reporter, read, missed)
}

/// Fills a device's buffer of `channels` channels to a frame from `source`, rendered a
/// block at a time through `block`, however many frames the device asks for.
fn fill<S: DeviceSample>(
    source: &mut dyn Source,
    block: &mut [[f32; 2]; BLOCK_FRAMES],
    out: &mut [S],
    channels: NonZeroUsize,
) {
    for part in out.chunks_mut(BLOCK_FRAMES.saturating_mul(channels.get())) {
        let frames = part.len() / channels;
        if let Some(rendered) = block.get_mut(..frames) {
            source.render(rendered);
            deliver(rendered, part, channels);
        }
    }
}

/// Builds a stream that writes samples of kind `S`, with its scratch block made here, off
/// the audio thread.
fn build<S: DeviceSample>(
    device: &cpal::Device,
    settled: &Settled,
    mut source: Box<dyn Source>,
    mut reporter: Reporter,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = NonZeroUsize::from(settled.channels);
    let mut block = Box::new([[0.0; 2]; BLOCK_FRAMES]);
    let config = StreamConfig {
        channels: settled.channels.get(),
        sample_rate: settled.rate,
        buffer_size: BufferSize::Default,
    };
    let render = move |data: &mut Data, _: &OutputCallbackInfo| {
        // A buffer of another kind of sample is left as the system gave it: silent.
        if let Some(out) = data.as_slice_mut::<S>() {
            fill(source.as_mut(), &mut block, out, channels);
        }
    };
    let report = move |error: cpal::Error| reporter.report(Fault::of(error.kind()));
    device.build_output_stream_raw(config, S::FORMAT, render, report, None)
}

/// Opens a stream on `device` that plays what `make` makes. The device is asked what it
/// offers and a configuration is settled on first; `make` is then handed the rate settled
/// on, and what it makes is moved into the callback. Both happen here, off the audio
/// thread.
#[expect(
    dead_code,
    reason = "`play` opens its stream here once the engine has a live player"
)]
pub(crate) fn open<S: Source>(
    device: &OutputDevice,
    make: impl FnOnce(u32) -> S,
) -> Result<Stream, Unopened> {
    let own = device.device.default_output_config().map_err(unopened)?;
    let offers = device.device.supported_output_configs().map_err(unopened)?;
    let (settled, build) = settle(offers, own.sample_rate()).ok_or(Unopened::Unsupported)?;
    let source = Box::new(make(settled.rate));
    let (reporter, faults, missed) = faults();
    let stream = build(&device.device, &settled, source, reporter).map_err(unopened)?;
    stream.play().map_err(unopened)?;
    Ok(Stream {
        _playing: stream,
        settled,
        faults,
        missed,
    })
}
