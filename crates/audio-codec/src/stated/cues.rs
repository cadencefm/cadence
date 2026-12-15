//! A sample's slices as a WAV gives them: a cue point at each (`cue `), and what is noted
//! of a cue point in a `LIST` of the kind `adtl`, of which a label (`labl`) is the
//! slice's.
//!
//! A file may give more cue points than a sample holds slices. Of those read, a sample
//! holds the earliest inside its audio, as many as it may have; every other cue point is
//! the file's, with its label.

use crate::riff::{self, le_u32, Chunk, Chunks};
use cadence_dsp::slice::MAX_SAMPLE_SLICES;
use cadence_sound::sample::{SampleMetadata, SliceLabel, MAX_SLICE_LABEL_CHARS};
use std::collections::{HashMap, HashSet};

/// The most cue points, or markers, read from one chunk.
pub(crate) const MOST_CUES: usize = 4_096;

/// The bytes of one cue point.
const CUE: usize = 24;

/// The most bytes a slice's label takes as a `labl` note: the cue point it is for, its
/// text, and the NUL that ends it.
const MOST_LABEL: usize = riff::chunk_bytes(4 + MAX_SLICE_LABEL_CHARS * char::MAX_LEN_UTF8 + 1);

/// The most bytes a sample's slices take in a WAV that has nothing of its own in its
/// `cue ` and `adtl` chunks: a cue point for each, and a `LIST` of their labels.
pub(super) const MOST_BYTES: usize = riff::chunk_bytes(4 + MAX_SAMPLE_SLICES * CUE)
    + riff::chunk_bytes(4 + MAX_SAMPLE_SLICES * MOST_LABEL);

/// One cue point: its identity, the frame it is at, and its bytes.
#[derive(Clone, Copy)]
pub(super) struct Cue<'a> {
    pub id: u32,
    pub frame: usize,
    bytes: &'a [u8; CUE],
}

/// The cue points a `cue ` chunk gives, as many as it declares and holds.
pub(super) fn read(body: &[u8]) -> impl Iterator<Item = Cue<'_>> {
    let declared = le_u32(body, 0).unwrap_or(0) as usize;
    let (points, _) = body.get(4..).unwrap_or_default().as_chunks::<CUE>();
    points.iter().take(declared).filter_map(|bytes| {
        let (id, position, offset) = (le_u32(bytes, 0)?, le_u32(bytes, 4)?, le_u32(bytes, 20)?);
        // Where it is in the data, or else where it is in the play order.
        let frame = if offset > 0 || position == 0 {
            offset
        } else {
            position
        };
        let frame = frame as usize;
        Some(Cue { id, frame, bytes })
    })
}

/// Whether a `LIST` chunk's body is an `adtl` list.
pub(super) fn is_adtl(list: &[u8]) -> bool {
    list.starts_with(b"adtl")
}

/// The labels an `adtl` list gives: the cue point each is for, and its text up to its
/// end or its first NUL.
pub(super) fn labels(list: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let notes = Chunks::after(list, 4).filter(|note| &note.id == b"labl");
    notes.filter_map(|note| {
        let id = le_u32(note.body, 0)?;
        let text = &note.body[4..];
        Some((id, text.split(|byte| *byte == 0).next().unwrap_or(text)))
    })
}

/// A sample's slices as cue points, in place of those its slices were read from.
///
/// A slice at a frame where the file has a cue point is that cue point, with its identity
/// and all its bytes; any other is a new one, under an identity none of the file's kept
/// has. Any other cue point at a frame a slice is at, or was read at, goes. Every other
/// cue point is the file's, and follows the slices' as it was.
pub(super) struct Restated<'a, 's> {
    /// Each slice's cue point, in order, with the slice's label.
    slices: Vec<(u32, [u8; CUE], Option<&'s SliceLabel>)>,
    /// The file's own cue points, in the order it gives them.
    own: Vec<Cue<'a>>,
    /// The identities of the file's own cue points.
    owned: HashSet<u32>,
    /// The identities of the file's cue points that are kept: its own and the slices'.
    kept: HashSet<u32>,
}

impl<'a, 's> Restated<'a, 's> {
    /// `given` are the file's cue points, `was` what the file was read as stating of its
    /// sample, and `stated` what it is to state.
    pub fn new(
        given: impl Iterator<Item = Cue<'a>>,
        was: &SampleMetadata,
        stated: &'s SampleMetadata,
    ) -> Self {
        let read: HashSet<usize> = was.slices.iter().map(|slice| slice.frame).collect();
        let mut at: HashMap<usize, Option<Cue<'a>>> = stated
            .slices
            .iter()
            .map(|slice| (slice.frame, None))
            .collect();
        let mut own = Vec::new();
        for cue in given {
            match at.get_mut(&cue.frame) {
                Some(found @ None) => *found = Some(cue),
                Some(Some(_)) => {}
                None if read.contains(&cue.frame) => {}
                None => own.push(cue),
            }
        }
        let owned: HashSet<u32> = own.iter().map(|cue| cue.id).collect();
        let mut kept = owned.clone();
        kept.extend(at.values().flatten().map(|cue| cue.id));

        let mut fresh = (1_u32..).filter(|id| !kept.contains(id));
        let mut point = |frame: usize| match at.get(&frame).copied().flatten() {
            Some(cue) => (cue.id, *cue.bytes),
            None => {
                let id = fresh.next().unwrap_or(u32::MAX);
                let frame = frame.min(u32::MAX as usize) as u32;
                let mut bytes = [0; CUE];
                bytes[0..4].copy_from_slice(&id.to_le_bytes());
                bytes[4..8].copy_from_slice(&frame.to_le_bytes());
                bytes[8..12].copy_from_slice(b"data");
                bytes[20..24].copy_from_slice(&frame.to_le_bytes());
                (id, bytes)
            }
        };
        let slices = stated
            .slices
            .iter()
            .map(|slice| {
                let (id, bytes) = point(slice.frame);
                (id, bytes, slice.label.as_ref())
            })
            .collect();
        Self {
            slices,
            own,
            owned,
            kept,
        }
    }

    /// The body of the `cue ` chunk, when there is a cue point.
    pub fn chunk(&self) -> Option<Vec<u8>> {
        let count = self.slices.len() + self.own.len();
        if count == 0 {
            return None;
        }
        let mut body = Vec::with_capacity(4 + count * CUE);
        body.extend_from_slice(&(count as u32).to_le_bytes());
        for (_, bytes, _) in &self.slices {
            body.extend_from_slice(bytes);
        }
        for cue in &self.own {
            body.extend_from_slice(cue.bytes);
        }
        Some(body)
    }

    /// The labels of the slices that have one, as `labl` notes.
    pub fn labels(&self) -> Vec<u8> {
        let mut notes = Vec::new();
        for (id, _, label) in &self.slices {
            if let Some(label) = label {
                let text = [&id.to_le_bytes()[..], label.as_str().as_bytes(), &[0]].concat();
                riff::write(&mut notes, b"labl", &text);
            }
        }
        notes
    }

    /// An `adtl` list's body restated: these labels, then what it notes of the cue points
    /// that are kept, and whatever else it holds. None when that is nothing.
    pub fn list(&self, list: &[u8], labels: &[u8]) -> Option<Vec<u8>> {
        let mut body = b"adtl".to_vec();
        body.extend_from_slice(labels);
        for note in Chunks::after(list, 4).filter(|note| self.keeps(note)) {
            riff::write(&mut body, &note.id, note.body);
        }
        (body.len() > 4).then_some(body)
    }

    /// Whether a note in an `adtl` list stays: a label of one of the file's own cue
    /// points does, where a slice's is the slice's, and a note, a text or a file about a
    /// cue point stays while the cue point does.
    fn keeps(&self, note: &Chunk<'_>) -> bool {
        let about = |cues: &HashSet<u32>| le_u32(note.body, 0).is_some_and(|id| cues.contains(&id));
        match &note.id {
            b"labl" => about(&self.owned),
            b"note" | b"ltxt" | b"file" => about(&self.kept),
            _ => true,
        }
    }
}
