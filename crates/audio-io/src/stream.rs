//! An output stream: what it settles on of what a device offers, the callback that fills
//! the device's buffer, and where its faults go.

use crate::denormals::NoDenormals;
use crate::sample::{deliver, DeviceSample};
use crate::{
    unopened, BufferRange, BufferSize, Fault, OutputDevice, SampleFormat, Settled, Stream, Unopened,
};
use cadence_engine::live::{LivePlayer, Prepared};
use cadence_playback::link::{
    lossy_ring, CommandSource, ControllerSink, Drained, Far, Newest, Publisher, RingFeed, RingSink,
    ScoreSource, Taker, TelemetrySink,
};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    Data, ErrorKind, OutputCallbackInfo, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange, I24, U24,
};
use std::num::{NonZeroU16, NonZeroU32, NonZeroUsize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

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

/// How long the preparation thread sleeps between checks while no new score arrives.
/// Shutting down calls `Thread::unpark`, waking it immediately without waiting this long.
const PREP_POLL_INTERVAL: Duration = Duration::from_millis(2);

/// Audio-callback source that drives [`LivePlayer`] over the real-time ends of a link
/// with zero heap allocations, zero deallocations, zero locks and zero panics.
pub(crate) struct LiveSource {
    player: LivePlayer,
    prepared: Taker<Prepared>,
    commands: CommandSource,
    telemetry: TelemetrySink,
}

impl Source for LiveSource {
    fn render(&mut self, out: &mut [[f32; 2]]) {
        self.prepared
            .take_with(|incoming| self.player.swap(incoming));
        while let Some(command) = self.commands.receive() {
            self.player.apply(command);
        }
        let telemetry = self.player.render(out);
        self.telemetry.publish(telemetry);
    }
}

/// Off-audio-thread worker that turns incoming [`cadence_playback::link::Played`] score
/// bundles into [`Prepared`] engine bundles and reclaims replaced bundles returned by the
/// audio thread.
pub(crate) struct PrepWorker {
    scores: ScoreSource,
    prepared: Publisher<Prepared>,
    sample_rate: f64,
}

impl PrepWorker {
    /// Reclaims any replaced [`Prepared`] bundles returned by the audio callback, then
    /// checks for a newly published score/sample pair and publishes a newly built
    /// [`Prepared`] bundle when one has arrived. Returns `true` if a new bundle was
    /// prepared and published.
    pub(crate) fn step(&mut self) -> bool {
        self.prepared.reclaim();
        // Taking into a fresh `None` moves `Played` directly into `Prepared::new` without
        // cloning and leaves `ScoreSource`'s return ring unused; replaced `Prepared`
        // bundles return over the internal `Newest<Prepared>` ring and drop off the audio
        // thread in `self.prepared.reclaim()` above.
        let mut incoming = None;
        if !self.scores.take_up(&mut incoming) {
            return false;
        }
        if let Some(played) = incoming {
            let bundle = Prepared::new(played.score, played.samples, self.sample_rate);
            self.prepared.publish(bundle);
            return true;
        }
        false
    }

    /// Drops every [`Prepared`] bundle the audio thread has returned (and any untaken
    /// bundle once the audio side is gone).
    pub(crate) fn reclaim(&mut self) {
        self.prepared.reclaim();
    }
}

/// Splits a link's [`Far`] ends into the real-time [`LiveSource`], the off-thread
/// [`PrepWorker`], and the [`ControllerSink`] kept alive with the stream.
pub(crate) fn live_pair(sample_rate: f64, link: Far) -> (LiveSource, PrepWorker, ControllerSink) {
    let Newest { near, far } = Newest::<Prepared>::open();
    let source = LiveSource {
        player: LivePlayer::new(sample_rate),
        prepared: far,
        commands: link.commands,
        telemetry: link.telemetry,
    };
    let worker = PrepWorker {
        scores: link.scores,
        prepared: near,
        sample_rate,
    };
    (source, worker, link.controllers)
}

/// Owned background thread running a [`PrepWorker`] until dropped.
pub(crate) struct PrepThread {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl PrepThread {
    /// Spawns the background preparation thread for `worker`.
    pub(crate) fn spawn(mut worker: PrepWorker) -> Result<Self, Unopened> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("cadence-audio-prep".to_owned())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    if !worker.step() {
                        thread::park_timeout(PREP_POLL_INTERVAL);
                    }
                }
                worker.reclaim();
            })
            .map_err(|_| Unopened::Exhausted)?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for PrepThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

/// Opens a live output stream on `device` asking for `buffer` frames per callback and
/// playing what arrives over `link`.
///
/// Negotiates the stream configuration first, builds the live player and background
/// preparation thread at the settled rate off the audio thread, and ensures the `cpal`
/// stream always stops before the preparation thread is stopped and joined.
pub(crate) fn open_live(
    device: &OutputDevice,
    buffer: BufferSize,
    link: Far,
) -> Result<Stream, Unopened> {
    let own = device.device.default_output_config().map_err(unopened)?;
    let offers = device.device.supported_output_configs().map_err(unopened)?;
    let (mut settled, requested_buffer, build) =
        choose(&own, offers, buffer).ok_or(Unopened::Unsupported)?;
    let (source, worker, controllers) = live_pair(f64::from(settled.rate.get()), link);
    // Declared before `stream` so on any early error return, `stream` drops before `prep`.
    let prep = PrepThread::spawn(worker)?;
    let (reporter, faults) = fault_ring();
    let stream = build(
        &device.device,
        &settled,
        requested_buffer,
        Box::new(source),
        reporter,
    )
    .map_err(unopened)?;
    if let Ok(frames) = stream.buffer_size() {
        if let Some(frames) = NonZeroU32::new(frames) {
            settled.buffer_frames = Some(frames);
        }
    }
    stream.play().map_err(unopened)?;
    Ok(Stream {
        _playing: stream,
        _prep: prep,
        _controllers: controllers,
        settled,
        faults,
    })
}
