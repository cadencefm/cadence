//! What an AIFF states about its sample, read from its chunks: the key it was recorded
//! at, how far off it, and the keys and velocities it plays on (`INST`); its loop, which
//! `INST` gives as two of the markers in `MARK`; and its slices, which are the other
//! markers, labelled with their names.

use crate::riff::{be_u16, be_u32, Chunk};
use crate::stated::inst::Instrument;
use crate::stated::Gathered;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_sound::sample::{Loop, SampleMetadata};

/// One marker: its identity, the frame it comes before, and its name.
struct Marker<'a> {
    id: u16,
    position: u32,
    name: &'a [u8],
}

/// A loop as `INST` gives it: how it goes, and the markers it begins and ends at.
struct Looping {
    mode: u16,
    begins: u16,
    ends: u16,
}

impl Looping {
    /// How a sampler here plays it, when it plays it at all.
    fn mode(&self) -> Option<SampleLoopMode> {
        match self.mode {
            1 => Some(SampleLoopMode::Forward),
            2 => Some(SampleLoopMode::PingPong),
            _ => None,
        }
    }
}

/// What an `INST` chunk says: what an instrument chunk says, and its two loops.
struct Inst {
    said: Instrument,
    sustain: Option<Looping>,
    release: Option<Looping>,
}

impl Inst {
    /// What a chunk's body says, when it is long enough to give a key.
    fn parse(body: &[u8]) -> Option<Self> {
        let [key, fine, ..] = *body else {
            return None;
        };
        let ranges = body.get(2..6).and_then(|ranges| ranges.try_into().ok());
        Some(Self {
            said: Instrument::new(key, fine as i8, ranges),
            sustain: looping(body, 8),
            release: looping(body, 14),
        })
    }

    /// Whether it says anything of the sample: what an instrument chunk says, or a loop
    /// that goes a way a sampler here plays.
    fn says(&self) -> bool {
        self.said.says() || self.sustain.as_ref().and_then(Looping::mode).is_some()
    }
}

/// What an AIFF's chunks state about its sample. The first `INST` that says anything is
/// the sample's, as in a WAV. Its loops' markers are not slices, and of the other
/// markers the first [`crate::stated::cues::MOST_CUES`] the file gives are read, as cue
/// points are of a WAV.
pub(crate) fn read<'a>(chunks: impl Iterator<Item = Chunk<'a>> + Clone) -> SampleMetadata {
    let inst = chunks.clone().filter(|chunk| &chunk.id == b"INST");
    let inst = inst
        .filter_map(|chunk| Inst::parse(chunk.body))
        .find(Inst::says);
    let markers = || {
        let marks = chunks.clone().filter(|chunk| &chunk.id == b"MARK");
        marks.flat_map(|chunk| marks_of(chunk.body))
    };
    let mut gathered = Gathered::default();
    let mut at_loops = Vec::new();
    if let Some(inst) = &inst {
        gathered.instrument(inst.said);
        let position = |id: u16| {
            let marker = markers().find(|marker| marker.id == id);
            marker.map(|marker| marker.position as usize)
        };
        if let Some(sustain) = &inst.sustain {
            let ends = (
                sustain.mode(),
                position(sustain.begins),
                position(sustain.ends),
            );
            if let (Some(mode), Some(start), Some(end)) = ends {
                if let Some(looped) = Loop::new(mode, start, end) {
                    gathered.looped(looped);
                }
            }
        }
        // A marker a loop begins or ends at is not a slice.
        let loops = [&inst.sustain, &inst.release].into_iter().flatten();
        at_loops.extend(loops.flat_map(|looping| [looping.begins, looping.ends]));
    }
    for marker in markers().filter(|marker| !at_loops.contains(&marker.id)) {
        let id = u32::from(marker.id);
        if !gathered.cue(id, marker.position as usize) {
            break;
        }
        gathered.label(id, marker.name);
    }
    gathered.finish()
}

/// The markers a `MARK` chunk gives, as many as it declares and holds.
fn marks_of(body: &[u8]) -> impl Iterator<Item = Marker<'_>> {
    let declared = usize::from(be_u16(body, 0).unwrap_or(0));
    let mut at = 2;
    (0..declared).map_while(move |_| {
        let id = be_u16(body, at)?;
        let position = be_u32(body, at + 2)?;
        let length = usize::from(*body.get(at + 6)?);
        let name = body.get(at + 7..at + 7 + length)?;
        // A name is its length and its text, padded to an even count of bytes.
        let named = 1 + length;
        at += 6 + named + named % 2;
        Some(Marker { id, position, name })
    })
}

/// The loop `INST` gives at a place in its body, if all of it is there.
fn looping(body: &[u8], at: usize) -> Option<Looping> {
    Some(Looping {
        mode: be_u16(body, at)?,
        begins: be_u16(body, at + 2)?,
        ends: be_u16(body, at + 4)?,
    })
}
