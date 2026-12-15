//! What an AIFF states about its sample, read from its chunks: the key it was recorded
//! at, how far off it, and the keys and velocities it plays on (`INST`); its loop, which
//! `INST` gives as two of the markers in `MARK`; and its slices, which are the other
//! markers, labelled with their names.

use crate::riff::{be_u16, be_u32, Chunk};
use crate::stated::cues::MOST_CUES;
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

/// What an AIFF's chunks state about its sample. The first `INST` long enough to give a
/// key is the sample's, as in a WAV, and the first [`MOST_CUES`] markers the file gives
/// are read.
pub(crate) fn read<'a>(chunks: impl Iterator<Item = Chunk<'a>>) -> SampleMetadata {
    let mut instrument = None;
    let mut markers = Vec::new();
    for chunk in chunks {
        match &chunk.id {
            b"INST" if instrument.is_none() && chunk.body.len() >= 2 => {
                instrument = Some(chunk.body);
            }
            b"MARK" => {
                let room = MOST_CUES.saturating_sub(markers.len());
                markers.extend(marks(chunk.body).take(room));
            }
            _ => {}
        }
    }
    let mut gathered = Gathered::default();
    let body = instrument.unwrap_or_default();
    if let [key, fine, ..] = *body {
        let ranges = body.get(2..6).and_then(|ranges| ranges.try_into().ok());
        gathered.instrument(Instrument::new(key, fine as i8, ranges));
    }
    let (sustain, release) = (looping(body, 8), looping(body, 14));
    let position = |id: u16| {
        let marker = markers.iter().find(|marker| marker.id == id);
        marker.map(|marker| marker.position as usize)
    };
    let mode = |looping: &Looping| match looping.mode {
        1 => Some(SampleLoopMode::Forward),
        2 => Some(SampleLoopMode::PingPong),
        _ => None,
    };
    if let Some(looping) = &sustain {
        let ends = (
            mode(looping),
            position(looping.begins),
            position(looping.ends),
        );
        if let (Some(mode), Some(start), Some(end)) = ends {
            if let Some(looped) = Loop::new(mode, start, end) {
                gathered.looped(looped);
            }
        }
    }
    // A marker a loop begins or ends at is not a slice.
    let loops = [&sustain, &release].into_iter().flatten();
    let at_loops: Vec<u16> = loops
        .flat_map(|looping| [looping.begins, looping.ends])
        .collect();
    for marker in markers
        .iter()
        .filter(|marker| !at_loops.contains(&marker.id))
    {
        let id = u32::from(marker.id);
        gathered.cue(id, marker.position as usize);
        gathered.label(id, marker.name);
    }
    gathered.finish()
}

/// The markers a `MARK` chunk gives, as many as it declares and holds.
fn marks(body: &[u8]) -> impl Iterator<Item = Marker<'_>> {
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
