//! A sample's slices as a WAV gives them: a cue point at each (`cue `), and what is noted
//! of a cue point in a `LIST` of the kind `adtl`, of which a label (`labl`) is the
//! slice's.
//!
//! Of the cue points a file's `cue ` chunks declare, the first [`MOST_CUES`] are read. A
//! sample holds a slice at each of the earliest frames inside its audio that they are
//! at, as many as it may have. The first cue point read at the frame is the slice's, and
//! the slice is labelled as the first read there that has a label is. A cue point's label
//! is the first `labl` the file gives its identity that makes one.

use super::{label, Fresh, Ids};
use crate::riff::{self, le_u32, Chunk, Chunks, Pieces};
use cadence_dsp::slice::MAX_SAMPLE_SLICES;
use cadence_sound::sample::{SampleMetadata, SliceLabel, MAX_SLICE_LABEL_CHARS};
use std::ops::Range;

/// The most cue points, or markers, that may be slices, read from one file.
pub(crate) const MOST_CUES: usize = 4_096;

/// The bytes of one cue point.
const CUE: usize = 24;

/// The kinds of note in an `adtl` list that are about a cue point, which each begins
/// with the identity of.
const ABOUT_A_CUE: [&[u8; 4]; 4] = [b"labl", b"note", b"ltxt", b"file"];

/// The most bytes a slice's label takes as a `labl` note: the cue point it is for, its
/// text, and the NUL that ends it.
const MOST_LABEL: usize = riff::chunk_bytes(4 + MAX_SLICE_LABEL_CHARS * char::MAX_LEN_UTF8 + 1);

/// The most bytes a sample's slices take in a WAV that has nothing of its own in its
/// `cue ` and `adtl` chunks: a cue point for each, and a `LIST` of their labels.
pub(super) const MOST_BYTES: usize = riff::chunk_bytes(4 + MAX_SAMPLE_SLICES * CUE)
    + riff::chunk_bytes(4 + MAX_SAMPLE_SLICES * MOST_LABEL);

/// One cue point: its identity, the frame it is at, its bytes, and where they are among
/// the bytes of the file.
#[derive(Clone, Copy)]
pub(super) struct Cue<'a> {
    pub id: u32,
    pub frame: usize,
    bytes: &'a [u8; CUE],
    at: usize,
}

/// The cue points a `cue ` chunk declares, as many of those as it holds.
fn declared<'a>(chunk: &Chunk<'a>) -> impl Iterator<Item = Cue<'a>> + Clone {
    let declared = le_u32(chunk.body, 0).unwrap_or(0) as usize;
    let (points, _) = chunk.body.get(4..).unwrap_or_default().as_chunks::<CUE>();
    let first = chunk.at + 4;
    let points = points.iter().take(declared).enumerate();
    points.filter_map(move |(index, bytes)| {
        let (id, position, offset) = (le_u32(bytes, 0)?, le_u32(bytes, 4)?, le_u32(bytes, 20)?);
        // Where it is in the data, or else where it is in the play order.
        let frame = if offset > 0 || position == 0 {
            offset
        } else {
            position
        };
        let frame = frame as usize;
        let at = first + index * CUE;
        Some(Cue {
            id,
            frame,
            bytes,
            at,
        })
    })
}

/// The cue points every `cue ` chunk of a file declares, in order.
pub(super) fn all_declared<'a>(
    chunks: impl Iterator<Item = Chunk<'a>> + Clone,
) -> impl Iterator<Item = Cue<'a>> + Clone {
    let cues = chunks.filter(|chunk| &chunk.id == b"cue ");
    cues.flat_map(|chunk| declared(&chunk))
}

/// Where what a `cue ` chunk holds after the cue points it declares is among the bytes
/// of the file: points it does not declare, and whatever else. All of it, when it is too
/// short to declare any.
fn undeclared(chunk: &Chunk<'_>) -> Range<usize> {
    let body = chunk.body_range();
    let Some(points) = chunk.body.get(4..) else {
        return body;
    };
    let declared = le_u32(chunk.body, 0).unwrap_or(0) as usize;
    let (slots, _) = points.as_chunks::<CUE>();
    body.start + 4 + declared.min(slots.len()) * CUE..body.end
}

/// The identities of the cue points in some bytes, one to each whole cue point's room.
fn identities_in(points: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let (slots, _) = points.as_chunks::<CUE>();
    slots.iter().filter_map(|slot| le_u32(slot, 0))
}

/// Every identity a `cue ` chunk gives a cue point, declared or not.
pub(super) fn identities(body: &[u8]) -> impl Iterator<Item = u32> + '_ {
    identities_in(body.get(4..).unwrap_or_default())
}

/// Whether a `LIST` chunk's body is an `adtl` list.
pub(super) fn is_adtl(list: &[u8]) -> bool {
    list.starts_with(b"adtl")
}

/// The cue point a note in an `adtl` list is about, when it is a kind of note that is
/// about one.
fn about(note: &Chunk<'_>) -> Option<u32> {
    ABOUT_A_CUE
        .contains(&&note.id)
        .then(|| le_u32(note.body, 0))
        .flatten()
}

/// The identities of the cue points the notes of an `adtl` list are about.
pub(super) fn noted(list: &[u8]) -> impl Iterator<Item = u32> + '_ {
    Chunks::after(list, 4).filter_map(|note| about(&note))
}

/// The labels an `adtl` list gives, each the cue point it is for and its text.
pub(super) fn labels(list: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let notes = Chunks::after(list, 4).filter(|note| &note.id == b"labl");
    notes.filter_map(|note| Some((le_u32(note.body, 0)?, note.body.get(4..)?)))
}

/// A file's cue points and what is noted of them, restated to state a sample's slices.
///
/// Every slice's cue point is written first in the first `cue ` chunk, in the order of
/// the slices, and every slice's label first in the first `adtl` list, as a `labl` of its
/// cue point. A slice whose frame the file reads a cue point at has that cue point,
/// with all its bytes; it keeps the point's identity when no other cue point the file
/// holds has it, and is given one from `fresh` otherwise. A slice at a frame no cue point
/// read is at has a new one, under an identity from `fresh`.
///
/// Of the file's other cue points, the first read at the frame of a slice it states and
/// the sample does not goes. Every other stays, in its place, unless where it would then
/// be, it would be read inside the audio and either be read as a slice or give its label
/// to a slice that has none: it goes then. What follows the points a `cue ` chunk declares
/// stays.
///
/// A `labl` of a slice's cue point under its file's identity goes. What else is noted of
/// a cue point stays while a cue point written has its identity, and goes when none does;
/// a note about an identity no cue point of the file has, or of another kind, stays, as do
/// the bytes after a list's notes. A `cue ` chunk or an `adtl` list left with nothing
/// stays, holding nothing.
pub(super) struct Slicing<'s> {
    /// The slices' cue points, first to last.
    head: Vec<[u8; CUE]>,
    /// The labels of those that have one, by the identity of their cue point.
    labels: Vec<(u32, &'s SliceLabel)>,
    /// The places, among the cue points the file declares, of those not written where
    /// they are.
    gone: Vec<usize>,
    /// The identities of the slices' cue points that are as the file gives them.
    relabelled: Ids,
    /// The identities the file's cue points have that no cue point written has.
    unheld: Ids,
}

impl<'s> Slicing<'s> {
    /// `chunks` are a WAV's, of a sample of `frames` frames, which state `was` of it, and
    /// `stated` is what they are to state, inside the sample.
    pub fn new(
        chunks: Chunks<'_>,
        frames: usize,
        was: &SampleMetadata,
        stated: &'s SampleMetadata,
        fresh: &mut Fresh<'_>,
    ) -> Self {
        let wanted: Vec<usize> = stated.slices.iter().map(|slice| slice.frame).collect();
        let removed: Vec<usize> = (was.slices.iter())
            .map(|slice| slice.frame)
            .filter(|frame| wanted.binary_search(frame).is_err())
            .collect();

        // The first cue point read at each frame a slice is at, or was.
        let mut found: Vec<Option<(usize, Cue<'_>)>> = vec![None; wanted.len()];
        let mut lost: Vec<Option<usize>> = vec![None; removed.len()];
        for (place, cue) in all_declared(chunks.clone()).enumerate().take(MOST_CUES) {
            if let Ok(index) = wanted.binary_search(&cue.frame) {
                found
                    .get_mut(index)
                    .map(|found| found.get_or_insert((place, cue)));
            } else if let Ok(index) = removed.binary_search(&cue.frame) {
                lost.get_mut(index).map(|lost| lost.get_or_insert(place));
            }
        }
        let mut moved: Vec<usize> = found.iter().flatten().map(|(place, _)| *place).collect();
        moved.extend(lost.iter().flatten());
        moved.sort_unstable();

        // How many of the file's cue points have each identity a slice's had.
        let mut sharing: Vec<(u32, usize)> =
            found.iter().flatten().map(|(_, cue)| (cue.id, 0)).collect();
        sharing.sort_unstable();
        sharing.dedup();
        let mut before = Vec::new();
        for chunk in chunks.clone().filter(|chunk| &chunk.id == b"cue ") {
            for id in identities(chunk.body) {
                before.push(id);
                let index = sharing.binary_search_by_key(&id, |(id, _)| *id);
                if let Some((_, count)) = index.ok().and_then(|index| sharing.get_mut(index)) {
                    *count += 1;
                }
            }
        }
        let alone = |id: u32| {
            let index = sharing.binary_search_by_key(&id, |(id, _)| *id).ok();
            index.and_then(|index| sharing.get(index)) == Some(&(id, 1))
        };

        let mut head = Vec::with_capacity(wanted.len());
        let (mut named, mut relabelled) = (Vec::new(), Vec::new());
        for (slice, found) in stated.slices.iter().zip(&found) {
            let (mut bytes, id) = match found {
                Some((_, cue)) if alone(cue.id) => {
                    relabelled.push(cue.id);
                    (*cue.bytes, cue.id)
                }
                Some((_, cue)) => (*cue.bytes, fresh.next()),
                None => (point(slice.frame), fresh.next()),
            };
            bytes[0..4].copy_from_slice(&id.to_le_bytes());
            head.push(bytes);
            if let Some(label) = &slice.label {
                named.push((id, label));
            }
        }

        // The identities the file labels.
        let mut labelled = Vec::new();
        for chunk in chunks.clone() {
            if &chunk.id == b"LIST" && is_adtl(chunk.body) {
                let made = labels(chunk.body).filter(|(_, text)| label(text).is_some());
                labelled.extend(made.map(|(id, _)| id));
            }
        }
        let labelled = Ids::new(labelled);

        // Which of the file's cue points go: where one would be read inside the audio,
        // whether it would be a slice or give its label to one that has none.
        let last = wanted.last().copied();
        let misread = |cue: &Cue<'_>, read: bool| {
            let inside = read && cue.frame < frames;
            inside
                && match wanted.binary_search(&cue.frame) {
                    Err(_) => wanted.len() < MAX_SAMPLE_SLICES || last > Some(cue.frame),
                    Ok(index) => {
                        let unlabelled =
                            stated.slices.get(index).is_some_and(|s| s.label.is_none());
                        unlabelled && labelled.has(cue.id)
                    }
                }
        };
        let (mut gone, mut after) = (Vec::new(), Vec::new());
        let mut written = head.len();
        for (place, cue) in all_declared(chunks.clone()).enumerate() {
            if moved.binary_search(&place).is_ok() || misread(&cue, written < MOST_CUES) {
                gone.push(place);
            } else {
                after.push(cue.id);
                written += 1;
            }
        }
        for chunk in chunks.filter(|chunk| &chunk.id == b"cue ") {
            let range = undeclared(&chunk);
            let at = range.start.saturating_sub(chunk.at);
            after.extend(identities_in(chunk.body.get(at..).unwrap_or_default()));
        }
        after.extend(head.iter().filter_map(|bytes| le_u32(bytes, 0)));
        let after = Ids::new(after);
        let unheld = before.into_iter().filter(|id| !after.has(*id)).collect();

        Self {
            head,
            labels: named,
            gone,
            relabelled: Ids::new(relabelled),
            unheld: Ids::new(unheld),
        }
    }

    /// The body of one of the file's `cue ` chunks restated, or none when it is written as
    /// it was. `place` is where its first declared cue point is among those the file
    /// declares, and is moved past its last. The first of the file's `cue ` chunks begins
    /// with the slices' cue points.
    pub fn chunk(&self, chunk: &Chunk<'_>, place: &mut usize, first: bool) -> Option<Pieces> {
        let mut points = Pieces::default();
        let mut changed = first && !self.head.is_empty();
        let mut count: usize = 0;
        if first {
            for point in &self.head {
                points.make(point);
                count += 1;
            }
        }
        for cue in declared(chunk) {
            if self.gone.binary_search(place).is_ok() {
                changed = true;
            } else {
                points.keep(cue.at..cue.at + CUE);
                count += 1;
            }
            *place += 1;
        }
        if !changed {
            return None;
        }
        let mut body = Pieces::default();
        body.make(&(count as u32).to_le_bytes());
        body.append(points);
        body.keep(undeclared(chunk));
        Some(body)
    }

    /// The body of a `cue ` chunk of the slices, for a file that has none. None when
    /// there is no slice.
    pub fn new_chunk(&self) -> Option<Pieces> {
        let mut body = Pieces::default();
        body.make(&(self.head.len() as u32).to_le_bytes());
        self.head.iter().for_each(|point| body.make(point));
        (!self.head.is_empty()).then_some(body)
    }

    /// The labels of the slices that have one, as `labl` notes.
    fn label_notes(&self) -> Vec<u8> {
        let mut notes = Vec::new();
        for (id, label) in &self.labels {
            let text = [&id.to_le_bytes()[..], label.as_str().as_bytes(), &[0]].concat();
            riff::write(&mut notes, b"labl", &text);
        }
        notes
    }

    /// The body of one of the file's `adtl` lists restated, or none when it is written as
    /// it was: the slices' labels first, when it is the first, then each note it holds
    /// that stays, as it was, and the bytes after them.
    pub fn list(&self, list: &Chunk<'_>, first: bool) -> Option<Pieces> {
        let mut body = Pieces::default();
        body.keep(list.at..list.at + 4);
        let mut changed = first && !self.labels.is_empty();
        if first {
            body.make(&self.label_notes());
        }
        let mut notes = list.inner(4);
        for note in notes.by_ref() {
            let goes = about(&note).is_some_and(|id| {
                let relabelled = &note.id == b"labl" && self.relabelled.has(id);
                relabelled || self.unheld.has(id)
            });
            match goes {
                true => changed = true,
                false => body.copy(&note),
            }
        }
        body.keep(notes.rest());
        changed.then_some(body)
    }

    /// The body of an `adtl` list of the slices' labels, for a file that has none. None
    /// when no slice has a label.
    pub fn new_list(&self) -> Option<Pieces> {
        let mut body = Pieces::default();
        body.make(b"adtl");
        body.make(&self.label_notes());
        (!self.labels.is_empty()).then_some(body)
    }
}

/// The bytes of a new cue point at a frame of the data, its identity yet to be given.
fn point(frame: usize) -> [u8; CUE] {
    let frame = u32::try_from(frame).unwrap_or(u32::MAX);
    let mut bytes = [0; CUE];
    bytes[4..8].copy_from_slice(&frame.to_le_bytes());
    bytes[8..12].copy_from_slice(b"data");
    bytes[20..24].copy_from_slice(&frame.to_le_bytes());
    bytes
}
