//! A sample's slices as a WAV gives them: a cue point at each (`cue `), and what is noted
//! of a cue point in a `LIST` of the kind `adtl`, of which a label (`labl`) is the
//! slice's.
//!
//! Of the cue points a file declares, the first [`MOST_CUES`] are read. A sample holds
//! a slice at each of the earliest frames inside its audio that they are at, as many as
//! it may have, read from the first cue point at the frame. Every other cue point is the
//! file's.

use super::{Fresh, Ids};
use crate::riff::{self, le_u32, Chunk, Chunks};
use cadence_dsp::slice::MAX_SAMPLE_SLICES;
use cadence_sound::sample::{SampleMetadata, SliceLabel, MAX_SLICE_LABEL_CHARS};
use std::collections::{HashMap, HashSet};

/// The most cue points, or markers, read from one file.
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

/// One cue point: its identity, the frame it is at, and its bytes.
#[derive(Clone, Copy)]
pub(super) struct Cue<'a> {
    pub id: u32,
    pub frame: usize,
    bytes: &'a [u8; CUE],
}

/// The cue points a `cue ` chunk declares, as many of those as it holds.
pub(super) fn declared(body: &[u8]) -> impl Iterator<Item = Cue<'_>> + Clone {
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

/// What a `cue ` chunk holds after the cue points it declares: points it does not
/// declare, and whatever else. All of it, when it is too short to declare any.
fn undeclared(body: &[u8]) -> &[u8] {
    let Some(points) = body.get(4..) else {
        return body;
    };
    let declared = le_u32(body, 0).unwrap_or(0) as usize;
    let (slots, _) = points.as_chunks::<CUE>();
    points
        .get(declared.min(slots.len()) * CUE..)
        .unwrap_or_default()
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

/// The declared cue points of every `cue ` chunk of a file, in order, each with its
/// place among them.
fn points(file: Chunks<'_>) -> impl Iterator<Item = (usize, Cue<'_>)> + Clone {
    let cues = file.filter(|chunk| &chunk.id == b"cue ");
    cues.flat_map(|chunk| declared(chunk.body)).enumerate()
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

/// The labels an `adtl` list gives: the cue point each is for, and its text up to its
/// end or its first NUL.
pub(super) fn labels(list: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let notes = Chunks::after(list, 4).filter(|note| &note.id == b"labl");
    notes.filter_map(|note| {
        let id = le_u32(note.body, 0)?;
        let text = note.body.get(4..).unwrap_or_default();
        Some((id, text.split(|byte| *byte == 0).next().unwrap_or(text)))
    })
}

/// What becomes of a cue point a file declares.
enum Fate {
    /// It is the slice at this place among the sample's.
    Slice(usize),
    /// It is at the frame of a slice the file states and the sample does not.
    Removed,
    /// It is the file's.
    Theirs,
}

/// One of a sample's slices as a cue point.
struct Point<'s> {
    id: u32,
    bytes: [u8; CUE],
    label: Option<&'s SliceLabel>,
    /// Whether it is one of the file's cue points, rather than a new one.
    found: bool,
}

/// A sample's slices as cue points, in place of those its slices were read from.
///
/// A slice is the first cue point read at its frame, with all its bytes, and any other
/// is a new one. Every other cue point read at a frame a slice was read at and is no
/// longer goes, with what is noted of it. Every other the file declares is the file's,
/// and stays as it was where `theirs` is true; it goes, with what is noted of it, where
/// it is false. The bytes a `cue ` chunk holds after the points it declares stay.
///
/// A slice keeps the identity of its cue point when no other cue point written has it,
/// and is given one from `fresh` when another has or when it is new. So every identity
/// a slice is written under is one cue point's alone, and a new one is one the file
/// gives nothing.
pub(super) struct Restated<'s> {
    slices: Vec<Point<'s>>,
    /// The slice that each of the file's cue points that is one is, by its place among
    /// those the file declares.
    places: HashMap<usize, usize>,
    /// The frames of the slices the file states and the sample does not.
    removed: HashSet<usize>,
    /// Whether the file's own cue points are kept.
    theirs: bool,
    /// The identities of the cue points written.
    written: Ids,
    /// The identities of the cue points the file declares.
    declared: Ids,
    /// The identities the slices are written under.
    ours: Ids,
}

impl<'s> Restated<'s> {
    /// `file` are a WAV's chunks, which state `was` of its sample, and `stated` is what
    /// they are to state.
    pub fn new(
        file: Chunks<'_>,
        was: &SampleMetadata,
        stated: &'s SampleMetadata,
        theirs: bool,
        fresh: &mut Fresh<'_>,
    ) -> Self {
        let at: HashMap<usize, usize> = (stated.slices.iter().enumerate())
            .map(|(index, slice)| (slice.frame, index))
            .collect();
        let removed = was.slices.iter().map(|slice| slice.frame);
        let removed = removed.filter(|frame| !at.contains_key(frame)).collect();
        let mut first = HashMap::new();
        for (place, cue) in points(file.clone()).take(MOST_CUES) {
            if let Some(index) = at.get(&cue.frame) {
                first.entry(*index).or_insert((place, cue));
            }
        }
        let places = first.iter().map(|(index, (place, _))| (*place, *index));
        let mut restated = Self {
            slices: Vec::with_capacity(stated.slices.len()),
            places: places.collect(),
            removed,
            theirs,
            written: Ids::default(),
            declared: Ids::new(points(file.clone()).map(|(_, cue)| cue.id).collect()),
            ours: Ids::default(),
        };

        // The identities of the file's cue points that stay as they were.
        let mut kept: Vec<u32> = points(file.clone())
            .filter(|(place, cue)| restated.keeps(&restated.fate(*place, cue)))
            .map(|(_, cue)| cue.id)
            .collect();
        for chunk in file.filter(|chunk| &chunk.id == b"cue ") {
            kept.extend(identities_in(undeclared(chunk.body)));
        }
        let others = Ids::new(kept.clone());
        let mut ours = Vec::with_capacity(stated.slices.len());
        for (index, slice) in stated.slices.iter().enumerate() {
            let found = first.get(&index).map(|(_, cue)| *cue);
            let id = match found {
                Some(cue) if !others.has(cue.id) && !ours.contains(&cue.id) => cue.id,
                _ => fresh.next(),
            };
            ours.push(id);
            let mut bytes = found.map_or_else(|| point(slice.frame), |cue| *cue.bytes);
            bytes[0..4].copy_from_slice(&id.to_le_bytes());
            restated.slices.push(Point {
                id,
                bytes,
                label: slice.label.as_ref(),
                found: found.is_some(),
            });
        }
        kept.extend(&ours);
        restated.written = Ids::new(kept);
        restated.ours = Ids::new(ours);
        restated
    }

    /// What becomes of the cue point the file declares at this place among those it
    /// declares.
    fn fate(&self, place: usize, cue: &Cue<'_>) -> Fate {
        match self.places.get(&place) {
            Some(index) => Fate::Slice(*index),
            None if place < MOST_CUES && self.removed.contains(&cue.frame) => Fate::Removed,
            None => Fate::Theirs,
        }
    }

    /// Whether a cue point the file declares is written as it was.
    fn keeps(&self, fate: &Fate) -> bool {
        matches!(fate, Fate::Theirs) && self.theirs
    }

    /// The body of one of the file's `cue ` chunks restated. `place` is where its first
    /// declared cue point is among those the file declares, and is moved past its last.
    /// The first of the file's `cue ` chunks gains the slices that are new. None when
    /// it is left holding nothing.
    pub fn chunk(&self, body: &[u8], place: &mut usize, first: bool) -> Option<Vec<u8>> {
        let mut points = Vec::new();
        for cue in declared(body) {
            let fate = self.fate(*place, &cue);
            *place += 1;
            match fate {
                Fate::Slice(index) => {
                    let slice = self.slices.get(index).map(|slice| &slice.bytes);
                    points.extend(slice);
                }
                Fate::Theirs if self.theirs => points.push(cue.bytes),
                Fate::Theirs | Fate::Removed => {}
            }
        }
        if first {
            let new = self.slices.iter().filter(|slice| !slice.found);
            points.extend(new.map(|slice| &slice.bytes));
        }
        let rest = undeclared(body);
        if points.is_empty() && rest.is_empty() {
            return None;
        }
        let mut written = Vec::with_capacity(4 + points.len() * CUE + rest.len());
        written.extend_from_slice(&(points.len() as u32).to_le_bytes());
        for point in points {
            written.extend_from_slice(point);
        }
        written.extend_from_slice(rest);
        Some(written)
    }

    /// The body of a `cue ` chunk of the slices, for a file that has none. None when
    /// there is no slice.
    pub fn new_chunk(&self) -> Option<Vec<u8>> {
        self.chunk(&[], &mut 0, true)
    }

    /// The labels of the slices that have one, as `labl` notes.
    fn labels(&self) -> Vec<u8> {
        let mut notes = Vec::new();
        for slice in &self.slices {
            if let Some(label) = slice.label {
                let text = [&slice.id.to_le_bytes()[..], label.as_str().as_bytes(), &[0]].concat();
                riff::write(&mut notes, b"labl", &text);
            }
        }
        notes
    }

    /// One of the file's `adtl` lists restated: the slices' labels first, when it is the
    /// first, then each note it holds that stays, as it was, and the bytes after them.
    /// None when it held notes and none stays.
    ///
    /// A label of a slice's cue point is the slice's, and goes. Any other note about a
    /// cue point stays while a cue point with its identity is written, and goes with the
    /// last of the file's that had it; one about an identity no cue point the file
    /// declares has, stays. A note of another kind stays.
    pub fn list(&self, list: &[u8], first: bool) -> Option<Vec<u8>> {
        let mut body = b"adtl".to_vec();
        if first {
            body.extend_from_slice(&self.labels());
        }
        let mut notes = Chunks::after(list, 4);
        for note in notes.by_ref() {
            let stays = match about(&note) {
                Some(id) if &note.id == b"labl" && self.ours.has(id) => false,
                Some(id) => self.written.has(id) || !self.declared.has(id),
                None => true,
            };
            if stays {
                riff::copy(&mut body, &note);
            }
        }
        body.extend_from_slice(notes.rest());
        let emptied = body.len() == 4 && list.len() > 4;
        (!emptied).then_some(body)
    }

    /// The body of an `adtl` list of the slices' labels, for a file that has none. None
    /// when no slice has a label.
    pub fn new_list(&self) -> Option<Vec<u8>> {
        self.list(b"adtl", true).filter(|list| list.len() > 4)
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
