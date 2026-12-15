//! What an instrument chunk says of a sample: `inst` in a WAV, `INST` in an AIFF. Each
//! gives the key a sample was recorded at, how far off it in cents, and the keys and
//! velocities it plays on, which are the metadata's; `inst` gives a gain besides, which
//! is the file's. The first that says anything of the sample is the sample's, and any
//! other is the file's.

use super::Changed;
use crate::riff::{self, Chunk, Pieces};
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::{KeyRange, MidiVelocities};
use cadence_sound::sample::{SampleMetadata, Tuning};
use std::ops::Range;

/// The key `inst` gives for a sample that states none.
pub(super) const NO_KEY: u8 = 0xFF;

/// The bytes of what `inst` says: a key, how far off it, a gain, the lowest and highest
/// key, and the softest and hardest velocity.
const SAID: usize = 7;

/// An `inst` that says nothing and holds nothing else: no key, nothing off it, no gain,
/// and every key and every velocity.
const BLANK: [u8; SAID] = [NO_KEY, 0, 0, 0, 127, 0, 127];

/// The most bytes an `inst` chunk takes in a WAV that has nothing of its own in one.
pub(super) const MOST_BYTES: usize = riff::chunk_bytes(SAID);

/// What an instrument chunk says of a sample. Any of it may be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Instrument {
    root: Option<u8>,
    fine: Option<i8>,
    keys: Option<KeyRange>,
    velocities: Option<MidiVelocities>,
}

impl Instrument {
    /// What a chunk says of a sample: the key it was recorded at, how far off it, and
    /// when it gives them, the lowest and highest key and the softest and hardest
    /// velocity it plays on.
    ///
    /// A key past the top is none, and how far off it is then said only when it is not
    /// nothing. The four bytes of the ranges all left at zero say nothing of either;
    /// otherwise keys or velocities out of order, every key and every velocity are none,
    /// and the bottom key alone is that key.
    pub(crate) fn new(key: u8, fine: i8, ranges: Option<[u8; 4]>) -> Self {
        let keyed = key <= MidiNote::HIGHEST.get();
        let root = keyed.then_some(key);
        let fine = (keyed || fine != 0).then_some(fine);
        let Some([low, high, soft, hard]) = ranges.filter(|ranges| *ranges != [0; 4]) else {
            return Self {
                root,
                fine,
                ..Self::default()
            };
        };
        let keys = KeyRange::new(low, high).filter(|keys| *keys != KeyRange::ALL);
        let every = |velocities: &MidiVelocities| (velocities.low(), velocities.high()) == (0, 127);
        let velocities = MidiVelocities::new(soft, hard).filter(|velocities| !every(velocities));
        Self {
            root,
            fine,
            keys,
            velocities,
        }
    }

    /// What a WAV's `inst` says, when it is long enough to give a key.
    pub(super) fn riff(body: &[u8]) -> Option<Self> {
        let [key, fine, ..] = *body else {
            return None;
        };
        let ranges = body.get(3..SAID).and_then(|ranges| ranges.try_into().ok());
        Some(Self::new(key, fine as i8, ranges))
    }

    /// Whether it says anything of the sample.
    pub(crate) fn says(self) -> bool {
        self != Self::default()
    }

    pub(super) fn root(self) -> Option<u8> {
        self.root
    }

    pub(super) fn fine(self) -> Option<i8> {
        self.fine
    }

    pub(super) fn keys(self) -> Option<KeyRange> {
        self.keys
    }

    pub(super) fn velocities(self) -> Option<MidiVelocities> {
        self.velocities
    }
}

/// Whether a chunk's body is an `inst` that says anything of the sample.
pub(super) fn says(body: &[u8]) -> bool {
    Instrument::riff(body).is_some_and(Instrument::says)
}

/// The sample's `inst` as it is to be written: the bytes it says what it says in, and
/// where in the file the bytes after them are.
pub(super) struct Restated {
    said: Vec<u8>,
    past: Range<usize>,
}

impl Restated {
    /// The sample's `inst`, `file` the one the file has, restated to state this where it
    /// is `changed`. One the file does not have states all of it.
    ///
    /// Its tuning is written as the key and whole cents; its keys and velocities are
    /// written together, those that are none as every key and every velocity. Its gain
    /// and what follows what it says stay as they were, and one too short to give keys and
    /// velocities is made long enough to, with no gain where it gave none.
    pub fn new(file: Option<&Chunk<'_>>, stated: &SampleMetadata, changed: Changed) -> Self {
        let (mut said, past) = match file {
            Some(chunk) => {
                let held = chunk.body.len().min(SAID);
                let range = chunk.body_range();
                let said = chunk.body.get(..held).unwrap_or_default().to_vec();
                (said, range.start + held..range.end)
            }
            None => (BLANK.to_vec(), 0..0),
        };
        let all = file.is_none();
        if changed.tuning || all {
            let (key, cents) = said_tuning(stated.tuning);
            if let Some([at_key, at_cents]) = said.get_mut(..2) {
                (*at_key, *at_cents) = (key, cents as u8);
            }
        }
        if changed.keys || changed.velocities || all {
            let keys = stated.keys.unwrap_or(KeyRange::ALL);
            let velocities = stated.velocities.map_or((0, 127), |v| (v.low(), v.high()));
            said.resize(SAID, 0);
            let ranges = [keys.low(), keys.high(), velocities.0, velocities.1];
            if let Some(at) = said.get_mut(3..SAID) {
                at.copy_from_slice(&ranges);
            }
        }
        Self { said, past }
    }

    /// Whether it says anything of the sample.
    pub fn says(&self) -> bool {
        Instrument::riff(&self.said).is_some_and(Instrument::says)
    }

    /// Whether it says nothing and holds nothing else, so is not written.
    pub fn blank(&self) -> bool {
        self.said == BLANK && self.past.is_empty()
    }

    /// Its body.
    pub fn body(&self) -> Pieces {
        let mut body = Pieces::default();
        body.make(&self.said);
        body.keep(self.past.clone());
        body
    }
}

/// A tuning as `inst` gives it: its key, or none, and how far off it in whole cents.
fn said_tuning(tuning: Tuning) -> (u8, i8) {
    let key = tuning.key().map_or(NO_KEY, MidiNote::get);
    let most = Tuning::MOST_CENTS;
    (key, tuning.cents().round().clamp(-most, most) as i8)
}
