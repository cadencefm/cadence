//! What a caller may do to the session, one trait per kind of authority.
//!
//! `Session` implements every trait. A caller is handed the session as the
//! narrowest combination it needs, so what it cannot do is absent from its
//! signature. The traits not sketched here follow the same pattern: takes,
//! audio capture, devices, MIDI mapping, the sample and preset library,
//! export and bundling.

use std::path::Path;

use cadence_model::{ParamRef, PlacementId, RackId, StoreError};
use cadence_playback::{MidiEvent, SongPosition, Telemetry, TransportState};

use crate::song::document::{Change, Committed, Document, Rejected, Revision, Trial};

/// See the song and what is playing. Nothing here changes anything.
pub trait Read {
    fn document(&self) -> &Document;
    /// A parameter's value as it sounds now, by the one precedence: a ride
    /// over what drives it, over what is written.
    fn value(&self, param: ParamRef) -> f32;
    /// Whether the song differs from what was last saved or opened.
    fn dirty(&self) -> bool;
    fn transport(&self) -> &TransportState;
    fn telemetry(&self) -> &Telemetry;
}

/// Change the authored song.
pub trait Author: Read {
    /// One revision and one undo entry. It lands at once, beneath any open trial.
    fn commit(&mut self, change: Change) -> Result<Committed, Rejected>;

    /// Begin a change that is heard and seen but not yet part of the song:
    /// a drag, a held nudge, a browsed preset, an Original / Trial comparison.
    fn open_trial(&mut self) -> Trial;
    /// Replace what the trial proposes.
    fn propose(&mut self, trial: &Trial, change: Change) -> Result<(), Rejected>;
    /// Accept the proposal as one revision and one undo entry.
    fn keep(&mut self, trial: Trial) -> Result<Option<Committed>, Rejected>;
    /// Take the proposal away. Nothing is recorded.
    fn cancel(&mut self, trial: Trial);
}

/// Put a hand on a control. The session decides, by the parameter's
/// precedence, whether the hand rides a live value over what drives the
/// control or writes the value into the song. The caller never chooses.
pub trait Adjust {
    fn grab(&mut self, param: ParamRef) -> Hand;
    fn turn(&mut self, hand: &Hand, normalized: f32) -> Result<(), Rejected>;
    /// A written value becomes one revision. A ride stays live.
    fn let_go(&mut self, hand: Hand) -> Result<Option<Committed>, Rejected>;
    /// As if the hand had never touched it.
    fn withdraw(&mut self, hand: Hand);
    /// One movement with no hold: a knob message, a typed value, a reset.
    fn set(&mut self, param: ParamRef, normalized: f32) -> Result<Option<Committed>, Rejected>;
}

/// A hand on one control, from `grab` until `let_go` or `withdraw`.
#[must_use = "let go of the control or withdraw the hand"]
pub struct Hand {
    pub(crate) param: ParamRef,
    pub(crate) grip: Grip,
}

impl Hand {
    pub fn param(&self) -> ParamRef {
        self.param
    }
}

pub(crate) enum Grip {
    Writing(Trial),
    Riding,
}

/// What a controller message means under the active MIDI profile and the
/// learned mappings. Which control a focus-following knob lands on is the
/// workspace's to say.
pub trait Surface {
    fn meaning(&self, event: &MidiEvent) -> Meaning;
}

#[derive(Clone, Copy, Debug)]
pub enum Meaning {
    /// Learned to one parameter.
    Param {
        param: ParamRef,
        normalized: f32,
    },
    /// One of the knobs that follow focus.
    Focused {
        slot: u8,
        normalized: f32,
    },
    Note {
        note: u8,
        velocity: u8,
    },
    Unmapped,
}

/// Step through the song's history.
pub trait Rewind {
    fn undo(&mut self) -> Option<Revision>;
    fn redo(&mut self) -> Option<Revision>;
}

/// Move the transport.
pub trait Conduct {
    fn play(&mut self);
    fn stop(&mut self);
    fn seek(&mut self, to: SongPosition);
}

/// Play the song live: launches and performance flags, outside undo.
pub trait Perform {
    fn launch(&mut self, placement: PlacementId);
    fn set_muted(&mut self, rack: RackId, muted: bool);
}

/// Sound something on its own terms, apart from the song.
pub trait Audition {
    fn audition(&mut self, rack: RackId, note: u8);
    fn silence(&mut self);
}

/// Replace or persist the song.
pub trait Files {
    fn open(&mut self, path: &Path) -> Result<(), FileError>;
    fn save(&mut self) -> Result<(), FileError>;
}

#[derive(Debug)]
pub enum FileError {
    Untitled,
    Store(StoreError),
}
