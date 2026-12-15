//! An output stream: what it settles on of what a device offers, the callback that fills
//! the device's buffer, and where its faults go.

use crate::denormals::NoDenormals;
use crate::sample::{deliver, DeviceSample};
use crate::{
    unopened, BufferRange, BufferSize, Fault, OutputDevice, SampleFormat, Settled, Stream, Unopened,
};
use cadence_playback::link::{lossy_ring, Drained, RingFeed, RingSink};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    Data, ErrorKind, OutputCallbackInfo, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange, I24, U24,
};
use std::num::{NonZeroU16, NonZeroU32, NonZeroUsize};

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
type Build = fn(
    &cpal::Device,
    &Settled,
    cpal::BufferSize,
    Box<dyn Source>,
    Reporter,
) -> Result<cpal::Stream, cpal::Error>;

/// The formats a stream writes, in the order one is preferred, each with this crate's
/// format variant and how a stream of it is built: a float of 32 bits, which is what is
/// rendered, then whole numbers, the widest first, and of two as wide the one with a sign.
const FORMATS: [(cpal::SampleFormat, SampleFormat, Build); 9] = [
    (cpal::SampleFormat::F32, SampleFormat::F32, build::<f32>),
    (cpal::SampleFormat::I32, SampleFormat::I32, build::<i32>),
    (cpal::SampleFormat::U32, SampleFormat::U32, build::<u32>),
    (cpal::SampleFormat::I24, SampleFormat::I24, build::<I24>),
    (cpal::SampleFormat::U24, SampleFormat::U24, build::<U24>),
    (cpal::SampleFormat::I16, SampleFormat::I16, build::<i16>),
    (cpal::SampleFormat::U16, SampleFormat::U16, build::<u16>),
    (cpal::SampleFormat::I8, SampleFormat::I8, build::<i8>),
    (cpal::SampleFormat::U8, SampleFormat::U8, build::<u8>),
];

/// Parses the buffer range offered by a `cpal` config range, refusing malformed bounds
/// where `min == 0` or `min > max`.
fn offered_buffer(size: SupportedBufferSize) -> Option<Option<BufferRange>> {
    match size {
        SupportedBufferSize::Unknown => Some(None),
        SupportedBufferSize::Range { min, max } => {
            let min = NonZeroU32::new(min)?;
            let max = NonZeroU32::new(max)?;
            BufferRange::new(min, max).map(Some)
        }
    }
}

/// Resolves the caller's requested [`BufferSize`] against the device's offered range.
fn resolve_buffer(
    asked: BufferSize,
    offered: Option<BufferRange>,
) -> (cpal::BufferSize, Option<NonZeroU32>) {
    match asked {
        BufferSize::Default => (cpal::BufferSize::Default, None),
        BufferSize::Frames(frames) => {
            let clamped = offered.map_or(frames, |range| range.clamp(frames));
            (cpal::BufferSize::Fixed(clamped.get()), Some(clamped))
        }
    }
}

/// What a stream settles on of what a device offers, the `cpal` buffer request, and how
/// it is built, when the device offers anything a stream writes.
///
/// First the asked rate, `asked_rate`; where it is not offered, the lowest offered rate
/// above it, and only if there is none the highest below it. Then two channels or more
/// over one, since one loses the two sides. Then the format preferred, then the fewest
/// channels, then a known buffer range over unknown. Any offer whose minimum sample rate
/// or buffer size exceeds its maximum, or is zero, is refused.
fn settle(
    offers: impl IntoIterator<Item = SupportedStreamConfigRange>,
    asked_rate: u32,
    buffer: BufferSize,
) -> Option<(Settled, cpal::BufferSize, Build)> {
    let offered = offers.into_iter().filter_map(|offer| {
        let min_rate = NonZeroU32::new(offer.min_sample_rate())?;
        let max_rate = NonZeroU32::new(offer.max_sample_rate())?;
        if min_rate > max_rate {
            return None;
        }
        let buffer_range = offered_buffer(*offer.buffer_size())?;
        let cpal_format = offer.sample_format();
        let (rank, &(_, format, build)) = FORMATS
            .iter()
            .enumerate()
            .find(|(_, (of, _, _))| *of == cpal_format)?;
        let channels = NonZeroU16::new(offer.channels())?;
        let rate_hz = asked_rate.clamp(min_rate.get(), max_rate.get());
        let rate = NonZeroU32::new(rate_hz)?;
        let rate_rank = (rate_hz < asked_rate, rate_hz.abs_diff(asked_rate));
        let (cpal_buffer, buffer_frames) = resolve_buffer(buffer, buffer_range);
        let preference = (
            rate_rank,
            channels.get() == 1,
            rank,
            channels,
            buffer_range.is_none(),
        );
        let settled = Settled {
            rate,
            channels,
            format,
            buffer_range,
            buffer_frames,
        };
        Some((preference, settled, cpal_buffer, build))
    });
    let (_, settled, cpal_buffer, build) = offered.min_by_key(|(preference, ..)| *preference)?;
    Some((settled, cpal_buffer, build))
}

/// Chooses the stream configuration from the device's default configuration, its
/// supported offer ranges, and the requested buffer size.
fn choose(
    own: &SupportedStreamConfig,
    offers: impl IntoIterator<Item = SupportedStreamConfigRange>,
    buffer: BufferSize,
) -> Option<(Settled, cpal::BufferSize, Build)> {
    settle(offers, own.sample_rate(), buffer)
}

impl Fault {
    /// The fault a backend reports as being of this kind.
    fn of(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::Xrun => Self::Underrun,
            ErrorKind::RealtimeDenied => Self::RealtimeDenied,
            ErrorKind::DeviceNotAvailable => Self::DeviceLost,
            ErrorKind::DeviceChanged => Self::DeviceChanged,
            ErrorKind::StreamInvalidated => Self::Invalidated,
            _ => Self::Failed,
        }
    }
}

/// Where a stream's faults go, from whatever thread the system reports them on.
struct Reporter(RingSink<Fault>);

impl Reporter {
    /// Sends `fault` to whoever holds the stream. When the ring is full it is not sent,
    /// and is counted as lost.
    fn report(&mut self, fault: Fault) {
        self.0.send(fault);
    }
}

/// Where whoever holds a stream reads its faults and counts any lost when the ring was
/// full.
pub(crate) struct FaultFeed(RingFeed<Fault>);

impl FaultFeed {
    /// Drains every fault waiting, oldest first, together with how many were lost since
    /// the last call.
    pub(crate) fn faults(&mut self) -> Drained<Fault> {
        self.0.drain()
    }

    /// How many faults were lost since the ring opened because it was full.
    pub(crate) fn lost(&self) -> u64 {
        self.0.lost()
    }
}

/// Opens a ring for a stream's faults: the reporting end for the backend callback and the
/// reading end held by [`Stream`].
fn fault_ring() -> (Reporter, FaultFeed) {
    let (sink, feed) = lossy_ring(FAULTS);
    (Reporter(sink), FaultFeed(feed))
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
    buffer_size: cpal::BufferSize,
    mut source: Box<dyn Source>,
    mut reporter: Reporter,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = NonZeroUsize::from(settled.channels);
    let mut block = Box::new([[0.0; 2]; BLOCK_FRAMES]);
    let config = StreamConfig {
        channels: settled.channels.get(),
        sample_rate: settled.rate.get(),
        buffer_size,
    };
    let render = move |data: &mut Data, _: &OutputCallbackInfo| {
        let _denormals = NoDenormals::enter();
        // A buffer of another kind of sample is left as the system gave it: silent.
        if let Some(out) = data.as_slice_mut::<S>() {
            fill(source.as_mut(), &mut block, out, channels);
        }
    };
    let report = move |error: cpal::Error| reporter.report(Fault::of(error.kind()));
    device.build_output_stream_raw(config, S::FORMAT, render, report, None)
}

/// Opens a stream on `device` asking for `buffer` frames per callback that plays what
/// `make` makes. The device is asked what it offers and a configuration is settled on
/// first; `make` is then handed the rate settled on, and what it makes is moved into the
/// callback. Both happen here, off the audio thread.
#[expect(
    dead_code,
    reason = "`play` opens its stream here once the engine has a live player"
)]
pub(crate) fn open<S: Source>(
    device: &OutputDevice,
    buffer: BufferSize,
    make: impl FnOnce(u32) -> S,
) -> Result<Stream, Unopened> {
    let own = device.device.default_output_config().map_err(unopened)?;
    let offers = device.device.supported_output_configs().map_err(unopened)?;
    let (mut settled, requested_buffer, build) =
        choose(&own, offers, buffer).ok_or(Unopened::Unsupported)?;
    let source = Box::new(make(settled.rate.get()));
    let (reporter, faults) = fault_ring();
    let stream =
        build(&device.device, &settled, requested_buffer, source, reporter).map_err(unopened)?;
    if let Ok(frames) = stream.buffer_size() {
        if let Some(frames) = NonZeroU32::new(frames) {
            settled.buffer_frames = Some(frames);
        }
    }
    stream.play().map_err(unopened)?;
    Ok(Stream {
        _playing: stream,
        settled,
        faults,
    })
}
