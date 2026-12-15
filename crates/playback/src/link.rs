//! A running engine as whoever decides what plays holds it: the near ends of the
//! channels between the two.
//!
//! Whatever plays the score holds the far ends, so a session plays a song without
//! naming an engine and a test plays one into nothing. No call here waits: the far side
//! is an audio thread, which is never made to wait either.

use crate::samples::SampleBank;
use crate::score::Score;
use cadence_id::RackId;
use cadence_music::note::Velocity;
use cadence_notation::note::MidiNote;

/// Where the transport is and whether it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    pub playing: bool,
    /// The transport step being played. A [`crate::timeline::Timeline`] says which step
    /// of the song that is.
    pub step: u64,
}

/// What the far side says of itself each time it is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Telemetry {
    pub transport: Transport,
}

/// Something asked of the far side that is not a score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Play,
    Stop,
    /// Carry on from this transport step.
    Seek(u64),
    /// A key pressed by hand on a rack's instrument, held until its [`Command::KeyUp`].
    KeyDown {
        rack: RackId,
        note: MidiNote,
        velocity: Velocity,
    },
    KeyUp {
        rack: RackId,
        note: MidiNote,
    },
    /// Lets go of every key held by hand and ends whatever is being tried out.
    Silence,
}

/// One data byte of a MIDI message: 0 to 127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct U7(u8);

impl U7 {
    pub const MAX: Self = Self(127);

    /// The byte, unless its top bit is set.
    pub const fn new(byte: u8) -> Option<Self> {
        if byte <= Self::MAX.0 {
            Some(Self(byte))
        } else {
            None
        }
    }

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
    NoteOn { note: MidiNote, velocity: U7 },
    NoteOff { note: MidiNote },
    Control { number: U7, value: U7 },
}

/// Where scores go to be played.
pub struct ScoreSink {}

impl ScoreSink {
    /// Has the far side play `score` from the step it has reached. A score it has not
    /// taken up yet is replaced.
    pub fn publish(&mut self, score: Score) {
        let _ = score;
        todo!("the channel a score crosses to the audio thread")
    }

    /// Gives the far side the samples the scores it is sent play.
    pub fn load(&mut self, samples: SampleBank) {
        let _ = samples;
        todo!("the channel decoded samples cross to the audio thread")
    }
}

/// Where commands go.
pub struct CommandQueue {}

impl CommandQueue {
    pub fn send(&mut self, command: Command) {
        let _ = command;
        todo!("the channel a command crosses to the audio thread")
    }
}

/// Where the far side's account of itself arrives.
pub struct TelemetryFeed {}

impl TelemetryFeed {
    /// The newest account since the last call, if there is one.
    pub fn latest(&mut self) -> Option<Telemetry> {
        todo!("the channel telemetry crosses from the audio thread")
    }
}

/// Where controller messages arrive.
pub struct ControllerFeed {}

impl ControllerFeed {
    /// Every message since the last call, oldest first.
    pub fn drain(&mut self) -> Vec<ControllerEvent> {
        todo!("the channel controller messages cross from the MIDI thread")
    }
}

/// The near ends, as a session holds them.
pub struct Near {
    pub scores: ScoreSink,
    pub commands: CommandQueue,
    pub telemetry: TelemetryFeed,
    pub controllers: ControllerFeed,
}

/// The far ends, as whatever plays the score holds them.
pub struct Far {}

/// A link with nothing on it yet: the near ends for a session and the far ends for an
/// engine, an offline render or a test.
pub fn open() -> (Near, Far) {
    todo!("the lock-free channels between a session and whatever plays its score")
}
