//! Stand-ins for the contract between deciding and playing. Both the session
//! and the engine depend on this crate; neither depends on the other.

pub struct Compiled;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SongPosition {
    pub step: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TransportState {
    pub playing: bool,
    pub position: SongPosition,
}

#[derive(Default)]
pub struct Telemetry;

pub enum Command {
    Play,
    Stop,
    Seek(SongPosition),
    NoteOn { rack: u64, note: u8 },
    AllNotesOff,
}

/// One message from a controller.
#[derive(Clone, Copy, Debug)]
pub enum MidiEvent {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    Control { controller: u8, value: u8 },
}

/// The control side's ends of the lock-free channels to the audio thread.
/// The engine holds the other ends.
pub struct ScoreSink;
pub struct CommandQueue;
pub struct TelemetryFeed;

impl ScoreSink {
    /// The newest score replaces any the engine has not picked up yet.
    pub fn publish(&mut self, _score: &Compiled) {}
}

impl CommandQueue {
    pub fn send(&mut self, _command: Command) {}
}

impl TelemetryFeed {
    pub fn latest(&mut self) -> Option<(TransportState, Telemetry)> {
        None
    }
}

pub struct MidiFeed;

impl MidiFeed {
    pub fn drain(&mut self) -> Vec<MidiEvent> {
        Vec::new()
    }
}
