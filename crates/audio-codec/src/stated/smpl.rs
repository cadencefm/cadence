//! A `smpl` chunk: what a sampler is told of a sample. The key it was recorded at, how
//! far above it, and the first loop, when that is one a sampler here plays, are the
//! metadata's. The maker's fields, the timecode, any other loop, and what follows the
//! loops for the sampler that wrote them are the file's. The first `smpl` long enough to
//! say anything is the sample's, and any other is the file's.

use super::{Body, Changed, Fresh, SEMITONE};
use crate::riff::{self, le_u32};
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_notation::note::MidiNote;
use cadence_sound::sample::{Loop, SampleMetadata};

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
    /// What follows its loops.
    rest: &'a [u8],
}

impl<'a> Smpl<'a> {
    /// A chunk's body taken apart, when it is long enough to say anything.
    pub fn parse(body: &'a [u8]) -> Option<Self> {
        let header: [u8; HEADER] = body.get(..HEADER)?.try_into().ok()?;
        let after = body.get(HEADER..).unwrap_or_default();
        let declared = le_u32(&header, 28).unwrap_or(0) as usize;
        let (loops, _) = after.as_chunks::<LOOP>();
        let loops = loops.get(..declared.min(loops.len())).unwrap_or_default();
        let rest = after.get(loops.len() * LOOP..).unwrap_or_default();
        Some(Self {
            header,
            loops,
            rest,
        })
    }

    /// A chunk that says nothing yet, of a sample at a sample rate.
    fn blank(sample_rate: u32) -> Self {
        let mut header = [0; HEADER];
        let period = (1_000_000_000_u64 / u64::from(sample_rate.max(1))) as u32;
        header[8..12].copy_from_slice(&period.to_le_bytes());
        header[12..16].copy_from_slice(&NO_KEY.to_le_bytes());
        Self {
            header,
            loops: &[],
            rest: &[],
        }
    }

    /// The key it gives, when that is a key, and how far above it the sample is.
    pub fn unity(&self) -> Option<(u8, u32)> {
        let key = le_u32(&self.header, 12).and_then(|key| u8::try_from(key).ok())?;
        let above = le_u32(&self.header, 16).unwrap_or(0);
        (key <= MidiNote::HIGHEST.get()).then_some((key, above))
    }

    /// The sample's loop: the first the chunk gives, when it is one a sampler here plays.
    pub fn looped(&self) -> Option<Loop> {
        self.loops.first().and_then(played)
    }

    /// The body of the sample's `smpl` chunk, `file` when the file has one, restated to
    /// state this of a sample at a sample rate where it is `changed`, and keeping all
    /// else.
    ///
    /// A key that is not changed stays as it was, and a chunk the file did not have gives
    /// none. A loop stated takes the place of the sample's loop, or comes before the
    /// file's loops when the first of them is not one a sampler here plays, under an
    /// identity from `fresh`. With none stated, the sample's loop goes, and the file's
    /// other loops stay when `others` is true.
    pub fn restated(
        file: Option<&'a [u8]>,
        sample_rate: u32,
        stated: &SampleMetadata,
        changed: Changed,
        others: bool,
        fresh: &mut Fresh<'_>,
    ) -> Body {
        let given = file.and_then(Self::parse);
        let new = given.is_none();
        let Self {
            mut header,
            loops,
            rest,
        } = given.unwrap_or_else(|| Self::blank(sample_rate));
        if changed.tuning {
            let root = stated.root.map(MidiNote::get);
            let (key, above) = root.map_or((NO_KEY, 0), |root| unity(root, stated.fine.cents()));
            header[12..16].copy_from_slice(&key.to_le_bytes());
            header[16..20].copy_from_slice(&above.to_le_bytes());
        }

        let mut written = Vec::with_capacity((loops.len() + 1) * LOOP);
        if changed.looped || new {
            let (sample_loop, theirs) = match loops.split_first() {
                Some((first, theirs)) if played(first).is_some() => (Some(first), theirs),
                _ => (None, loops),
            };
            if let Some(looped) = stated.looped {
                let mut first = sample_loop.copied().unwrap_or_else(|| {
                    let mut new = [0; LOOP];
                    new[0..4].copy_from_slice(&fresh.next().to_le_bytes());
                    new
                });
                // A loop is never off.
                let kind: u32 = match looped.mode() {
                    SampleLoopMode::Forward | SampleLoopMode::Off => 0,
                    SampleLoopMode::PingPong => 1,
                };
                // The chunk gives the last frame of the loop.
                let last = looped.end().saturating_sub(1);
                first[4..8].copy_from_slice(&kind.to_le_bytes());
                first[8..12].copy_from_slice(&(looped.start() as u32).to_le_bytes());
                first[12..16].copy_from_slice(&(last as u32).to_le_bytes());
                written.extend_from_slice(&first);
            }
            if stated.looped.is_some() || others {
                written.extend_from_slice(theirs.as_flattened());
            }
            header[28..32].copy_from_slice(&((written.len() / LOOP) as u32).to_le_bytes());
        } else {
            written.extend_from_slice(loops.as_flattened());
        }

        // The maker's fields, the timecode, and how much the sampler keeps.
        let theirs = [&header[0..8], &header[20..28], &header[32..36]];
        let says = header[12..16] != NO_KEY.to_le_bytes()
            || header[16..20] != [0; 4]
            || !written.is_empty()
            || !rest.is_empty()
            || theirs.concat().iter().any(|byte| *byte != 0);
        Body {
            bytes: [&header[..], &written, rest].concat(),
            says,
        }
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

/// A key and how far off it, as `smpl` gives them: a key and how far above it.
fn unity(root: u8, fine: f32) -> (u32, u32) {
    let top = MidiNote::HIGHEST.get();
    let (key, above) = if fine < 0.0 {
        match root.checked_sub(1) {
            Some(below) => (below, fine + 100.0),
            None => (0, 0.0),
        }
    } else if fine >= 100.0 {
        match root < top {
            true => (root + 1, 0.0),
            false => (top, 100.0),
        }
    } else {
        (root, fine)
    };
    let parts = (f64::from(above) / 100.0 * SEMITONE).round();
    match (parts >= SEMITONE, key < top) {
        (true, true) => (u32::from(key + 1), 0),
        (true, false) => (u32::from(key), u32::MAX),
        (false, _) => (u32::from(key), parts.max(0.0) as u32),
    }
}
