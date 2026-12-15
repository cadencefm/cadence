//! What a caller may do to a session, one trait per kind of authority.
//!
//! [`Session`](crate::Session) implements every trait here. A caller asks for the
//! narrowest combination it needs: a meter asks for [`Read`], a fader for [`Adjust`],
//! the transport bar for [`Conduct`].
//!
//! Takes, audio capture, devices, controller mapping, the sample and preset library,
//! export and bundling each become a trait here when they are built.

use crate::song::document::{Change, Committed, Document, Rejected, Revision, Trial};
use cadence_id::{LaneId, RackId};
use cadence_model::address::Address;
use cadence_model::arrangement::lane::Launch;
use cadence_model::store::{StoreError, Unread};
use cadence_notation::note::MidiNote;
use cadence_notation::spec::Spec;
use cadence_playback::link::{ControllerEvent, Telemetry, U7};
use cadence_sound::mixer::{LiveFlags, StripRef};
use std::path::Path;

/// See the song and what is playing. Nothing here changes anything.
pub trait Read {
    fn document(&self) -> &Document;

    /// Where the song is kept, once it has been saved or opened: where a save goes.
    fn path(&self) -> Option<&Path>;

    /// A parameter's value as it sounds now, from nothing to one along its dial, by
    /// the one precedence: a hand riding it, over what drives it, over what is written.
    fn value(&self, address: Address) -> f32;

    /// What the parameter at an address may be, and how its values are written, when
    /// there is one.
    fn spec(&self, address: Address) -> Option<Spec<'_>>;

    /// Whether the song differs from what was last saved or opened.
    fn dirty(&self) -> bool;

    fn telemetry(&self) -> &Telemetry;

    /// Whether the transport was asked to start or stop and whatever plays the song has
    /// not yet said that it has: what is on the screen is about to change with nobody
    /// touching it.
    fn awaiting(&self) -> bool;

    /// The song step playing, while the song plays.
    fn playhead(&self) -> Option<u32>;

    /// Which lanes and racks are muted and soloed by hand.
    fn flags(&self) -> &LiveFlags;

    /// What the song names that was not read when it was opened, which it is played
    /// without.
    fn unread(&self) -> &[Unread];
}

/// Change the authored song.
pub trait Author: Read {
    /// One revision and one undo entry. It lands at once, beneath any open trial.
    fn commit(&mut self, change: Change) -> Result<Committed, Rejected>;

    /// Begins a change that is heard and seen but is not yet part of the song: a
    /// drag, a held nudge, a browsed preset.
    fn open_trial(&mut self) -> Trial;

    /// Replaces what the trial proposes.
    fn propose(&mut self, trial: &Trial, change: Change) -> Result<(), Rejected>;

    /// Accepts the proposal as one revision and one undo entry. A trial that proposed
    /// nothing records nothing.
    fn keep(&mut self, trial: Trial) -> Result<Option<Committed>, Rejected>;

    /// Takes the proposal away. Nothing is recorded.
    fn cancel(&mut self, trial: Trial);
}

/// Put a hand on a control.
///
/// The session decides, by the parameter's precedence, whether the hand rides a live
/// value over what drives the control or writes the value into the song. The caller
/// never chooses.
pub trait Adjust {
    fn grab(&mut self, address: Address) -> Hand;

    /// Moves the control to a place from nothing to one along its dial.
    fn turn(&mut self, hand: &Hand, normalized: f32) -> Result<(), Rejected>;

    /// A written value becomes one revision. A ride stays where it was left.
    fn let_go(&mut self, hand: Hand) -> Result<Option<Committed>, Rejected>;

    /// As if the hand had never touched it.
    fn withdraw(&mut self, hand: Hand);

    /// One movement with no hold: a knob message, a typed value, a reset.
    fn set(&mut self, address: Address, normalized: f32) -> Result<Option<Committed>, Rejected>;
}

/// A hand on one control, from [`Adjust::grab`] until it lets go or is withdrawn.
#[must_use = "let go of the control or withdraw the hand"]
pub struct Hand {
    pub(crate) address: Address,
    pub(crate) grip: Grip,
}

impl Hand {
    pub fn address(&self) -> Address {
        self.address
    }
}

pub(crate) enum Grip {
    /// The value is written into the song when the hand lets go.
    Writing(Trial),
    /// The value is held over whatever drives the control.
    Riding,
}

/// Say what a controller message means under the active profile and the learned
/// mappings. Which control a knob that follows focus lands on is for the workspace to
/// say.
pub trait Surface {
    fn meaning(&self, event: &ControllerEvent) -> Meaning;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Meaning {
    /// Learned to one parameter.
    Param {
        address: Address,
        normalized: f32,
    },
    /// One of the knobs that follow focus, counted from 0.
    Focused {
        slot: u8,
        normalized: f32,
    },
    Note {
        note: MidiNote,
        velocity: U7,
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
    /// Carries on from this step of the song.
    fn seek(&mut self, song_step: u32);
}

/// Play the song by hand: launches and live flags, outside the song's history.
pub trait Perform {
    /// Has a lane play `launch` in the place of what is written for it.
    fn launch(&mut self, lane: LaneId, launch: Launch);
    fn mute(&mut self, strip: StripRef, muted: bool);
    fn solo(&mut self, rack: RackId, soloed: bool);
}

/// Sound something for itself, apart from the song.
pub trait Audition {
    /// Presses a key on a rack's instrument until [`Audition::release`].
    fn press(&mut self, rack: RackId, note: MidiNote, velocity: U7);
    fn release(&mut self, rack: RackId, note: MidiNote);
    /// Lets go of every key and ends whatever is being tried out.
    fn silence(&mut self);
}

/// Replace or keep the song.
pub trait Files {
    /// Opens the song kept at `path` as a new document, with a history of its own.
    fn open(&mut self, path: &Path) -> Result<(), FileError>;
    fn save(&mut self) -> Result<(), FileError>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum FileError {
    /// The song has never been given a place to be kept.
    Untitled,
    Store(StoreError),
}
