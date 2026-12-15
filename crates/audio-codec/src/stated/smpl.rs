//! A `smpl` chunk: what a sampler is told of a sample. The key it was recorded at, how
//! far above it, and the first loop, when that is one a sampler here plays, are the
//! metadata's. The maker's fields, the timecode, any other loop, and what follows the
//! loops it declares are the file's. The first `smpl` that says anything of the sample
//! is the sample's, and any other is the file's.

use super::{Changed, Fresh, SEMITONE};
use crate::riff::{self, le_u32, Chunk, Pieces};
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_notation::note::MidiNote;
use cadence_sound::sample::{Loop, SampleMetadata, Tuning};
use std::ops::Range;

/// The bytes before the loops.
const HEADER: usize = 36;

/// The bytes of one loop.
const LOOP: usize = 24;

/// The key a `smpl` gives for a sample that states none: no key a sampler plays.
const NO_KEY: u32 = u32::MAX;

/// The most bytes a `smpl` chunk takes in a WAV that has nothing of its own in one: its
/// header and the sample's loop.
pub(super) const MOST_BYTES: usize = riff::chunk_bytes(HEADER + LOOP);

/// A `smpl` chunk taken apart.
pub(super) struct Smpl<'a> {
    header: [u8; HEADER],
    /// Its loops, as many as it declares and holds.
    loops: &'a [[u8; LOOP]],
}

impl<'a> Smpl<'a> {
    /// A chunk's body taken apart, when it is long enough to say anything.
    pub fn parse(body: &'a [u8]) -> Option<Self> {
        let header: [u8; HEADER] = body.get(..HEADER)?.try_into().ok()?;
        let after = body.get(HEADER..).unwrap_or_default();
        let declared = le_u32(&header, 28).unwrap_or(0) as usize;
        let (loops, _) = after.as_chunks::<LOOP>();
        let loops = loops.get(..declared.min(loops.len())).unwrap_or_default();
        Some(Self { header, loops })
    }

    /// The key it gives, when that is a key, and how far above it the sample is.
    pub fn unity(&self) -> Option<(u8, u32)> {
        unity(&self.header)
    }

    /// The sample's loop: the first the chunk gives, when it is one a sampler here plays.
    pub fn looped(&self) -> Option<Loop> {
        self.loops.first().and_then(played)
    }

    /// Whether it says anything of the sample: a key, or a loop a sampler here plays.
    pub fn says(&self) -> bool {
        self.unity().is_some() || self.looped().is_some()
    }
}

/// Whether a chunk's body is a `smpl` that says anything of the sample.
pub(super) fn says(body: &[u8]) -> bool {
    Smpl::parse(body).is_some_and(|smpl| smpl.says())
}

/// The header of a chunk that says nothing yet, of a sample at a sample rate: its sample
/// period, and no key.
fn blank(sample_rate: u32) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    let period = (1_000_000_000_u64 / u64::from(sample_rate.max(1))) as u32;
    header[8..12].copy_from_slice(&period.to_le_bytes());
    header[12..16].copy_from_slice(&NO_KEY.to_le_bytes());
    header
}

/// The key a header gives, when that is a key, and how far above it the sample is.
fn unity(header: &[u8; HEADER]) -> Option<(u8, u32)> {
    let key = le_u32(header, 12).and_then(|key| u8::try_from(key).ok())?;
    let above = le_u32(header, 16).unwrap_or(0);
    (key <= MidiNote::HIGHEST.get()).then_some((key, above))
}

/// The sample's `smpl` as it is to be written: its header and, when the sample's loop is
/// written anew, that loop, then where in the file the loops it keeps are and what
/// follows them.
pub(super) struct Restated {
    header: [u8; HEADER],
    looped: Option<[u8; LOOP]>,
    /// The first of the file's loops it keeps, if any.
    first_kept: Option<[u8; LOOP]>,
    kept: Range<usize>,
    rest: Range<usize>,
    blank: [u8; HEADER],
}

impl Restated {
    /// The sample's `smpl`, `file` the one the file has, restated to state this of a
    /// sample at a sample rate where it is `changed`. One the file does not have states
    /// all of it.
    ///
    /// A loop stated takes the place of the sample's loop, keeping its identity, how
    /// finely it ends and how many times it plays, or comes before the file's loops when
    /// the first of them is not one a sampler here plays, under an identity from `fresh`.
    /// With none stated, the sample's loop goes, and so does each loop after it that
    /// would then be read as the sample's; the first that would not stays, with every
    /// loop after it. A chunk whose loops change declares those it holds.
    pub fn new(
        file: Option<&Chunk<'_>>,
        sample_rate: u32,
        stated: &SampleMetadata,
        changed: Changed,
        fresh: &mut Fresh<'_>,
    ) -> Self {
        let given = file.and_then(|chunk| Some((Smpl::parse(chunk.body)?, chunk.at)));
        let (mut header, loops, at) = match &given {
            Some((smpl, at)) => (smpl.header, smpl.loops, at + HEADER),
            None => (blank(sample_rate), &[][..], 0),
        };
        let end = file.map_or(0, |chunk| chunk.body_range().end);
        let all = given.is_none();
        if changed.tuning || all {
            let (key, above) = said_tuning(stated.tuning);
            header[12..16].copy_from_slice(&key.to_le_bytes());
            header[16..20].copy_from_slice(&above.to_le_bytes());
        }

        let (mut looped, mut kept) = (None, loops);
        if changed.looped || all {
            match stated.looped {
                Some(stated) => {
                    let (mut first, theirs) = match loops.split_first() {
                        Some((first, theirs)) if played(first).is_some() => (*first, theirs),
                        _ => {
                            let mut new = [0; LOOP];
                            new[0..4].copy_from_slice(&fresh.next().to_le_bytes());
                            (new, loops)
                        }
                    };
                    // A loop is never off.
                    let kind: u32 = match stated.mode() {
                        SampleLoopMode::Forward | SampleLoopMode::Off => 0,
                        SampleLoopMode::PingPong => 1,
                    };
                    // The chunk gives the last frame of the loop.
                    let last = stated.end().saturating_sub(1);
                    first[4..8].copy_from_slice(&kind.to_le_bytes());
                    first[8..12].copy_from_slice(&(stated.start() as u32).to_le_bytes());
                    first[12..16].copy_from_slice(&(last as u32).to_le_bytes());
                    (looped, kept) = (Some(first), theirs);
                }
                None => {
                    while let Some((_, after)) = kept
                        .split_first()
                        .filter(|(first, _)| played(first).is_some())
                    {
                        kept = after;
                    }
                }
            }
            let declared = usize::from(looped.is_some()) + kept.len();
            header[28..32].copy_from_slice(&(declared as u32).to_le_bytes());
        }
        let loops_end = at + loops.len() * LOOP;
        Self {
            header,
            looped,
            first_kept: kept.first().copied(),
            kept: loops_end - kept.len() * LOOP..loops_end,
            rest: if all { 0..0 } else { loops_end..end },
            blank: blank(sample_rate),
        }
    }

    /// Whether it says anything of the sample.
    pub fn says(&self) -> bool {
        let first = self.looped.or(self.first_kept);
        unity(&self.header).is_some() || first.as_ref().and_then(played).is_some()
    }

    /// Whether it says nothing and holds nothing that a new one would not, so is not
    /// written.
    pub fn blank(&self) -> bool {
        let none = self.looped.is_none() && self.kept.is_empty() && self.rest.is_empty();
        none && self.header == self.blank
    }

    /// Its body.
    pub fn body(&self) -> Pieces {
        let mut body = Pieces::default();
        body.make(&self.header);
        body.make(self.looped.as_ref().map_or(&[][..], |looped| &looped[..]));
        body.keep(self.kept.clone());
        body.keep(self.rest.clone());
        body
    }
}

/// The identities a `smpl` chunk gives its loops, every one it holds, declared or not.
pub(super) fn identities(body: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let (slots, _) = body.get(HEADER..).unwrap_or_default().as_chunks::<LOOP>();
    slots.iter().filter_map(|slot| le_u32(slot, 0))
}

/// A loop as a sampler here plays it, when it goes a way one does and is a loop.
fn played(bytes: &[u8; LOOP]) -> Option<Loop> {
    let mode = match le_u32(bytes, 4)? {
        0 => SampleLoopMode::Forward,
        1 => SampleLoopMode::PingPong,
        _ => return None,
    };
    // The chunk gives the last frame of the loop.
    let (start, last) = (le_u32(bytes, 8)? as usize, le_u32(bytes, 12)? as usize);
    Loop::new(mode, start, last.saturating_add(1))
}

/// A tuning as `smpl` gives it: a key, and how far above it in parts of a semitone. A
/// pitch below its key is given as above the key beneath; one below the lowest key, which
/// has none beneath it, as that key, and `inst` says how far below it.
fn said_tuning(tuning: Tuning) -> (u32, u32) {
    let Some(key) = tuning.key().map(MidiNote::get) else {
        return (NO_KEY, 0);
    };
    let cents = f64::from(tuning.cents());
    let (key, above) = match key.checked_sub(1) {
        Some(below) if cents < 0.0 => (below, cents + 100.0),
        _ => (key, cents.max(0.0)),
    };
    let parts = (above / 100.0 * SEMITONE).round();
    // A pitch a part short of a key is that key.
    match parts >= SEMITONE {
        true => (u32::from(key) + 1, 0),
        false => (u32::from(key), parts as u32),
    }
}
