//! A sample's slices as a WAV gives them: a cue point at each (`cue `), and what is noted
//! of a cue point in a `LIST` of the kind `adtl`, of which a label (`labl`) is the
//! slice's.

use crate::riff::{self, le_u32, Chunk, Chunks};
use cadence_sound::sample::{SampleMetadata, SliceLabel};
use std::collections::{HashMap, HashSet};

/// The most cue points, or markers, read from one chunk.
pub(crate) const MOST_CUES: usize = 4_096;

/// The bytes of one cue point.
const CUE: usize = 24;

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
    points
        .iter()
        .take(declared.min(MOST_CUES))
        .filter_map(|bytes| {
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

/// A sample's slices as cue points in place of those a file gives. A slice at a frame
/// where the file has a cue point is that cue point, with its identity and all its bytes;
/// any other is a new one, under an identity none of those kept has.
pub(super) struct Restated<'s> {
    /// Each slice's cue point, in order, with the slice's label.
    cues: Vec<(u32, [u8; CUE], Option<&'s SliceLabel>)>,
    /// The identities of the file's cue points that are kept.
    kept: HashSet<u32>,
}

impl<'s> Restated<'s> {
    pub fn new<'a>(given: impl Iterator<Item = Cue<'a>>, stated: &'s SampleMetadata) -> Self {
        let mut at: HashMap<usize, Cue<'a>> = HashMap::new();
        for cue in given {
            at.entry(cue.frame).or_insert(cue);
        }
        let mut kept = HashSet::new();
        let found: Vec<_> = stated
            .slices
            .iter()
            .map(|slice| {
                let cue = at.get(&slice.frame).copied();
                (cue.filter(|cue| kept.insert(cue.id)), slice)
            })
            .collect();
        let mut fresh = (1_u32..).filter(|id| !kept.contains(id));
        let mut point = |cue: Option<Cue<'_>>, frame: usize| match cue {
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
        let cues = found
            .into_iter()
            .map(|(cue, slice)| {
                let (id, bytes) = point(cue, slice.frame);
                (id, bytes, slice.label.as_ref())
            })
            .collect();
        Self { cues, kept }
    }

    /// The body of the `cue ` chunk, when there is a slice.
    pub fn chunk(&self) -> Option<Vec<u8>> {
        if self.cues.is_empty() {
            return None;
        }
        let mut body = (self.cues.len() as u32).to_le_bytes().to_vec();
        for (_, bytes, _) in &self.cues {
            body.extend_from_slice(bytes);
        }
        Some(body)
    }

    /// The labels of the slices that have one, as `labl` notes.
    pub fn labels(&self) -> Vec<u8> {
        let mut notes = Vec::new();
        for (id, _, label) in &self.cues {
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

    /// Whether a note in an `adtl` list stays: a label is the slice's, and a note, a text
    /// or a file about a cue point stays while the cue point does.
    fn keeps(&self, note: &Chunk<'_>) -> bool {
        match &note.id {
            b"labl" => false,
            b"note" | b"ltxt" | b"file" => {
                le_u32(note.body, 0).is_some_and(|id| self.kept.contains(&id))
            }
            _ => true,
        }
    }
}
