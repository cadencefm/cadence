//! A running engine as whoever decides what plays holds it: the near ends of the
//! channels between the two, and the far ends.
//!
//! Whatever plays the score holds the far ends, so a session plays a song without
//! naming an engine and a test plays one into nothing. No call here waits or locks: the
//! far side is an audio thread, which is never made to wait either. Nothing the far side
//! calls asks the heap for anything, frees anything or stops the program, so an audio
//! callback and a MIDI thread may make every call their ends offer.
//!
//! Each kind of thing crosses as its meaning asks:
//!
//! - A score and the samples it names cross together as one newest-wins value on
//!   [`Newest`]: a pair the far side has not taken up yet is replaced and dropped on the
//!   near side. The far side takes up the newest pair without dropping, pushing what it
//!   lets go of onto a bounded return ring; while that ring is full it takes up nothing
//!   new. The near side drains and drops returned values on each tick.
//! - Commands cross in order on a bounded queue. One that finds the far side gone or the
//!   queue full is given back with why ([`Unsent`]), since a lost key-up is a stuck note.
//! - The far side's account of itself is newest wins the other way.
//! - Controller messages cross from the MIDI thread in order on a bounded ring. One that
//!   finds it full is not sent and is counted as lost; draining returns both the messages
//!   and what was lost since the last drain as a `#[must_use]` value.

use crate::samples::SampleBank;
use crate::score::Score;
use cadence_dsp::fade::TAIL_SILENCE_FLOOR;
use cadence_dsp::float::Float;
use cadence_id::RackId;
use cadence_music::note::Velocity;
use cadence_notation::note::MidiNote;
use cadence_sound::mixer::MAX_RACKS;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// How many commands can wait for the far side. It takes every command waiting each time
/// it renders, which on any device is a fraction of a second apart, and neither hands nor
/// a controller send a thousand in that time: a queue that fills is one whose far side
/// has stopped taking them.
const COMMANDS: usize = 1024;

/// How many controller messages can wait for the near side, which drains them every turn
/// of its loop. USB MIDI is not capped at 5-pin DIN's ~1,500 messages a second — dense
/// continuous controllers or polyphonic aftertouch can arrive in rapid bursts — so this
/// holds a large burst across a frame or brief stall, and anything past it is counted as
/// lost so the caller knows to let go of held keys.
const CONTROLLER_MESSAGES: usize = 4096;

/// How many values the far side of a [`Newest`] channel can return before the near side
/// drains them. While full, the far side holds off taking up newer values rather than
/// dropping anything on the audio thread.
const RETURNED: usize = 16;

/// Where the transport is and whether it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    /// Whether the transport runs.
    pub playing: bool,
    /// The transport step being played. A [`crate::timeline::Timeline`] says which step
    /// of the song that is.
    pub step: u64,
}

/// Stereo peak level of a strip or output, finite and non-negative on each side.
///
/// Levels below [`TAIL_SILENCE_FLOOR`] (and non-finite values) snap to exact `+0.0` so
/// silent decay reaches exact zero and `Eq` compares normalized IEEE-754 bit patterns.
#[derive(Clone, Copy, Debug, Default)]
pub struct StereoLevel {
    left: f32,
    right: f32,
}

impl StereoLevel {
    /// Exact silence on both sides.
    pub const SILENT: Self = Self {
        left: 0.0,
        right: 0.0,
    };

    /// Normalizes a raw stereo peak pair: finite magnitude on each side, snapped to exact
    /// `+0.0` below [`TAIL_SILENCE_FLOOR`].
    pub fn new(left: f32, right: f32) -> Self {
        Self {
            left: snap_level(left),
            right: snap_level(right),
        }
    }

    /// Normalizes a stereo `[left, right]` peak pair.
    pub fn from_stereo(levels: [f32; 2]) -> Self {
        Self::new(levels[0], levels[1])
    }

    /// Left channel peak amplitude (`0.0` or `>= TAIL_SILENCE_FLOOR`).
    pub const fn left(self) -> f32 {
        self.left
    }

    /// Right channel peak amplitude (`0.0` or `>= TAIL_SILENCE_FLOOR`).
    pub const fn right(self) -> f32 {
        self.right
    }

    /// Peak amplitude across both channels, for single-bar strip meters.
    pub fn mono(self) -> f32 {
        self.left.max(self.right)
    }

    /// Whether both channels are exact silence.
    pub const fn is_silent(self) -> bool {
        self.left == 0.0 && self.right == 0.0
    }

    /// Element-wise peak of two stereo levels.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            right: self.right.max(other.right),
        }
    }
}

impl PartialEq for StereoLevel {
    fn eq(&self, other: &Self) -> bool {
        self.left.to_bits() == other.left.to_bits() && self.right.to_bits() == other.right.to_bits()
    }
}

impl Eq for StereoLevel {}

/// Finite non-negative amplitude snapped to exact `+0.0` below [`TAIL_SILENCE_FLOOR`].
fn snap_level(level: f32) -> f32 {
    if !level.is_finite() {
        return 0.0;
    }
    let mag = level.abs();
    if mag < f32::of(TAIL_SILENCE_FLOOR) {
        0.0
    } else {
        mag
    }
}

const _: () = assert!(MAX_RACKS <= u8::MAX as usize);

/// Fixed-size, zero-allocation stereo peak levels for the master and up to [`MAX_RACKS`]
/// racks.
///
/// Active rack entries are stored sorted by [`RackId`] with silent racks omitted so an
/// idle mixer always equals [`Meters::SILENT`] (`Meters::default()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meters {
    master: StereoLevel,
    racks: [(RackId, StereoLevel); MAX_RACKS],
    len: u8,
}

impl Default for Meters {
    fn default() -> Self {
        Self::SILENT
    }
}

impl Meters {
    /// Complete silence across the master and every rack.
    pub const SILENT: Self = Self {
        master: StereoLevel::SILENT,
        racks: [(RackId::FIRST, StereoLevel::SILENT); MAX_RACKS],
        len: 0,
    };

    /// Master stereo peak level.
    pub const fn master(&self) -> StereoLevel {
        self.master
    }

    /// Sets the master stereo peak level.
    pub fn set_master(&mut self, level: StereoLevel) {
        self.master = level;
    }

    /// Merges `level` into the master stereo peak level.
    pub fn record_master(&mut self, level: StereoLevel) {
        self.master = self.master.max(level);
    }

    /// Stereo peak level of `id`, or [`StereoLevel::SILENT`] when silent or absent.
    pub fn rack(&self, id: RackId) -> StereoLevel {
        let active = self.entries();
        active
            .binary_search_by_key(&id, |&(rack, _)| rack)
            .ok()
            .and_then(|at| active.get(at))
            .map_or(StereoLevel::SILENT, |&(_, level)| level)
    }

    /// Active (non-silent) rack meter entries, sorted by [`RackId`].
    pub fn entries(&self) -> &[(RackId, StereoLevel)] {
        self.racks.get(..usize::from(self.len)).unwrap_or(&[])
    }

    /// Whether the master and every rack are exact silence.
    pub const fn is_silent(&self) -> bool {
        self.master.is_silent() && self.len == 0
    }

    /// Sets the stereo peak level of `id`. Setting [`StereoLevel::SILENT`] removes the
    /// rack entry so silent meters remain canonical.
    pub fn set_rack(&mut self, id: RackId, level: StereoLevel) {
        let len = usize::from(self.len);
        match self.entries().binary_search_by_key(&id, |&(rack, _)| rack) {
            Ok(at) => {
                if level.is_silent() {
                    if let Some(tail) = self.racks.get_mut(at..len) {
                        tail.rotate_left(tail.len().min(1));
                        if let Some(last) = tail.last_mut() {
                            *last = (RackId::FIRST, StereoLevel::SILENT);
                        }
                        self.len = self.len.saturating_sub(1);
                    }
                } else if let Some(slot) = self.racks.get_mut(at) {
                    slot.1 = level;
                }
            }
            Err(at) => {
                if level.is_silent() || len >= MAX_RACKS {
                    return;
                }
                if let Some(window) = self.racks.get_mut(at..=len) {
                    if let Some(last) = window.last_mut() {
                        *last = (id, level);
                    }
                    window.rotate_right(window.len().min(1));
                    self.len = self.len.saturating_add(1);
                }
            }
        }
    }

    /// Merges `level` into the stereo peak level of `id`.
    pub fn record_rack(&mut self, id: RackId, level: StereoLevel) {
        if level.is_silent() {
            return;
        }
        let merged = self.rack(id).max(level);
        self.set_rack(id, merged);
    }
}

/// What the far side says of itself each time it is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Telemetry {
    /// Where the transport is.
    pub transport: Transport,
    /// Total frames rendered by the far side so callers can tell a running silent audio
    /// thread apart from a stalled one (`latest() == None` vs advancing `frames`).
    pub frames: u64,
    /// Stereo peak levels of the master and every sounding rack for the callback.
    pub meters: Meters,
}

/// Something asked of the far side that is not a score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Starts the transport where it rests.
    Play,
    /// Stops the transport where it is.
    Stop,
    /// Carry on from this transport step.
    Seek(u64),
    /// A key pressed by hand on a rack's instrument, held until its [`Command::KeyUp`].
    KeyDown {
        rack: RackId,
        note: MidiNote,
        velocity: Velocity,
    },
    /// Lets go of a key pressed by hand.
    KeyUp { rack: RackId, note: MidiNote },
    /// Lets go of every key held by hand and ends whatever is being tried out.
    Silence,
}

/// Why a command was not queued, giving it back to whoever sent it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unsent {
    /// The queue had no room while the far side was still open: it has stopped taking
    /// commands fast enough.
    Full(Command),
    /// The far side has been dropped, so no further command can reach it.
    Gone(Command),
}

/// One data byte of a MIDI message: 0 to 127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct U7(u8);

impl U7 {
    /// The largest data byte.
    pub const MAX: Self = Self(127);

    /// The byte, unless its top bit is set.
    pub const fn new(byte: u8) -> Option<Self> {
        if byte <= Self::MAX.0 {
            Some(Self(byte))
        } else {
            None
        }
    }

    /// The byte.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// From nothing to one along its range.
    pub fn normalized(self) -> f32 {
        f32::from(self.0) / f32::from(Self::MAX.0)
    }
}

impl From<U7> for MidiNote {
    /// The note a data byte numbers: every byte names one.
    fn from(byte: U7) -> Self {
        MidiNote::nearest(i32::from(byte.get()))
    }
}

/// One message from a controller, as it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControllerEvent {
    /// A key struck.
    NoteOn { note: MidiNote, velocity: U7 },
    /// A key let go.
    NoteOff { note: MidiNote },
    /// A knob, fader or switch moved to `value`.
    Control { number: U7, value: U7 },
}

/// How many items did not fit into a bounded ring since the last drain.
///
/// For controller messages, any non-zero count means a [`ControllerEvent::NoteOff`] may
/// have been lost: the caller must let go of every key it holds from that controller.
#[must_use = "handle items lost when the ring was full"]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lost(u64);

impl Lost {
    /// No items lost.
    pub const ZERO: Self = Self(0);

    /// How many items were lost.
    pub const fn count(self) -> u64 {
        self.0
    }

    /// Whether at least one item was lost.
    pub const fn any(self) -> bool {
        self.0 > 0
    }
}

/// Items drained from a bounded ring together with how many were lost since the last
/// drain.
///
/// Both `Drained` and [`Lost`] are `#[must_use]` and the fields stay private so a caller
/// must take the lost count alongside the items via [`Self::into_parts`].
#[must_use = "take the drained items and handle any lost count"]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drained<T> {
    items: Vec<T>,
    lost: Lost,
}

impl<T> Drained<T> {
    /// Separates the drained items (oldest first) from the count of items lost since the
    /// last drain.
    pub fn into_parts(self) -> (Vec<T>, Lost) {
        (self.items, self.lost)
    }
}

/// Sending end of a bounded ring that drops and counts items past capacity rather than
/// waiting.
pub struct RingSink<T> {
    ring: rtrb::Producer<T>,
    lost: Arc<AtomicU64>,
}

impl<T> RingSink<T> {
    /// Sends `item` after those already queued; when the ring is full it is not sent and
    /// is counted as lost.
    pub fn send(&mut self, item: T) {
        if self.ring.push(item).is_err() {
            self.lost.fetch_add(1, Ordering::Release);
        }
    }
}

/// Receiving end of a bounded ring whose overflow is counted as lost.
pub struct RingFeed<T> {
    ring: rtrb::Consumer<T>,
    lost: Arc<AtomicU64>,
    seen_lost: u64,
}

impl<T> RingFeed<T> {
    /// Drains every item waiting, oldest first, together with how many items were lost
    /// since the last drain.
    ///
    /// Loads the lost counter with `Acquire` before reading `slots()` so any item pushed
    /// before an overflow counted in `lost` is included in this drain; a caller that
    /// applies `items` and then silences on `lost.any()` never observes a `NoteOn` in a
    /// later drain whose `NoteOff` was already accounted for here.
    pub fn drain(&mut self) -> Drained<T> {
        let total = self.lost.load(Ordering::Acquire);
        let waiting = self.ring.slots();
        let items = (0..waiting).map_while(|_| self.ring.pop().ok()).collect();
        let lost = Lost(total.saturating_sub(self.seen_lost));
        self.seen_lost = total;
        Drained { items, lost }
    }

    /// How many items were not sent since this ring was opened because it was full.
    pub fn lost(&self) -> u64 {
        self.lost.load(Ordering::Relaxed)
    }
}

/// Opens a bounded ring of `capacity` slots whose overflow is counted as lost.
pub fn lossy_ring<T>(capacity: usize) -> (RingSink<T>, RingFeed<T>) {
    let (ring, read) = rtrb::RingBuffer::new(capacity);
    let lost = Arc::new(AtomicU64::new(0));
    let sink = RingSink {
        ring,
        lost: Arc::clone(&lost),
    };
    let feed = RingFeed {
        ring: read,
        lost,
        seen_lost: 0,
    };
    (sink, feed)
}

/// A newest-wins channel whose far end never allocates, waits or drops a value.
///
/// The near end publishes values and drops any untaken value it replaces, and drops
/// values the far end has let go of when [`Publisher::reclaim`] runs. The far end
/// exchanges what it holds for the newest value and pushes what it lets go of onto a
/// bounded return ring; while that ring is full it takes up nothing new.
pub struct Newest<T: Send> {
    /// The near end: publishes values and drops what the far end lets go of.
    pub near: Publisher<T>,
    /// The far end: takes up the newest value without dropping.
    pub far: Taker<T>,
}

impl<T: Send> Newest<T> {
    /// Opens a newest-wins channel holding nothing yet.
    pub fn open() -> Self {
        let (input, output) = triple_buffer::TripleBuffer::<Option<T>>::default().split();
        let (return_to, returned) = rtrb::RingBuffer::new(RETURNED);
        Self {
            near: Publisher { input, returned },
            far: Taker { output, return_to },
        }
    }
}

/// The near end of a [`Newest`] channel: publishes values and frees what the far end lets
/// go of on this thread.
pub struct Publisher<T: Send> {
    input: triple_buffer::Input<Option<T>>,
    returned: rtrb::Consumer<T>,
}

impl<T: Send> Publisher<T> {
    /// Publishes `value` in place of any value the far side has not taken up yet,
    /// dropping that replaced value on this thread. If the far side has already been
    /// dropped, `value` is dropped immediately and any waiting value is freed.
    pub fn publish(&mut self, value: T) {
        if self.returned.is_abandoned() {
            self.reclaim();
            return;
        }
        *self.input.input_buffer_mut() = Some(value);
        self.input.publish();
        drop(self.input.input_buffer_mut().take());
    }

    /// Drops on this thread every value the far side has returned since the last call.
    /// If the far side has been dropped, any unpublished value still waiting in the
    /// transfer slot is also freed.
    pub fn reclaim(&mut self) {
        // Read abandonment before draining so any push made before the far side dropped
        // is visible here (the far side drops `output` before `return_to`).
        let abandoned = self.returned.is_abandoned();
        while let Ok(old) = self.returned.pop() {
            drop(old);
        }
        if abandoned {
            *self.input.input_buffer_mut() = None;
            self.input.publish();
            drop(self.input.input_buffer_mut().take());
        }
    }
}

impl<T: Send> Drop for Publisher<T> {
    fn drop(&mut self) {
        self.reclaim();
    }
}

/// The far end of a [`Newest`] channel: takes up the newest value without allocating,
/// waiting or dropping.
pub struct Taker<T: Send> {
    // Field order matters: `output` drops before `return_to` marks the return ring
    // abandoned, so when `Publisher::reclaim` observes abandonment the far end can no
    // longer touch the triple buffer.
    output: triple_buffer::Output<Option<T>>,
    return_to: rtrb::Producer<T>,
}

impl<T: Send> Taker<T> {
    /// Exchanges `held` for the newest value published when a newer one has arrived and
    /// the return ring has room, returning whether a newer value was taken up.
    ///
    /// What was held is pushed onto the return ring to be dropped on the near side, so
    /// nothing is made or dropped here. While the return ring is full, nothing new is
    /// taken up and `false` is returned.
    pub fn take_up(&mut self, held: &mut Option<T>) -> bool {
        self.take_with(|incoming| held.replace(incoming))
    }

    /// Takes the newest published value when a newer one has arrived and the return ring
    /// has room, hands it to `swap`, and pushes whatever `swap` returns onto the return
    /// ring to be dropped on the near side. Returns whether a newer value was taken up.
    ///
    /// Nothing is allocated or dropped here. While the return ring is full, nothing new
    /// is taken up and `false` is returned.
    pub fn take_with(&mut self, swap: impl FnOnce(T) -> Option<T>) -> bool {
        if self.return_to.is_full() || !self.output.update() {
            return false;
        }
        let Some(incoming) = self.output.output_buffer_mut().take() else {
            return false;
        };
        if let Some(previous) = swap(incoming) {
            if let Err(rtrb::PushError::Full(back)) = self.return_to.push(previous) {
                // Single producer after `!is_full()` cannot fill; keep `back` out of a
                // far-side drop regardless.
                *self.output.output_buffer_mut() = Some(back);
            }
        }
        true
    }
}

/// A compiled score together with the decoded samples its samplers name, carried as one
/// value so a score is never played against a bank that is not its own.
#[derive(Debug)]
pub struct Played {
    /// The compiled score to play.
    pub score: Score,
    /// The decoded samples the score's samplers name.
    pub samples: SampleBank,
}

/// Where scores go to be played, each together with the samples it names.
pub struct ScoreSink(Publisher<Played>);

impl ScoreSink {
    /// Has the far side play `score` with `samples` from the step it has reached. A pair
    /// the far side has not taken up yet is replaced and dropped here.
    pub fn publish(&mut self, score: Score, samples: SampleBank) {
        self.0.publish(Played { score, samples });
    }

    /// Drops on this thread every score and sample bank the far side has let go of.
    pub fn reclaim(&mut self) {
        self.0.reclaim();
    }
}

/// Where scores arrive to be played, each together with the samples it names.
pub struct ScoreSource(Taker<Played>);

impl ScoreSource {
    /// Exchanges `held` for the newest published score and its samples when a newer pair
    /// has arrived and the return ring has room, returning whether a newer pair was taken
    /// up. What was held crosses back to be dropped on the near side, so nothing is
    /// dropped here. No score is held until the first arrives.
    pub fn take_up(&mut self, held: &mut Option<Played>) -> bool {
        self.0.take_up(held)
    }
}

/// Where commands go.
pub struct CommandQueue(rtrb::Producer<Command>);

impl CommandQueue {
    /// Whether the far side has been dropped and can take no further commands.
    pub fn far_side_gone(&self) -> bool {
        self.0.is_abandoned()
    }

    /// Sends `command` after those already sent.
    ///
    /// Gives the command back when the far side has gone ([`Unsent::Gone`]) or when the
    /// queue is full while the far side is still open ([`Unsent::Full`]).
    pub fn send(&mut self, command: Command) -> Result<(), Unsent> {
        if self.0.is_abandoned() {
            return Err(Unsent::Gone(command));
        }
        self.0
            .push(command)
            .map_err(|rtrb::PushError::Full(command)| {
                if self.0.is_abandoned() {
                    Unsent::Gone(command)
                } else {
                    Unsent::Full(command)
                }
            })
    }
}

/// Where commands arrive, in the order they were sent.
pub struct CommandSource(rtrb::Consumer<Command>);

impl CommandSource {
    /// The oldest command not yet received, if one is waiting.
    pub fn receive(&mut self) -> Option<Command> {
        self.0.pop().ok()
    }
}

/// Where the far side's account of itself goes.
pub struct TelemetrySink(triple_buffer::Input<Telemetry>);

impl TelemetrySink {
    /// Gives the near side the far side's account of itself, in place of one it has not
    /// read.
    pub fn publish(&mut self, telemetry: Telemetry) {
        self.0.write(telemetry);
    }
}

/// Where the far side's account of itself arrives.
pub struct TelemetryFeed(triple_buffer::Output<Telemetry>);

impl TelemetryFeed {
    /// The newest account since the last call, if there is one.
    pub fn latest(&mut self) -> Option<Telemetry> {
        self.0.update().then(|| *self.0.output_buffer())
    }
}

/// Where controller messages go, from whatever thread receives them.
pub struct ControllerSink(RingSink<ControllerEvent>);

impl ControllerSink {
    /// Sends `event` after those already sent. When the queue is full, the near side
    /// having that many to read already, it is not sent, and is counted as lost.
    pub fn send(&mut self, event: ControllerEvent) {
        self.0.send(event);
    }
}

/// Where controller messages arrive.
pub struct ControllerFeed(RingFeed<ControllerEvent>);

impl ControllerFeed {
    /// Every message since the last call, oldest first, together with how many messages
    /// were lost since the last drain.
    ///
    /// When the returned [`Lost`] count is non-zero, a [`ControllerEvent::NoteOff`] may
    /// have been dropped while the ring was full: the caller must let go of every key it
    /// holds from that controller.
    pub fn drain(&mut self) -> Drained<ControllerEvent> {
        self.0.drain()
    }

    /// How many messages were not sent since the link was opened, because the queue was
    /// full.
    pub fn lost(&self) -> u64 {
        self.0.lost()
    }
}

/// The near ends, as a session holds them.
pub struct Near {
    /// Where scores and their samples go.
    pub scores: ScoreSink,
    /// Where commands go.
    pub commands: CommandQueue,
    /// Where the far side's account of itself arrives.
    pub telemetry: TelemetryFeed,
    /// Where controller messages arrive.
    pub controllers: ControllerFeed,
}

/// The far ends, as whatever plays the score holds them. Each may be sent to the thread
/// that uses it: all but `controllers` to the audio thread, and `controllers` to the
/// thread controller messages are received on.
pub struct Far {
    /// Where scores and their samples arrive.
    pub scores: ScoreSource,
    /// Where commands arrive.
    pub commands: CommandSource,
    /// Where the far side's account of itself goes.
    pub telemetry: TelemetrySink,
    /// Where controller messages go.
    pub controllers: ControllerSink,
}

/// A link with nothing on it yet: the near ends for a session and the far ends for an
/// engine, an offline render or a test.
pub fn open() -> (Near, Far) {
    let Newest {
        near: scores,
        far: scores_far,
    } = Newest::open();
    let (commands, commands_far) = rtrb::RingBuffer::new(COMMANDS);
    let (telemetry_far, telemetry) = triple_buffer::TripleBuffer::default().split();
    let (controllers_far, controllers) = lossy_ring(CONTROLLER_MESSAGES);
    let near = Near {
        scores: ScoreSink(scores),
        commands: CommandQueue(commands),
        telemetry: TelemetryFeed(telemetry),
        controllers: ControllerFeed(controllers),
    };
    let far = Far {
        scores: ScoreSource(scores_far),
        commands: CommandSource(commands_far),
        telemetry: TelemetrySink(telemetry_far),
        controllers: ControllerSink(controllers_far),
    };
    (near, far)
}
