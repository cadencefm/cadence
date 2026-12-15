//! What holds at a place in the song: the song's settings, and over them those of the
//! instance the place is in.

use crate::address::Address;
use crate::arrangement::form::Placed;
use crate::arrangement::item::ContextMode;
use crate::arrangement::laid::Laid;
use crate::project::Parts;
use crate::song::Song;
use cadence_dsp::tempo::Bpm;
use cadence_id::{InstanceId, NodeId};
use cadence_music::key::Key;
use cadence_music::time::TimeSignature;

/// Whose settings are read: the song's alone, or an instance's over its section's over
/// the song's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scope<'a> {
    song: &'a Song,
    within: Option<Placed<'a>>,
}

impl<'a> Scope<'a> {
    /// The instance read, with its section, unless only the song is.
    pub fn within(&self) -> Option<Placed<'a>> {
        self.within
    }

    /// The key degree notes are read in.
    pub fn key(&self) -> &'a Key {
        let set = self.within.and_then(|placed| placed.key());
        set.unwrap_or(&self.song.key)
    }

    /// The meter bars are counted in.
    pub fn time_signature(&self) -> TimeSignature {
        let set = self.within.and_then(|placed| placed.time_signature());
        set.unwrap_or(self.song.time_signature)
    }

    /// The degree curve degree notes follow, and the song step it is read from: a
    /// section's or an instance's from the instance's first step, the song's from the
    /// song's.
    pub fn harmony(&self) -> Option<(NodeId, u32)> {
        let set = self.within.and_then(|placed| {
            let curve = placed.harmony()?;
            Some((curve, placed.start()))
        });
        set.or(self.song.harmony.map(|curve| (curve, 0)))
    }

    /// The tempo as written, before anything moves it.
    pub fn tempo(&self) -> Bpm {
        let set = self.within.and_then(|placed| placed.tempo());
        set.unwrap_or(self.song.tempo)
    }

    /// The swing as written, before a lane or an item sets its own.
    pub fn feel(&self) -> Option<f32> {
        let set = self.within.and_then(|placed| placed.feel());
        set.or(self.song.feel)
    }

    /// The node that stands in for `node` directly, which may be stood in for in turn,
    /// as [`Placed::stand_in`] gives it. The song stands nothing in.
    pub fn stand_in(&self, node: NodeId) -> Option<NodeId> {
        self.within.and_then(|placed| placed.stand_in(node))
    }

    /// The value a parameter is held at. The song holds none.
    pub fn pinned(&self, address: Address) -> Option<f32> {
        self.within.and_then(|placed| placed.pinned(address))
    }
}

impl<'a> Parts<'a> {
    fn scope(&self, within: Option<Placed<'a>>) -> Scope<'a> {
        let song = self.song;
        Scope { song, within }
    }

    /// What holds with only the song's settings read.
    pub fn song_scope(&self) -> Scope<'a> {
        self.scope(None)
    }

    /// What holds in one instance.
    pub fn scope_in(&self, instance: InstanceId) -> Option<Scope<'a>> {
        let placed = self.arrangement.placed(instance)?;
        Some(self.scope(Some(placed)))
    }

    /// What holds at a song step: in the instance it is in, or with the song's settings
    /// alone between instances.
    pub fn scope_at(&self, song_step: u64) -> Scope<'a> {
        self.scope(self.arrangement.placed_at(song_step))
    }

    /// What a laid item is played in at a song step, by where it reads the conductor:
    /// where each note sounds, in the instance it lies in, or in one it names.
    pub fn scope_of(&self, laid: &Laid<'a>, song_step: u64) -> Scope<'a> {
        let context = laid.item().play().map(|play| play.context);
        match context {
            Some(ContextMode::Own) => self.scope(laid.within()),
            Some(ContextMode::Instance(named)) => self
                .scope_in(named)
                .unwrap_or_else(|| self.scope_at(song_step)),
            Some(ContextMode::Follow) | None => self.scope_at(song_step),
        }
    }
}
