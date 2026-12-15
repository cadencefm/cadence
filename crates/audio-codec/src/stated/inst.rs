//! What an instrument chunk says of a sample: `inst` in a WAV, `INST` in an AIFF. Each
//! gives the key a sample was recorded at, how far off it in cents, and the keys and
//! velocities it plays on, which are the metadata's; `inst` gives a gain besides, which
//! is the file's.

use crate::riff;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::{KeyRange, MidiVelocities};
use cadence_sound::sample::SampleMetadata;

/// The key `inst` gives for a sample that states none.
pub(super) const NO_KEY: u8 = 0xFF;

/// The bytes of what `inst` says: a key, how far off it, a gain, the lowest and highest
/// key, and the softest and hardest velocity.
const SAID: usize = 7;

/// The most bytes an `inst` chunk takes in a WAV that has nothing of its own in one.
pub(super) const MOST_BYTES: usize = riff::chunk_bytes(SAID);

/// What an instrument chunk says. Any of it may be missing.
#[derive(Clone, Copy, Debug, Default)]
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
    /// nothing. Keys or velocities out of order, every key and every velocity are none;
    /// so is nothing but the bottom key, which is a chunk left at zero, unless the
    /// sample was recorded there.
    pub(crate) fn new(key: u8, fine: i8, ranges: Option<[u8; 4]>) -> Self {
        let keyed = key <= MidiNote::HIGHEST.get();
        let root = keyed.then_some(key);
        let fine = (keyed || fine != 0).then_some(fine);
        let Some([low, high, soft, hard]) = ranges else {
            return Self {
                root,
                fine,
                ..Self::default()
            };
        };
        let unset = low == 0 && high == 0 && root.unwrap_or(MidiNote::MIDDLE_C.get()) > 0;
        let keys = KeyRange::new(low, high).filter(|keys| !unset && *keys != KeyRange::ALL);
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
        let ranges = body.get(3..7).and_then(|ranges| ranges.try_into().ok());
        Some(Self::new(key, fine as i8, ranges))
    }

    /// This, with what a later chunk says in place of what this says of the same.
    pub(super) fn then(self, later: Self) -> Self {
        Self {
            root: later.root.or(self.root),
            fine: later.fine.or(self.fine),
            keys: later.keys.or(self.keys),
            velocities: later.velocities.or(self.velocities),
        }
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

/// The body of an `inst` chunk that states this of a sample, keeping the gain and any
/// bytes past the seven of the one the file gives. None when it would say nothing.
pub(super) fn restated(file: Option<&[u8]>, stated: &SampleMetadata) -> Option<Vec<u8>> {
    let gain = file.and_then(|body| body.get(2)).copied().unwrap_or(0);
    let past = file.and_then(|body| body.get(SAID..)).unwrap_or_default();
    let root = stated.root.map(MidiNote::get);
    let fine = stated.fine.cents();
    let states = root.is_some() || fine != 0.0 || stated.keys.is_some();
    if !states && stated.velocities.is_none() && gain == 0 && past.is_empty() {
        return None;
    }
    let (key, cents) = nearest_key(root, fine);
    let keys = stated.keys.unwrap_or(KeyRange::ALL);
    let velocities = stated.velocities.map_or((0, 127), |v| (v.low(), v.high()));
    let said: [u8; SAID] = [
        key.unwrap_or(NO_KEY),
        cents as u8,
        gain,
        keys.low(),
        keys.high(),
        velocities.0,
        velocities.1,
    ];
    Some([&said[..], past].concat())
}

/// A key and how far off it, as `inst` gives them: the key it is nearest, and whole
/// cents no further than half a semitone either way. With no key there are only the
/// cents.
fn nearest_key(root: Option<u8>, fine: f32) -> (Option<u8>, i8) {
    let nearest = match root {
        Some(root) if fine > 50.0 && root < MidiNote::HIGHEST.get() => (root + 1, fine - 100.0),
        Some(root) if fine < -50.0 && root > 0 => (root - 1, fine + 100.0),
        _ => (root.unwrap_or(NO_KEY), fine),
    };
    let cents = nearest.1.round().clamp(-50.0, 50.0) as i8;
    (root.map(|_| nearest.0), cents)
}
