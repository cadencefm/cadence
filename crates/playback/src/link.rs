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
//! - Scores, and the samples they play, are newest wins: one the far side has not taken
//!   up yet is replaced by the next. The far side takes one up by exchanging what it
//!   holds for it, so nothing is dropped there. What it lets go of crosses back when it
//!   takes up the next, and is dropped on the near side's thread when the near side sends
//!   another of its kind after that.
//! - Commands cross in order on a bounded queue. One that finds the queue full is given
//!   back rather than lost, since a lost key-up is a stuck note.
//! - The far side's account of itself is newest wins the other way.
//! - Controller messages cross from the MIDI thread in order on a bounded queue. One that
//!   finds it full is not sent, and is counted.
//!
//! # A score is never played before its samples
//!
//! The near side loads the samples a score plays before it publishes the score. The far
//! side takes the two up at one point, the score first and then the samples, so with any
//! score it takes up the samples loaded before it, or newer ones. Taken the other way
//! round, a score published between the two would be played with the samples before its
//! own. Samples loaded for the next score may be taken up while the score before it still
//! plays, from the load until that next score arrives.
#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

use crate::samples::SampleBank;
use crate::score::Score;
use cadence_id::RackId;
use cadence_music::note::Velocity;
use cadence_notation::note::MidiNote;
use std::mem;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// How many commands can wait for the far side. It takes every command waiting each time
/// it renders, which on any device is a fraction of a second apart, and neither hands nor
/// a controller send a thousand in that time: a queue that fills is one whose far side
/// has stopped taking them.
const COMMANDS: usize = 1024;

/// How many controller messages can wait for the near side, which takes them every turn
/// of its loop. A MIDI cable carries at most about fifteen hundred messages a second, so
/// this holds more than two seconds of the busiest cable, room for a loop held up by a
/// load.
const CONTROLLER_MESSAGES: usize = 4096;

/// Where the transport is and whether it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    /// Whether the transport runs.
    pub playing: bool,
    /// The transport step being played. A [`crate::timeline::Timeline`] says which step
    /// of the song that is.
    pub step: u64,
}

/// What the far side says of itself each time it is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Telemetry {
    /// Where the transport is.
    pub transport: Transport,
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

/// A command the queue had no room for, given back to whoever sent it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Full(pub Command);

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

/// The sending end of a channel on which the newest value wins: what is published
/// replaces a value the other end has not taken up.
struct Publisher<T: Send>(triple_buffer::Input<T>);

/// The receiving end of a channel on which the newest value wins.
struct Taker<T: Send>(triple_buffer::Output<T>);

/// A channel on which the newest value wins, holding nothing yet.
///
/// It is a triple buffer: three places for a value, one the publisher writes in, one the
/// taker holds, and one between them. Publishing and taking up each exchange a place
/// with the one between, so neither end waits for the other, and every value stays in a
/// place until the publisher writes over it or clears it.
fn newest<T: Default + Send>() -> (Publisher<T>, Taker<T>) {
    let (input, output) = triple_buffer::TripleBuffer::default().split();
    (Publisher(input), Taker(output))
}

impl<T: Default + Send> Publisher<T> {
    /// Publishes `value`, and drops on this thread what the place it is given back
    /// held: a value the other end let go of, or one it never took up.
    fn publish(&mut self, value: T) {
        self.0.write(value);
        drop(mem::take(self.0.input_buffer_mut()));
    }
}

impl<T: Send> Taker<T> {
    /// Exchanges `held` for the newest value published, when one has arrived since the
    /// last call, and says whether one had. What was held goes back towards the
    /// publisher. Nothing is made or dropped here.
    fn take_up(&mut self, held: &mut T) -> bool {
        let newer = self.0.update();
        if newer {
            mem::swap(held, self.0.output_buffer_mut());
        }
        newer
    }
}

/// Where scores go to be played, with the samples they play.
pub struct ScoreSink {
    scores: Publisher<Option<Score>>,
    samples: Publisher<SampleBank>,
}

impl ScoreSink {
    /// Has the far side play `score` from the step it has reached. A score it has not
    /// taken up yet is replaced. The samples it plays are loaded with [`Self::load`]
    /// first.
    pub fn publish(&mut self, score: Score) {
        self.scores.publish(Some(score));
    }

    /// Gives the far side the samples the scores it is sent play, before the first score
    /// that plays them is published. Samples it has not taken up yet are replaced.
    pub fn load(&mut self, samples: SampleBank) {
        self.samples.publish(samples);
    }
}

/// Where scores arrive to be played, with the samples they play.
pub struct ScoreSource {
    scores: Taker<Option<Score>>,
    samples: Taker<SampleBank>,
}

/// What [`ScoreSource::take_up`] took up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TakenUp {
    /// A newer score.
    pub score: bool,
    /// Newer samples.
    pub samples: bool,
}

impl ScoreSource {
    /// Exchanges the score and the samples held for the newest published, where newer
    /// ones have arrived: the score first and then the samples, so a score is never
    /// played before its samples. What was held goes back to be dropped on the near
    /// side, so nothing is dropped here. No score is held until the first arrives.
    pub fn take_up(&mut self, score: &mut Option<Score>, samples: &mut SampleBank) -> TakenUp {
        let score = self.scores.take_up(score);
        let samples = self.samples.take_up(samples);
        TakenUp { score, samples }
    }
}

/// Where commands go.
pub struct CommandQueue(rtrb::Producer<Command>);

impl CommandQueue {
    /// Sends `command` after those already sent. When the queue is full, the far side
    /// having that many waiting already, the command is given back.
    pub fn send(&mut self, command: Command) -> Result<(), Full> {
        self.0
            .push(command)
            .map_err(|rtrb::PushError::Full(command)| Full(command))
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
pub struct TelemetrySink(Publisher<Telemetry>);

impl TelemetrySink {
    /// Gives the near side the far side's account of itself, in place of one it has not
    /// read.
    pub fn publish(&mut self, telemetry: Telemetry) {
        self.0.publish(telemetry);
    }
}

/// Where the far side's account of itself arrives.
pub struct TelemetryFeed(Taker<Telemetry>);

impl TelemetryFeed {
    /// The newest account since the last call, if there is one.
    pub fn latest(&mut self) -> Option<Telemetry> {
        let mut latest = Telemetry::default();
        self.0.take_up(&mut latest).then_some(latest)
    }
}

/// Where controller messages go, from whatever thread receives them.
pub struct ControllerSink {
    messages: rtrb::Producer<ControllerEvent>,
    lost: Arc<AtomicU64>,
}

impl ControllerSink {
    /// Sends `event` after those already sent. When the queue is full, the near side
    /// having that many to read already, it is not sent, and is counted as lost.
    pub fn send(&mut self, event: ControllerEvent) {
        if self.messages.push(event).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Where controller messages arrive.
pub struct ControllerFeed {
    messages: rtrb::Consumer<ControllerEvent>,
    lost: Arc<AtomicU64>,
}

impl ControllerFeed {
    /// Every message since the last call, oldest first.
    pub fn drain(&mut self) -> Vec<ControllerEvent> {
        let waiting = self.messages.slots();
        (0..waiting)
            .map_while(|_| self.messages.pop().ok())
            .collect()
    }

    /// How many messages were not sent since the link was opened, because the queue was
    /// full.
    pub fn lost(&self) -> u64 {
        self.lost.load(Ordering::Relaxed)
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
    let (scores, scores_far) = newest();
    let (samples, samples_far) = newest();
    let (commands, commands_far) = rtrb::RingBuffer::new(COMMANDS);
    let (telemetry_far, telemetry) = newest();
    let (controllers_far, controllers) = rtrb::RingBuffer::new(CONTROLLER_MESSAGES);
    let lost = Arc::new(AtomicU64::new(0));
    let near = Near {
        scores: ScoreSink { scores, samples },
        commands: CommandQueue(commands),
        telemetry: TelemetryFeed(telemetry),
        controllers: ControllerFeed {
            messages: controllers,
            lost: Arc::clone(&lost),
        },
    };
    let far = Far {
        scores: ScoreSource {
            scores: scores_far,
            samples: samples_far,
        },
        commands: CommandSource(commands_far),
        telemetry: TelemetrySink(telemetry_far),
        controllers: ControllerSink {
            messages: controllers_far,
            lost,
        },
    };
    (near, far)
}
