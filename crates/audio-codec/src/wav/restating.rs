//! The rules a restated WAV is held to, each by a test, and every one of them over many
//! WAVs made up from dice, written oddly as other programs might write them.

use super::{encode, restate, restated, Unrestated, MAX_SAMPLE_FILE_BYTES, MOST_SAMPLES};
use crate::decode;
use crate::fixture::{
    above, adtl, aiff, appended, cue, cues, format, noted, silent, slice, smpl, stereo, tuned,
    wave_of, words,
};
use crate::riff::{self, le_u32, Chunks};
use crate::stated::cues::MOST_CUES;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::{KeyRange, MidiVelocities};
use cadence_sound::sample::{
    Loop, SampleMetadata, SampleSlice, SliceLabel, Slices, Tuning, Undecoded,
};
use std::collections::HashMap;

/// What a WAV states of its sample, as it is decoded.
fn states(wave: &[u8]) -> SampleMetadata {
    decode(wave.to_vec(), None).unwrap().stated().clone()
}

/// A WAV restated to state this, held to say that it states what it is decoded as
/// stating.
fn restating(wave: &[u8], stated: &SampleMetadata) -> Vec<u8> {
    let restated = restate(wave, stated).unwrap();
    assert_eq!(restated.stated, states(&restated.wave), "{stated:?}");
    restated.wave
}

/// The chunks of a WAV, each its name and its body.
fn chunks(wave: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let chunks = riff::wave(wave).unwrap();
    chunks
        .map(|chunk| (chunk.id, chunk.body.to_vec()))
        .collect()
}

/// The names of a WAV's chunks, in order.
fn names(wave: &[u8]) -> Vec<[u8; 4]> {
    chunks(wave).into_iter().map(|(id, _)| id).collect()
}

/// The bodies of a WAV's chunks of this name, in order.
fn bodies(wave: &[u8], id: &[u8; 4]) -> Vec<Vec<u8>> {
    let chunks = chunks(wave).into_iter().filter(|(name, _)| name == id);
    chunks.map(|(_, body)| body).collect()
}

/// The notes of an `adtl` list, each its kind and its body.
fn notes(list: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let notes = Chunks::after(list, 4);
    notes.map(|note| (note.id, note.body.to_vec())).collect()
}

/// A note's kind and body: the identity it is about, then its text.
fn note(kind: &[u8; 4], id: u32, text: &[u8]) -> ([u8; 4], Vec<u8>) {
    (*kind, [&id.to_le_bytes()[..], text].concat())
}

/// Slices at these frames, with these labels.
fn sliced(slices: &[(usize, &str)]) -> Slices {
    let slices = slices.iter().map(|(frame, label)| slice(*frame, label));
    slices.collect()
}

/// What a sample states, changed.
fn with(was: &SampleMetadata, change: impl FnOnce(&mut SampleMetadata)) -> SampleMetadata {
    let mut stated = was.clone();
    change(&mut stated);
    stated
}

/// What a WAV of `frames` frames restated to state `stated` reads back as, by the rules
/// `restate` gives for what a WAV cannot hold: what is stated kept inside the audio; a
/// tuning with no key, or below the lowest key, in whole cents; and every key and every
/// velocity as none. A tuning within a quarter of a cent of its key is held as finely as
/// `smpl` holds it, which [`reads_as`] allows for.
fn expected(frames: usize, stated: &SampleMetadata) -> SampleMetadata {
    let stated = stated.clone().within(frames);
    let cents = f64::from(stated.tuning.cents());
    let tuning = match stated.tuning.key().map(MidiNote::get) {
        None => Tuning::nearest(None, cents.round()),
        Some(0) if cents < 0.0 => tuned(0, cents.round()),
        Some(_) => stated.tuning,
    };
    let every = |velocities: &MidiVelocities| (velocities.low(), velocities.high()) == (0, 127);
    SampleMetadata {
        tuning,
        keys: stated.keys.filter(|keys| *keys != KeyRange::ALL),
        velocities: stated.velocities.filter(|velocities| !every(velocities)),
        ..stated
    }
}

/// Holds that a WAV reads back as what is expected of it: exactly, but for a tuning
/// within a quarter of a cent of a key, which is held to a part of a semitone in
/// 4,294,967,296, and then read as the nearest 32-bit float.
fn reads_as(read: &SampleMetadata, expected: &SampleMetadata, context: &str) {
    let cents = expected.tuning.cents();
    let fine = cents != 0.0 && cents.abs() < 0.25 && expected.tuning.key().is_some();
    if !fine {
        assert_eq!(read, expected, "{context}");
        return;
    }
    let (read_cents, keys) = (
        read.tuning.cents(),
        (read.tuning.key(), expected.tuning.key()),
    );
    assert!(
        keys.0 == keys.1 && (read_cents - cents).abs() <= 3e-8,
        "{context}: {read:?}"
    );
    let same = SampleMetadata {
        tuning: expected.tuning,
        ..read.clone()
    };
    assert_eq!(&same, expected, "{context}");
}

/// One cue point a WAV's `cue ` chunks hold.
#[derive(Clone, Copy, Debug)]
struct Point {
    id: u32,
    frame: usize,
    /// Whether its chunk declares it.
    declared: bool,
    /// Whether it is one of the first [`MOST_CUES`] declared, which are read.
    read: bool,
    bytes: [u8; 24],
}

/// Every cue point a WAV's `cue ` chunks hold, declared or not, in order.
fn cue_points(wave: &[u8]) -> Vec<Point> {
    let mut points = Vec::new();
    let mut declared_before = 0;
    for chunk in riff::wave(wave)
        .unwrap()
        .filter(|chunk| &chunk.id == b"cue ")
    {
        let count = le_u32(chunk.body, 0).unwrap_or(0) as usize;
        let (slots, _) = chunk.body.get(4..).unwrap_or_default().as_chunks::<24>();
        for (index, slot) in slots.iter().enumerate() {
            let word = |at| le_u32(slot, at).unwrap();
            let (id, position, offset) = (word(0), word(4), word(20));
            let frame = if offset > 0 || position == 0 {
                offset
            } else {
                position
            };
            let declared = index < count;
            let read = declared && declared_before < MOST_CUES;
            declared_before += usize::from(declared);
            let (frame, bytes) = (frame as usize, *slot);
            points.push(Point {
                id,
                frame,
                declared,
                read,
                bytes,
            });
        }
    }
    points
}

/// The identities of the cue points in a WAV.
fn cue_ids(wave: &[u8]) -> Vec<u32> {
    cue_points(wave).iter().map(|point| point.id).collect()
}

/// The identities a WAV's `smpl` chunks give their loops, each loop it holds.
fn loop_identities(wave: &[u8]) -> Vec<u32> {
    let mut ids = Vec::new();
    for body in bodies(wave, b"smpl") {
        let (slots, _) = body.get(36..).unwrap_or_default().as_chunks::<24>();
        ids.extend(slots.iter().map(|slot| le_u32(slot, 0).unwrap()));
    }
    ids
}

/// The kinds of note that are about a cue point.
const ABOUT_A_CUE: [&[u8; 4]; 4] = [b"labl", b"note", b"ltxt", b"file"];

/// The notes of every `adtl` list in a WAV, each its kind and its body.
fn all_notes(wave: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let lists = bodies(wave, b"LIST").into_iter();
    lists
        .filter(|list| list.starts_with(b"adtl"))
        .flat_map(|list| notes(&list))
        .collect()
}

/// The cue point a note is about, when it is a kind of note that is about one.
fn about(note: &([u8; 4], Vec<u8>)) -> Option<u32> {
    ABOUT_A_CUE
        .contains(&&note.0)
        .then(|| le_u32(&note.1, 0))
        .flatten()
}

/// Every identity a WAV gives anything: its cue points, its loops, and the cue points
/// its notes are about.
fn given(wave: &[u8]) -> Vec<u32> {
    let mut ids = cue_ids(wave);
    ids.extend(loop_identities(wave));
    ids.extend(all_notes(wave).iter().filter_map(about));
    ids
}

/// The identity of the first loop a `smpl` gives, when it is one a sampler here plays.
fn first_played(body: &[u8]) -> Option<u32> {
    let slot = body
        .get(36..60)
        .filter(|_| le_u32(body, 28).unwrap_or(0) > 0)?;
    let (kind, start, last) = (le_u32(slot, 4)?, le_u32(slot, 8)?, le_u32(slot, 12)?);
    let end = (last as usize).saturating_add(1);
    let played = kind <= 1 && Loop::new(SampleLoopMode::Forward, start as usize, end).is_some();
    played.then(|| le_u32(slot, 0)).flatten()
}

/// Whether a `smpl` says anything of a sample: a key, or a first loop a sampler here
/// plays.
fn smpl_says(body: &[u8]) -> bool {
    let keyed = le_u32(body, 12).is_some_and(|key| key <= 127);
    body.len() >= 36 && (keyed || first_played(body).is_some())
}

/// Whether an `inst` says anything of a sample: a key, how far off one, or keys or
/// velocities that are not left unset and are not every key or every velocity.
fn inst_says(body: &[u8]) -> bool {
    let [key, fine, ..] = *body else {
        return false;
    };
    let ranged = body.get(3..7).is_some_and(|ranges| {
        let keys = KeyRange::new(ranges[0], ranges[1]).filter(|keys| *keys != KeyRange::ALL);
        let velocities = MidiVelocities::new(ranges[2], ranges[3]);
        let velocities = velocities.filter(|v| (v.low(), v.high()) != (0, 127));
        ranges != [0; 4] && (keys.is_some() || velocities.is_some())
    });
    key <= 127 || fine != 0 || ranged
}

/// The sample's `smpl` in a WAV: the first that says anything.
fn sample_smpl(wave: &[u8]) -> Option<Vec<u8>> {
    bodies(wave, b"smpl")
        .into_iter()
        .find(|body| smpl_says(body))
}

/// The first read cue point at a frame.
fn first_read_at(points: &[Point], frame: usize) -> Option<&Point> {
    points
        .iter()
        .find(|point| point.read && point.frame == frame)
}

/// Holds the rule for identities: each slice a restated WAV states is read from a cue
/// point whose identity no other cue point in it has; that is the identity of the cue
/// point the file before read at its frame, when no other cue point there had it, and
/// otherwise one the file before gave nothing. A loop that is new is under an identity
/// the file before gave nothing.
fn identities_hold(before: &[u8], after: &[u8]) {
    let read = states(after);
    let (now, was, given) = (cue_points(after), cue_points(before), given(before));
    let sharing = |points: &[Point], id: u32| points.iter().filter(|p| p.id == id).count();
    for slice in read.slices.iter() {
        let id = first_read_at(&now, slice.frame).unwrap().id;
        assert_eq!(
            sharing(&now, id),
            1,
            "the slice at {} shares {id}",
            slice.frame
        );
        let own = first_read_at(&was, slice.frame).filter(|p| sharing(&was, p.id) == 1);
        match own {
            Some(own) => assert_eq!(id, own.id, "the slice at {}", slice.frame),
            None => assert!(
                !given.contains(&id),
                "the slice at {} took {id}",
                slice.frame
            ),
        }
    }
    let new_loop = sample_smpl(after).and_then(|body| first_played(&body));
    if let Some(id) = new_loop.filter(|id| !loop_identities(before).contains(id)) {
        assert!(!given.contains(&id), "the loop took {id}");
        assert_eq!(sharing(&now, id), 0, "the loop took {id}");
    }
}

/// A chunk as a file holds it: its name, its body, and the byte that pads it when it is
/// odd and that byte is there.
type Whole = ([u8; 4], Vec<u8>, Option<u8>);

fn wholes(wave: &[u8]) -> Vec<Whole> {
    let chunks = riff::wave(wave).unwrap();
    let pad = |chunk: &riff::Chunk<'_>| {
        let padded = chunk.whole && chunk.body.len() % 2 == 1;
        padded
            .then(|| wave.get(chunk.at + chunk.body.len()).copied())
            .flatten()
    };
    chunks
        .map(|chunk| (chunk.id, chunk.body.to_vec(), pad(&chunk)))
        .collect()
}

/// A WAV with these chunks after its last whole one.
fn with_chunks(wave: &[u8], chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let last = riff::wave(wave).unwrap().last();
    let end = last.map_or(riff::HEADER, |chunk| {
        chunk.at + chunk.body.len() + chunk.body.len() % 2
    });
    let mut added = Vec::new();
    for (id, body) in chunks {
        riff::write(&mut added, id, body);
    }
    [&wave[..end], &added, &wave[end..]].concat()
}

/// Holds that what a WAV held is still in it once restated to state `stated`, byte for
/// byte, wherever it would not be read as the sample's: every chunk but those that state
/// the sample; each `smpl` and `inst` that is not the sample's, unless it says anything
/// and the restated file has none of its kind that does; every cue point but those of
/// slices stated or taken out; and every note but a label of a slice's cue point kept
/// under its identity, or one about a cue point that is gone. Each cue point that is gone
/// is put back, with what was noted of it, where it would be read, and the file then
/// reads back as stating something else. `checks` bounds how many are put back.
fn kept_holds(before: &[u8], after: &[u8], stated: &SampleMetadata, frames: usize, checks: usize) {
    let was = states(before);
    let stated = stated.clone().within(frames);
    let sliced = stated.slices != was.slices;

    // Chunks.
    let now = wholes(after);
    let present = |chunk: &Whole| {
        let same = |(id, body, _): &Whole| *id == chunk.0 && *body == chunk.1;
        now.iter()
            .any(|now| same(now) && (chunk.2.is_none() || now.2 == chunk.2))
    };
    let now_says = |kind: &[u8; 4], says: fn(&[u8]) -> bool| {
        now.iter().any(|(id, body, _)| id == kind && says(body))
    };
    let then = wholes(before);
    let first = |kind: &[u8; 4], says: fn(&[u8]) -> bool| {
        then.iter()
            .position(|(id, body, _)| id == kind && says(body))
    };
    let (sample_smpl, sample_inst) = (first(b"smpl", smpl_says), first(b"inst", inst_says));
    for (index, chunk) in then.iter().enumerate() {
        let id = &chunk.0;
        let states_the_sample = match id {
            b"cue " => true,
            b"LIST" => chunk.1.starts_with(b"adtl"),
            b"smpl" if Some(index) == sample_smpl => true,
            b"inst" if Some(index) == sample_inst => true,
            b"smpl" => smpl_says(&chunk.1) && !now_says(b"smpl", smpl_says),
            b"inst" => inst_says(&chunk.1) && !now_says(b"inst", inst_says),
            _ => false,
        };
        let name = String::from_utf8_lossy(id);
        assert!(
            states_the_sample || present(chunk),
            "the chunk `{name}` went"
        );
    }

    // Cue points.
    let points = cue_points(before);
    let wanted: Vec<usize> = stated.slices.iter().map(|slice| slice.frame).collect();
    let taken_out = was
        .slices
        .iter()
        .map(|s| s.frame)
        .filter(|f| !wanted.contains(f));
    let slices: Vec<usize> = wanted.iter().copied().chain(taken_out).collect();
    let first_at = |frame| points.iter().position(|p| p.read && p.frame == frame);
    let exempt: Vec<usize> = match sliced {
        true => slices.iter().filter_map(|frame| first_at(*frame)).collect(),
        false => Vec::new(),
    };
    let mut slots: HashMap<[u8; 24], usize> = HashMap::new();
    for point in cue_points(after) {
        *slots.entry(point.bytes).or_default() += 1;
    }
    // Those a chunk does not declare all stay, so they are matched first.
    let mut undeclared: Vec<&Point> = points.iter().filter(|p| !p.declared).collect();
    undeclared.retain(|point| match slots.get_mut(&point.bytes) {
        Some(count) if *count > 0 => {
            *count -= 1;
            false
        }
        _ => true,
    });
    assert_eq!(
        undeclared.len(),
        0,
        "a cue point its chunk does not declare went"
    );
    let mut gone = Vec::new();
    for (index, point) in points.iter().enumerate() {
        if exempt.contains(&index) || !point.declared {
            continue;
        }
        match slots.get_mut(&point.bytes) {
            Some(count) if *count > 0 => *count -= 1,
            _ => gone.push(*point),
        }
    }
    let read_after = cue_points(after).iter().filter(|p| p.declared).count();
    for point in gone.iter().take(checks) {
        if read_after >= MOST_CUES {
            continue;
        }
        let mut noted_of = b"adtl".to_vec();
        for note in all_notes(before)
            .iter()
            .filter(|note| about(note) == Some(point.id))
        {
            riff::write(&mut noted_of, &note.0, &note.1);
        }
        let back = [&1_u32.to_le_bytes()[..], &point.bytes].concat();
        let kept = with_chunks(after, &[(b"cue ", &back), (b"LIST", &noted_of)]);
        assert_ne!(states(&kept), states(after), "the cue point {point:?} went");
    }

    // Notes.
    let ids_before = cue_ids(before);
    let ids_after = cue_ids(after);
    let kept_ids: Vec<u32> = exempt
        .iter()
        .map(|index| points[*index].id)
        .filter(|id| ids_before.iter().filter(|other| *other == id).count() == 1)
        .collect();
    let mut notes_now: HashMap<([u8; 4], Vec<u8>), usize> = HashMap::new();
    for note in all_notes(after) {
        *notes_now.entry(note).or_default() += 1;
    }
    for note in all_notes(before) {
        let relabelled = |id: &u32| &note.0 == b"labl" && kept_ids.contains(id);
        let unheld = |id: &u32| ids_before.contains(id) && !ids_after.contains(id);
        if about(&note).is_some_and(|id| relabelled(&id) || unheld(&id)) {
            continue;
        }
        let count = notes_now.get_mut(&note);
        assert!(
            count.as_ref().is_some_and(|count| **count > 0),
            "the note {note:?} went"
        );
        if let Some(count) = count {
            *count -= 1;
        }
    }
}

/// A WAV whose `smpl`, `inst` and `adtl` say more than a sample's metadata holds: a
/// maker, a timecode, a cue point and a play count for its loop, a second loop that
/// goes backward, what its sampler keeps, a gain, and notes and texts about its cue
/// points.
fn said_more() -> Vec<u8> {
    let header = [0x0100_0047, 0x1234, 20_833, 60, 0, 25, 0x0102_0304, 2, 4];
    let loops = [7, 0, 10, 499, 0, 3, 8, 2, 600, 899, 0, 0];
    let smpl = [words(&header), words(&loops), b"DATA".to_vec()].concat();
    let inst = [60, 0, (-6_i8) as u8, 0, 127, 1, 127];
    let cues = cues(2, &[(1, 100), (2, 200)], &[]);
    let notes: [(&[u8; 4], u32, &[u8]); 4] = [
        (b"note", 1, b"a note\0"),
        (b"labl", 1, b"Kick\0"),
        (b"ltxt", 2, &[0; 16]),
        (b"labl", 2, b"Snare\0"),
    ];
    let mut info = b"INFO".to_vec();
    riff::write(&mut info, b"INAM", b"Name\0");
    let data: Vec<u8> = [1_000_i16; 1_000]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    wave_of(&[
        (b"fmt ", &format(1, 1, 48_000, 16)),
        (b"smpl", &smpl),
        (b"data", &data),
        (b"inst", &inst),
        (b"cue ", &cues),
        (b"LIST", &adtl(&notes)),
        (b"LIST", &info),
        (b"acid", &[1; 24]),
    ])
}

/// A WAV of ten frames for each of `marks` cue points, the first at its start and each
/// ten frames after the one before, and one more at the end of its audio; then the cue
/// points of `more`. Each of the first is labelled with its number, and the third and
/// the last have a note.
fn marked(marks: u32, more: &[(u32, u32, &str)]) -> Vec<u8> {
    let end = marks * 10;
    let at = (0..marks).map(|mark| mark * 10).chain([end]);
    let points: Vec<(u32, u32)> = (1..).zip(at).collect();
    let mut list = b"adtl".to_vec();
    for (id, _) in &points {
        noted(&mut list, b"labl", *id, format!("Mark {id}\0").as_bytes());
    }
    for (id, _, label) in more {
        noted(&mut list, b"labl", *id, format!("{label}\0").as_bytes());
    }
    noted(&mut list, b"note", 3, b"early\0");
    noted(&mut list, b"note", marks, b"late\0");
    let first = cues(marks + 1, &points, &[]);
    let more: Vec<(u32, u32)> = more.iter().map(|(id, frame, _)| (*id, *frame)).collect();
    let more = cues(more.len() as u32, &more, &[]);
    silent(
        end as usize,
        &[(b"cue ", &first), (b"cue ", &more), (b"LIST", &list)],
    )
}

/// Files that state things oddly, as other programs write them.
fn odd_files() -> Vec<Vec<u8>> {
    let label: (&[u8; 4], u32, &[u8]) = (b"labl", 5, b"A\0");
    let pad = {
        // An odd chunk whose padding is not nothing.
        let mut wave = silent(1_000, &[(b"cue ", &cues(1, &[(1, 10)], &[]))]);
        wave.extend_from_slice(b"odd \x03\x00\x00\x00abc!");
        let length = wave.len() as u32 - 8;
        wave[4..8].copy_from_slice(&length.to_le_bytes());
        wave
    };
    let mut cut = silent(1_000, &[(b"cue ", &cues(1, &[(1, 10)], &[]))]);
    cut.extend_from_slice(b"JUNK\x40\x00\x00\x00only some");
    let mut trailing = silent(1_000, &[(b"inst", &[60, 0, 0, 0, 127, 0, 127])]);
    trailing.extend_from_slice(b"tail");
    let endless = u32::MAX;
    let mut endless_smpl = smpl(60, &[[1, 0, 1, 99, 0, 0]], &[]);
    endless_smpl[28..32].copy_from_slice(&endless.to_le_bytes());
    let mut endless_list = b"adtl".to_vec();
    endless_list.extend_from_slice(b"labl\xff\xff\xff\xff\x01\x00\x00\x00");
    vec![
        said_more(),
        marked(70, &[(80, 20, "Twenty"), (81, 5_000, "Far")]),
        // Two `smpl` and two `inst`, the second of each saying more.
        silent(
            1_000,
            &[
                (b"smpl", &smpl(60, &[[1, 0, 10, 499, 0, 0]], &[])),
                (b"inst", &[60, 0, 0, 0, 127, 0, 127]),
                (b"smpl", &smpl(64, &[[2, 0, 20, 399, 0, 0]], &[])),
                (b"inst", &[64, 5, 3, 0, 127, 0, 127, 9]),
            ],
        ),
        // A `smpl` too short to say anything, one that says nothing, and one that does.
        silent(
            1_000,
            &[
                (b"smpl", &[1; 20]),
                (b"smpl", &smpl(u32::MAX, &[], &[])),
                (b"smpl", &smpl(50, &[[3, 0, 5, 50, 0, 0]], &[])),
            ],
        ),
        // One `inst` alone, which gives a tuning `smpl` would give as the key above; one
        // that gives the lowest key alone.
        silent(1_000, &[(b"inst", &[60, 100, 0, 0, 127, 0, 127])]),
        silent(1_000, &[(b"inst", &[60, 0, 0, 0, 0, 1, 127])]),
        // Two cue points of one identity, one past the end of the audio.
        silent(
            1_000,
            &[
                (b"cue ", &cues(2, &[(5, 0), (5, 999_999)], &[])),
                (b"LIST", &adtl(&[label])),
            ],
        ),
        // Two cue points of one identity, both slices.
        silent(
            1_000,
            &[
                (b"cue ", &cues(2, &[(5, 0), (5, 500)], &[])),
                (b"LIST", &adtl(&[label])),
            ],
        ),
        // A second cue point at a slice's frame, with a label and a region.
        silent(
            1_000,
            &[
                (b"cue ", &cues(2, &[(1, 100), (2, 100)], &[])),
                (
                    b"LIST",
                    &adtl(&[(b"labl", 2, b"X\0"), (b"ltxt", 2, &[0; 16])]),
                ),
            ],
        ),
        // Cue points it does not declare, bytes after them, and a chunk declaring none.
        silent(
            1_000,
            &[
                (b"cue ", &cues(1, &[(1, 10), (2, 20), (3, 30)], &[9, 9, 9])),
                (b"cue ", &cues(0, &[(4, 40), (6, 60)], &[])),
            ],
        ),
        // Chunks that declare more than any file holds, a cue point of the last identity,
        // and a note that runs past the end of its list.
        silent(
            1_000,
            &[
                (b"cue ", &cues(endless, &[(1, 10), (endless, 20)], &[1])),
                (b"smpl", &endless_smpl),
                (b"LIST", &endless_list),
            ],
        ),
        pad,
        cut,
        trailing,
    ]
}

/// Every way a sample's metadata is changed, each from what a sample states.
fn edits(was: &SampleMetadata) -> Vec<SampleMetadata> {
    let slices = |change: &dyn Fn(&mut Vec<SampleSlice>)| {
        with(was, |stated| {
            let mut slices = stated.slices.to_vec();
            change(&mut slices);
            stated.slices = slices.into_iter().collect();
        })
    };
    let first = |change: &dyn Fn(&mut SampleSlice)| {
        slices(&|slices| slices.first_mut().into_iter().for_each(change))
    };
    let key = was.tuning.key().map_or(60, MidiNote::get);
    let tuning = |tuning: Tuning| with(was, |stated| stated.tuning = tuning);
    vec![
        first(&|slice| slice.label = SliceLabel::salvaged("Renamed")),
        first(&|slice| slice.label = None),
        first(&|slice| slice.frame = 333),
        slices(&|slices| slices.push(slice(50, "Added"))),
        slices(&|slices| slices.push(slice(777, ""))),
        slices(&|slices| slices.truncate(slices.len().saturating_sub(1))),
        slices(&|slices| slices.retain(|slice| slice.frame != 0)),
        slices(&|slices| slices.clear()),
        with(was, |stated| {
            stated.looped = Loop::new(SampleLoopMode::PingPong, 20, 400)
        }),
        with(was, |stated| {
            stated.looped = Loop::new(SampleLoopMode::Forward, 0, 2)
        }),
        with(was, |stated| stated.looped = None),
        tuning(tuned(48, 0.0)),
        tuning(Tuning::default()),
        tuning(tuned(key, -12.5)),
        tuning(tuned(key, 50.0)),
        tuning(tuned(key, 0.1)),
        tuning(tuned(0, -30.6)),
        tuning(Tuning::nearest(None, 12.4)),
        with(was, |stated| stated.keys = KeyRange::new(36, 72)),
        with(was, |stated| stated.keys = Some(KeyRange::ALL)),
        with(was, |stated| stated.keys = KeyRange::only(0)),
        with(was, |stated| {
            stated.velocities = MidiVelocities::new(20, 100)
        }),
        with(was, |stated| {
            stated.velocities = MidiVelocities::new(0, 127)
        }),
        with(was, |stated| stated.velocities = None),
        SampleMetadata::default(),
    ]
}

#[test]
fn restating_what_a_file_states_gives_back_the_file_byte_for_byte() {
    for (index, file) in odd_files().into_iter().enumerate() {
        let was = states(&file);
        let restated = restate(&file, &was).unwrap();
        assert_eq!(restated.wave, file, "{index}");
        assert_eq!(restated.stated, was, "{index}");
    }
    // A file another program wrote with a tuning `inst` gives as `smpl` would not.
    let file = silent(1_000, &[(b"inst", &[60, 100, 0, 0, 127, 0, 127])]);
    let was = states(&file);
    assert_eq!(was.tuning, tuned(61, 0.0));
    assert_eq!(restating(&file, &was), file);
}

#[test]
fn a_restated_file_reads_back_as_the_sample_states() {
    for (index, file) in odd_files().into_iter().enumerate() {
        let (was, frames) = (states(&file), decode(file.clone(), None).unwrap().frames());
        for stated in edits(&was) {
            let restated = restating(&file, &stated);
            reads_as(
                &states(&restated),
                &expected(frames, &stated),
                &format!("{index}: {stated:?}"),
            );
        }
    }
}

#[test]
fn a_pitch_near_half_a_semitone_off_its_key_is_read_in_one_form_and_restated_as_it_was() {
    for parts in 0x7FFF_FFB0_u32..=0x8000_0051 {
        let file = silent(100, &[(b"smpl", &above(60, parts))]);
        let tuning = states(&file).tuning;
        let (key, cents) = (tuning.key(), tuning.cents());
        assert!(cents > -50.0 && cents <= 50.0, "{parts:#x}: {tuning:?}");
        assert!(
            [MidiNote::new(60), MidiNote::new(61)].contains(&key),
            "{parts:#x}"
        );
        assert_eq!(Tuning::nearest(key, cents), tuning, "{parts:#x}");
        assert_eq!(restating(&file, &states(&file)), file, "{parts:#x}");
    }
}

#[test]
fn a_restated_file_states_what_was_asked_but_where_a_wav_cannot_hold_it() {
    let file = silent(1_000, &[]);
    let read = |stated: SampleMetadata| {
        let restated = restate(&file, &stated).unwrap();
        assert_eq!(restated.stated, states(&restated.wave));
        restated.stated
    };
    let tuning = |tuning: Tuning| {
        read(SampleMetadata {
            tuning,
            ..SampleMetadata::default()
        })
        .tuning
    };
    // A tuning with a key, not below the lowest, is held as it is.
    for key in [0, 1, 60, 126, 127] {
        for cents in [-49.75, -12.345, -0.25, 0.0, 0.25, 33.3, 50.0] {
            if key > 0 || cents >= 0.0 {
                assert_eq!(
                    tuning(tuned(key, cents)),
                    tuned(key, cents),
                    "{key} {cents}"
                );
            }
        }
    }
    // With no key, `inst` holds it alone, in whole cents.
    assert_eq!(
        tuning(Tuning::nearest(None, 12.4)),
        Tuning::nearest(None, 12.0)
    );
    // Below the lowest key, `inst` holds it alone, in whole cents.
    assert_eq!(tuning(tuned(0, -30.6)), tuned(0, -31.0));
    // Within a quarter of a cent of its key, as finely as `smpl` holds it.
    let near = tuning(tuned(60, 0.1));
    assert!(near.key() == MidiNote::new(60) && (near.cents() - 0.1).abs() <= 3e-8);
    assert_eq!(tuning(tuned(60, -1e-9)), tuned(60, 0.0));
    // Every key and every velocity are none.
    let every = read(SampleMetadata {
        keys: Some(KeyRange::ALL),
        velocities: MidiVelocities::new(0, 127),
        ..SampleMetadata::default()
    });
    assert_eq!((every.keys, every.velocities), (None, None));
    // What is past the end of the audio is kept inside it.
    let past = read(SampleMetadata {
        looped: Loop::new(SampleLoopMode::Forward, 900, 5_000),
        slices: sliced(&[(10, "In"), (999, "Last"), (1_000, "Past")]),
        ..SampleMetadata::default()
    });
    assert_eq!(past.looped, Loop::new(SampleLoopMode::Forward, 900, 1_000));
    assert_eq!(past.slices, sliced(&[(10, "In"), (999, "Last")]));
}

#[test]
fn restating_a_restated_file_again_gives_it_back() {
    for file in odd_files() {
        let was = states(&file);
        for stated in edits(&was) {
            let once = restating(&file, &stated);
            assert_eq!(restating(&once, &stated), once, "{stated:?}");
        }
    }
    // No save adds to a file: a slice at a cue point another shares its identity with,
    // which is past the end of the audio.
    let file = &odd_files()[6];
    let added = with(&states(file), |stated| {
        stated.slices = sliced(&[(0, "A"), (100, "")])
    });
    let mut wave = file.clone();
    for _ in 0..3 {
        wave = restating(&wave, &added);
    }
    assert_eq!(wave, restating(file, &added));
}

#[test]
fn what_a_file_states_is_worked_out_from_its_bytes() {
    // One statement restated into files that state other things of the same audio: each
    // reads back as it, whatever its cue points were.
    let stated = SampleMetadata {
        tuning: tuned(50, 0.0),
        looped: Loop::new(SampleLoopMode::Forward, 100, 300),
        slices: sliced(&[(10, "Ten"), (20, "")]),
        ..SampleMetadata::default()
    };
    for file in [marked(100, &[]), silent(1_000, &[]), odd_files().remove(7)] {
        let restated = restating(&file, &stated);
        assert_eq!(states(&restated), expected(1_000, &stated));
        identities_hold(&file, &restated);
    }
}

#[test]
fn a_wav_is_restated_with_its_audio_and_its_other_chunks_as_they_were() {
    let audio = stereo(1_024);
    let first = SampleMetadata {
        tuning: tuned(36, 0.0),
        looped: Loop::new(SampleLoopMode::Forward, 120, 820),
        slices: sliced(&[(0, "Kick"), (256, "Snare")]),
        ..SampleMetadata::default()
    };
    // A chunk of an odd length that says something else, after the rest.
    let wave = appended(encode(&audio, &first).unwrap(), b"JUNK", b"CUSTOM!");
    let second = SampleMetadata {
        tuning: tuned(48, 0.0),
        looped: Loop::new(SampleLoopMode::PingPong, 100, 600),
        slices: sliced(&[(64, "Attack"), (500, "Tail")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&wave, &second);
    for kept in [b"fmt ", b"data", b"JUNK"] {
        assert_eq!(bodies(&restated, kept), bodies(&wave, kept));
    }
    let counted = [b"inst", b"smpl", b"cue ", b"LIST"].map(|id| bodies(&restated, id).len());
    assert_eq!(counted, [1; 4]);
    assert_eq!(le_u32(&restated, 4), Some(restated.len() as u32 - 8));
    assert_eq!(states(&restated), second);

    // Restated as stating nothing, it states nothing: what said anything goes, and its
    // cue points and labels are emptied.
    let nothing = restating(&wave, &SampleMetadata::default());
    let names = names(&nothing);
    assert_eq!(names, [*b"fmt ", *b"data", *b"cue ", *b"LIST", *b"JUNK"]);
    assert_eq!(bodies(&nothing, b"cue "), [vec![0; 4]]);
    assert_eq!(bodies(&nothing, b"LIST"), [b"adtl".to_vec()]);
}

#[test]
fn a_wav_is_restated_keeping_what_its_chunks_say_beyond_what_a_sample_states() {
    let wave = said_more();
    let first = SampleMetadata {
        tuning: tuned(60, 0.0),
        velocities: MidiVelocities::new(1, 127),
        looped: Loop::new(SampleLoopMode::Forward, 10, 500),
        slices: sliced(&[(100, "Kick"), (200, "Snare")]),
        ..SampleMetadata::default()
    };
    assert_eq!(states(&wave), first);

    let second = SampleMetadata {
        tuning: tuned(48, 0.0),
        looped: Loop::new(SampleLoopMode::PingPong, 20, 400),
        slices: sliced(&[(100, "Kick!"), (300, "New")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&wave, &second);
    assert_eq!(states(&restated), second);
    let (was, out) = (chunks(&wave), chunks(&restated));
    assert_eq!(names(&restated), names(&wave));
    for kept in [0, 2, 6, 7] {
        assert_eq!(out[kept], was[kept]);
    }
    // `smpl` changes its key and the loop a sampler here plays, and keeps the rest.
    let header = [0x0100_0047, 0x1234, 20_833, 48, 0, 25, 0x0102_0304, 2, 4];
    let loops = [7, 1, 20, 399, 0, 3, 8, 2, 600, 899, 0, 0];
    let smpl = [words(&header), words(&loops), b"DATA".to_vec()].concat();
    assert_eq!(out[1].1, smpl);
    assert_eq!(out[3].1, [48, 0, (-6_i8) as u8, 0, 127, 0, 127]);
    // The cue point at a slice's frame is kept; the other was a slice and goes, with its
    // text. The new slice is under an identity the file gives nothing: not 2, which the
    // cue point gone had, nor 7 or 8, which its loops have.
    assert_eq!(
        out[4].1,
        [&words(&[2]), &was[4].1[4..28], &cue(3, 300)[..]].concat()
    );
    let notes: [(&[u8; 4], u32, &[u8]); 3] = [
        (b"labl", 1, b"Kick!\0"),
        (b"labl", 3, b"New\0"),
        (b"note", 1, b"a note\0"),
    ];
    assert_eq!(out[5].1, adtl(&notes));

    // Restated as stating nothing, what is the file's stays and the rest goes.
    let nothing = restating(&wave, &SampleMetadata::default());
    assert_eq!(states(&nothing), SampleMetadata::default());
    let out = chunks(&nothing);
    let expected_names = [
        *b"fmt ", *b"smpl", *b"data", *b"inst", *b"cue ", *b"LIST", *b"LIST", *b"acid",
    ];
    assert_eq!(names(&nothing), expected_names);
    let header = [
        0x0100_0047,
        0x1234,
        20_833,
        u32::MAX,
        0,
        25,
        0x0102_0304,
        1,
        4,
    ];
    let smpl = [words(&header), words(&loops[6..]), b"DATA".to_vec()].concat();
    assert_eq!(out[1].1, smpl);
    assert_eq!(out[3].1, [0xFF, 0, (-6_i8) as u8, 0, 127, 0, 127]);
    assert_eq!((&out[4].1[..], &out[5].1[..]), (&[0; 4][..], &b"adtl"[..]));
    assert_eq!(out[6], was[6]);
}

#[test]
fn a_loop_stated_comes_before_one_a_sampler_here_does_not_play() {
    // One that goes backward, and one shorter than a loop may be, which is no loop.
    let short = Loop::MIN_FRAMES as u32 - 2;
    for theirs in [[3, 2, 100, 799, 0, 0], [3, 0, 100, 100 + short, 0, 0]] {
        let wave = silent(1_000, &[(b"smpl", &smpl(60, &[theirs], &[]))]);
        let was = states(&wave);
        assert_eq!(was.looped, None);
        let looped = with(&was, |stated| {
            stated.looped = Loop::new(SampleLoopMode::Forward, 10, 500);
        });
        let restated = restating(&wave, &looped);
        assert_eq!(states(&restated), looped);
        // The loop is new, under an identity the file gives nothing.
        let ours = [1, 0, 10, 499, 0, 0];
        assert_eq!(bodies(&restated, b"smpl"), [smpl(60, &[ours, theirs], &[])]);
        // Stating none leaves it as it was.
        assert_eq!(restating(&wave, &was), wave);
    }
}

#[test]
fn with_no_loop_stated_the_files_other_loops_go_only_where_they_would_be_read() {
    let unlooped = |loops: &[[u32; 6]]| {
        let wave = silent(1_000, &[(b"smpl", &smpl(60, loops, b"rest"))]);
        let was = states(&wave);
        assert_eq!(was.looped, Loop::new(SampleLoopMode::Forward, 10, 500));
        let stated = with(&was, |stated| stated.looped = None);
        let restated = restating(&wave, &stated);
        assert_eq!(states(&restated), stated);
        bodies(&restated, b"smpl")
    };
    let ours = [1, 0, 10, 499, 0, 0];
    let backward = [2, 2, 100, 799, 0, 0];
    let forward = [3, 0, 600, 899, 0, 4];
    let again = [4, 1, 300, 399, 0, 0];
    // The sample's loop goes. The next is one a sampler here does not play, so it is not
    // read as the sample's: it stays, and so does every loop after it.
    assert_eq!(
        unlooped(&[ours, backward, forward]),
        [smpl(60, &[backward, forward], b"rest")]
    );
    // The next is one a sampler here plays, so it would be read as the sample's: it goes,
    // and the next is weighed as it was.
    assert_eq!(
        unlooped(&[ours, forward, backward]),
        [smpl(60, &[backward], b"rest")]
    );
    assert_eq!(unlooped(&[ours, forward, again]), [smpl(60, &[], b"rest")]);
}

#[test]
fn of_the_files_own_cue_points_only_those_that_would_be_read_as_slices_go() {
    // Seventy cue points and one at the end of the audio: the first 64 are slices. Then
    // one at a slice's frame, and one past the end, each labelled.
    let wave = marked(70, &[(80, 20, "Twenty"), (81, 5_000, "Far")]);
    let was = states(&wave);
    let frames: Vec<_> = was.slices.iter().map(|s| s.frame).collect();
    assert_eq!(frames, (0..64).map(|n| n * 10).collect::<Vec<_>>());
    assert_eq!(was.slices[2], slice(20, "Mark 3"));
    let has_note = |wave: &[u8], kind, id, text: &str| {
        let text = format!("{text}\0");
        all_notes(wave).contains(&note(kind, id, text.as_bytes()))
    };

    // Restated with another key, every cue point and every note is as it was.
    let keyed = with(&was, |stated| stated.tuning = tuned(48, 0.0));
    let restated = restating(&wave, &keyed);
    assert_eq!(states(&restated), keyed);
    for kept in [b"fmt ", b"data", b"cue ", b"LIST"] {
        assert_eq!(bodies(&restated, kept), bodies(&wave, kept));
    }

    // With a slice renamed, every cue point stays, with its label and its notes.
    let mut slices = was.slices.to_vec();
    slices[1] = slice(10, "Snare");
    let renamed = with(&was, |stated| stated.slices = slices.into_iter().collect());
    let restated = restating(&wave, &renamed);
    assert_eq!(states(&restated), renamed);
    assert_eq!(cue_ids(&restated), cue_ids(&wave));
    assert!(has_note(&restated, b"labl", 2, "Snare") && !has_note(&restated, b"labl", 2, "Mark 2"));
    assert!(
        has_note(&restated, b"labl", 65, "Mark 65") && has_note(&restated, b"note", 70, "late")
    );

    // With the first taken out, any one of the 65th to the 70th would be read in its
    // place, so each goes, with its label and its note. The one at the end of the audio,
    // past it, and the one at a slice that has a label of its own stay, with theirs.
    let later = with(&was, |stated| {
        stated.slices = was.slices.iter().skip(1).cloned().collect()
    });
    let restated = restating(&wave, &later);
    assert_eq!(states(&restated), later);
    let ids: Vec<u32> = (2..=64).chain([71, 80, 81]).collect();
    assert_eq!(cue_ids(&restated), ids);
    assert!(
        !has_note(&restated, b"labl", 65, "Mark 65") && !has_note(&restated, b"note", 70, "late")
    );
    assert!(
        has_note(&restated, b"labl", 71, "Mark 71") && has_note(&restated, b"note", 3, "early")
    );
    assert!(has_note(&restated, b"labl", 80, "Twenty") && has_note(&restated, b"labl", 81, "Far"));

    // With the slice at the frame of the one labelled taken off its label, that one would
    // give it its own: so it goes, with its label, and the rest stay.
    let mut slices = was.slices.to_vec();
    slices[2] = slice(20, "");
    let unlabelled = with(&was, |stated| stated.slices = slices.into_iter().collect());
    let restated = restating(&wave, &unlabelled);
    assert_eq!(states(&restated), unlabelled);
    let ids: Vec<u32> = (1..=71).chain([81]).collect();
    assert_eq!(cue_ids(&restated), ids);
    assert!(!has_note(&restated, b"labl", 80, "Twenty") && has_note(&restated, b"labl", 81, "Far"));
}

/// A WAV of 1,000 frames whose first `cue ` chunk declares the most cue points that are
/// read, all past the end of its audio, and whose second declares one at frame 100,
/// labelled, and one at frame 50.
fn past_the_most() -> Vec<u8> {
    let read: Vec<(u32, u32)> = (1..=MOST_CUES as u32).map(|n| (n, 1_000 + n)).collect();
    let read = cues(MOST_CUES as u32, &read, &[]);
    let unread = cues(2, &[(9_001, 100), (9_002, 50)], &[]);
    let notes = adtl(&[(b"labl", 9_001, b"Theirs\0")]);
    silent(
        1_000,
        &[(b"cue ", &read), (b"cue ", &unread), (b"LIST", &notes)],
    )
}

#[test]
fn new_slices_are_written_where_they_are_read() {
    let wave = past_the_most();
    assert_eq!(states(&wave), SampleMetadata::default());
    let added = SampleMetadata {
        slices: sliced(&[(100, "Mine")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&wave, &added);
    assert_eq!(states(&restated), added);
    // The new cue point comes first, and every one the file has stays.
    let points = cue_points(&restated);
    assert_eq!((points[0].frame, points[0].read), (100, true));
    assert_eq!(points.len(), MOST_CUES + 3);
    let new_id = MOST_CUES as u32 + 1;
    assert_eq!(cue_ids(&restated)[1..], cue_ids(&wave)[..]);
    assert_eq!(points[0].id, new_id);
}

#[test]
fn a_cue_point_past_the_most_that_are_read_is_neither_taken_for_a_slice_nor_weighed_as_one() {
    let wave = past_the_most();
    let added = SampleMetadata {
        slices: sliced(&[(100, "Mine")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&wave, &added);
    // The one at frame 100 is not read, so the new slice is not it: it stays where it is,
    // with its label. Nor is the one at frame 50 read where it is, so it stays too.
    assert_eq!(bodies(&restated, b"cue ")[1], bodies(&wave, b"cue ")[1]);
    assert!(all_notes(&restated).contains(&note(b"labl", 9_001, b"Theirs\0")));
}

#[test]
fn a_second_smpl_and_inst_stay_as_they_were() {
    let file = &odd_files()[2];
    let was = states(file);
    assert_eq!(was.tuning, tuned(60, 0.0));
    assert_eq!(was.looped, Loop::new(SampleLoopMode::Forward, 10, 500));
    assert_eq!(restating(file, &was), *file);
    let keyed = with(&was, |stated| {
        stated.tuning = tuned(40, 0.0);
        stated.looped = None;
    });
    let restated = restating(file, &keyed);
    assert_eq!(states(&restated), keyed);
    assert_eq!(bodies(&restated, b"smpl")[1], bodies(file, b"smpl")[1]);
    assert_eq!(bodies(&restated, b"inst")[1], bodies(file, b"inst")[1]);
    // With nothing left to say in the sample's, the second of each would be read as the
    // sample's: so it goes.
    let nothing = restating(file, &SampleMetadata::default());
    assert_eq!(states(&nothing), SampleMetadata::default());
    assert_eq!(
        bodies(&nothing, b"smpl").len() + bodies(&nothing, b"inst").len(),
        0
    );
}

#[test]
fn a_smpl_or_inst_that_says_nothing_stays_while_it_holds_anything_else() {
    // A `smpl` that holds what its sampler keeps, and one that holds nothing else.
    let header = [0x47, 0, 20_833, 60, 0, 0, 0, 0, 4];
    let kept = [words(&header), b"DATA".to_vec()].concat();
    let restated = restating(
        &silent(1_000, &[(b"smpl", &kept)]),
        &SampleMetadata::default(),
    );
    let header = [0x47, 0, 20_833, u32::MAX, 0, 0, 0, 0, 4];
    assert_eq!(
        bodies(&restated, b"smpl"),
        [[words(&header), b"DATA".to_vec()].concat()]
    );
    let plain = silent(1_000, &[(b"smpl", &smpl(60, &[], &[]))]);
    let restated = restating(&plain, &SampleMetadata::default());
    assert_eq!(names(&restated), [*b"fmt ", *b"data"]);
    // One whose header says what a new one's would, and which holds a loop it does not
    // declare.
    let undeclared = words(&[7, 0, 10, 499, 0, 0]);
    let file = silent(1_000, &[(b"smpl", &smpl(60, &[], &undeclared))]);
    let restated = restating(&file, &SampleMetadata::default());
    assert_eq!(
        bodies(&restated, b"smpl"),
        [smpl(u32::MAX, &[], &undeclared)]
    );
    // An `inst` that holds a gain, and one that holds nothing else.
    let gained = silent(1_000, &[(b"inst", &[60, 0, 3, 0, 127, 0, 127])]);
    let restated = restating(&gained, &SampleMetadata::default());
    assert_eq!(
        bodies(&restated, b"inst"),
        [vec![0xFF, 0, 3, 0, 127, 0, 127]]
    );
    let plain = silent(1_000, &[(b"inst", &[60, 0, 0, 0, 127, 0, 127])]);
    let restated = restating(&plain, &SampleMetadata::default());
    assert_eq!(names(&restated), [*b"fmt ", *b"data"]);
    let longer = silent(1_000, &[(b"inst", &[60, 0, 0, 0, 127, 0, 127, 9, 9])]);
    let restated = restating(&longer, &SampleMetadata::default());
    assert_eq!(
        bodies(&restated, b"inst"),
        [vec![0xFF, 0, 0, 0, 127, 0, 127, 9, 9]]
    );
    // A `smpl` too short to say anything stays, and one that states the loop follows.
    let file = silent(1_000, &[(b"smpl", &[1; 20])]);
    let looped = SampleMetadata {
        looped: Loop::new(SampleLoopMode::Forward, 4, 40),
        ..SampleMetadata::default()
    };
    let restated = restating(&file, &looped);
    assert_eq!(states(&restated), looped);
    assert_eq!(bodies(&restated, b"smpl")[0], [1; 20]);
}

#[test]
fn the_first_smpl_and_inst_that_say_anything_are_restated_as_the_samples() {
    let quiet = smpl(u32::MAX, &[], &[]);
    let file = silent(
        1_000,
        &[
            (b"smpl", &quiet),
            (b"inst", &[0xFF, 0]),
            (b"smpl", &smpl(50, &[[1, 0, 10, 499, 0, 0]], &[])),
            (b"inst", &[50, 10, 0]),
        ],
    );
    let was = states(&file);
    assert_eq!(was.tuning, tuned(50, 10.0));
    assert_eq!(was.looped, Loop::new(SampleLoopMode::Forward, 10, 500));
    assert_eq!(restating(&file, &was), file);
    let keyed = with(&was, |stated| stated.tuning = tuned(52, -20.0));
    let restated = restating(&file, &keyed);
    assert_eq!(states(&restated), keyed);
    // The first of each says nothing and is as it was; the second is the sample's.
    assert_eq!(bodies(&restated, b"smpl")[0], quiet);
    assert_eq!(
        bodies(&restated, b"inst"),
        [vec![0xFF, 0], vec![52, (-20_i8) as u8, 0]]
    );
}

#[test]
fn the_lowest_key_alone_is_restated_as_that_key() {
    let file = silent(1_000, &[(b"inst", &[60, 0, 0, 0, 0, 1, 127])]);
    let was = states(&file);
    assert_eq!(
        (was.keys, was.velocities),
        (KeyRange::only(0), MidiVelocities::new(1, 127))
    );
    assert_eq!(restating(&file, &was), file);
    let retuned = with(&was, |stated| stated.tuning = tuned(62, 0.0));
    let restated = restate(&file, &retuned).unwrap();
    assert_eq!(restated.stated, retuned);
    assert_eq!(
        bodies(&restated.wave, b"inst"),
        [vec![62, 0, 0, 0, 0, 1, 127]]
    );
}

#[test]
fn a_second_cue_point_at_a_slices_frame_stays_unless_it_would_give_the_slice_a_label() {
    let file = &odd_files()[8];
    let was = states(file);
    assert_eq!(&*was.slices, [slice(100, "X")]);
    let added = with(&was, |stated| {
        stated.slices = sliced(&[(100, "X"), (300, "")])
    });
    let restated = restating(file, &added);
    assert_eq!(states(&restated), added);
    assert!(cue_points(&restated)
        .iter()
        .any(|p| (p.id, p.frame, p.read) == (2, 100, true)));
    let notes = all_notes(&restated);
    assert!(notes.contains(&note(b"ltxt", 2, &[0; 16])));
    assert!(notes.contains(&note(b"labl", 2, b"X\0")));
    let unlabelled = with(&was, |stated| {
        stated.slices = sliced(&[(100, ""), (300, "")])
    });
    let restated = restating(file, &unlabelled);
    assert_eq!(states(&restated), unlabelled);
    assert!(!given(&restated).contains(&2));
}

#[test]
fn cue_points_a_chunk_does_not_declare_and_the_bytes_after_them_stay() {
    let file = &odd_files()[9];
    let was = states(file);
    assert_eq!(&*was.slices, [slice(10, "")]);
    let added = with(&was, |stated| {
        stated.slices = sliced(&[(10, ""), (500, "")])
    });
    let restated = restating(file, &added);
    assert_eq!(states(&restated), added);
    let [first, second] = &bodies(&restated, b"cue ")[..] else {
        panic!("two `cue ` chunks");
    };
    assert_eq!(first[..4], words(&[2]));
    assert_eq!(first[4..28], cue(1, 10));
    assert_eq!(
        first[52..],
        [&cue(2, 20)[..], &cue(3, 30), &[9, 9, 9]].concat()
    );
    assert_eq!(*second, bodies(file, b"cue ")[1]);
}

#[test]
fn notes_and_chunks_that_are_not_the_samples_are_copied_byte_for_byte() {
    // A note about a cue point the file has none of, whose padding is not nothing, the
    // bytes after the last note of a list, and an odd chunk of another kind whose
    // padding is not nothing.
    let mut list = adtl(&[(b"labl", 1, b"One\0")]);
    riff::write(&mut list, b"note", b"\x21\0\0\0nothing has 33\0");
    *list.last_mut().unwrap() = 0x66;
    list.extend_from_slice(&[1, 2, 3]);
    let mut file = silent(
        1_000,
        &[
            (b"cue ", &cues(1, &[(1, 10)], &[])),
            (b"LIST", &list),
            (b"xyzw", b"other"),
        ],
    );
    *file.last_mut().unwrap() = 0x55;
    let restated = restating(&file, &SampleMetadata::default());
    assert_eq!(states(&restated), SampleMetadata::default());
    let orphan = b"note\x13\0\0\0\x21\0\0\0nothing has 33\0\x66";
    let lists = bodies(&restated, b"LIST");
    assert_eq!(lists, [[&b"adtl"[..], orphan, &[1, 2, 3]].concat()]);
    assert!(restated.ends_with(b"xyzw\x05\0\0\0other\x55"));
}

#[test]
fn a_chunk_the_file_lacks_is_added_only_when_it_says_something() {
    // With the key and the tuning gone, `inst` says nothing, and nor would a `smpl`.
    let file = &odd_files()[4];
    let nothing = SampleMetadata::default();
    let restated = restating(file, &nothing);
    assert_eq!(states(&restated), nothing);
    assert_eq!(names(&restated), [*b"fmt ", *b"data"]);
}

#[test]
fn a_slice_taken_out_goes_with_its_cue_point_and_what_is_noted_of_it() {
    let points = cues(3, &[(1, 100), (2, 200), (3, 999_999)], &[]);
    let notes = adtl(&[(b"labl", 2, b"Two\0"), (b"labl", 3, b"Three\0")]);
    let file = silent(1_000, &[(b"cue ", &points), (b"LIST", &notes)]);
    let was = states(&file);
    assert_eq!(was.slices, sliced(&[(100, ""), (200, "Two")]));
    let fewer = with(&was, |stated| stated.slices = sliced(&[(100, "")]));
    let restated = restating(&file, &fewer);
    assert_eq!(states(&restated), fewer);
    assert_eq!(
        bodies(&restated, b"cue "),
        [cues(2, &[(1, 100), (3, 999_999)], &[])]
    );
    assert_eq!(
        bodies(&restated, b"LIST"),
        [adtl(&[(b"labl", 3, b"Three\0")])]
    );
}

#[test]
fn a_slice_taken_out_goes_with_its_cue_point_where_that_would_not_be_read_as_one() {
    // Sixty-five cue points, ten frames apart: the first sixty-four are the slices. The
    // last slice is taken out and one put in before it, so the slices are as many as a
    // sample holds, and the point the last was read from would not be read as one.
    let points: Vec<(u32, u32)> = (0..65).map(|n| (n + 1, n * 10)).collect();
    let file = silent(1_000, &[(b"cue ", &cues(65, &points, &[]))]);
    let was = states(&file);
    assert_eq!(was.slices.len(), 64);
    let full = with(&was, |stated| {
        let mut frames: Vec<usize> = (0..63).map(|n| n * 10).collect();
        frames.push(5);
        frames.sort_unstable();
        stated.slices = frames.iter().map(|frame| slice(*frame, "")).collect();
    });
    let restated = restating(&file, &full);
    assert_eq!(states(&restated), full);
    let ids = cue_ids(&restated);
    assert!(!ids.contains(&64) && ids.contains(&65), "{ids:?}");

    // A slice's cue point last among the most that are read, after many past the audio.
    // Once a slice is put in, the points before it are as many as are read.
    let mut points = vec![(1, 100)];
    points.extend((2..MOST_CUES as u32).map(|n| (n, 1_000 + n)));
    points.push((MOST_CUES as u32, 200));
    let file = silent(1_000, &[(b"cue ", &cues(MOST_CUES as u32, &points, &[]))]);
    assert_eq!(states(&file).slices, sliced(&[(100, ""), (200, "")]));
    let moved = SampleMetadata {
        slices: sliced(&[(100, ""), (300, "")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&file, &moved);
    assert_eq!(states(&restated), moved);
    let ids = cue_ids(&restated);
    assert!(!ids.contains(&(MOST_CUES as u32)), "{}", ids.len());
}

#[test]
fn a_cue_chunk_with_nothing_to_change_is_copied_as_it_was_whatever_its_count_says() {
    // The first declares three cue points and holds one, past the audio. The second holds
    // the slice's.
    let first = cues(3, &[(7, 5_000)], &[]);
    let second = cues(1, &[(1, 100)], &[]);
    let file = silent(1_000, &[(b"cue ", &first), (b"cue ", &second)]);
    assert_eq!(states(&file).slices, sliced(&[(100, "")]));
    let restated = restating(&file, &SampleMetadata::default());
    assert_eq!(states(&restated), SampleMetadata::default());
    assert_eq!(bodies(&restated, b"cue "), [first, cues(0, &[], &[])]);
}

#[test]
fn another_programs_later_smpl_stays_while_the_samples_says_something_by_its_loop_alone() {
    let sample = smpl(60, &[[1, 0, 10, 499, 0, 0]], &[]);
    let theirs = smpl(72, &[], &[]);
    let file = silent(1_000, &[(b"smpl", &sample), (b"smpl", &theirs)]);
    let was = states(&file);
    let looped = Loop::new(SampleLoopMode::Forward, 10, 500);
    assert_eq!((was.tuning, was.looped), (tuned(60, 0.0), looped));
    let unkeyed = with(&was, |stated| stated.tuning = Tuning::default());
    let restated = restating(&file, &unkeyed);
    assert_eq!(states(&restated), unkeyed);
    assert_eq!(bodies(&restated, b"smpl").get(1), Some(&theirs));
}

#[test]
fn a_cue_chunk_and_an_adtl_list_left_with_nothing_stay() {
    let file = silent(
        1_000,
        &[
            (b"cue ", &cues(1, &[(1, 100)], &[])),
            (b"LIST", &adtl(&[(b"labl", 1, b"One\0")])),
        ],
    );
    let restated = restating(&file, &SampleMetadata::default());
    assert_eq!(states(&restated), SampleMetadata::default());
    assert_eq!(bodies(&restated, b"cue "), [vec![0; 4]]);
    assert_eq!(bodies(&restated, b"LIST"), [b"adtl".to_vec()]);
}

#[test]
fn what_an_inst_holds_past_what_it_says_stays() {
    let file = silent(1_000, &[(b"inst", &[60, 0, 3, 0, 127, 0, 127, 9, 9])]);
    let ranged = with(&states(&file), |stated| stated.keys = KeyRange::new(36, 72));
    let restated = restating(&file, &ranged);
    assert_eq!(
        bodies(&restated, b"inst"),
        [vec![60, 0, 3, 36, 72, 0, 127, 9, 9]]
    );
    let retuned = with(&states(&file), |stated| stated.tuning = tuned(62, 0.0));
    let restated = restating(&file, &retuned);
    assert_eq!(
        bodies(&restated, b"inst"),
        [vec![62, 0, 3, 0, 127, 0, 127, 9, 9]]
    );
    // One too short to give keys and velocities is made long enough to, with no gain.
    let short = silent(1_000, &[(b"inst", &[60, 5])]);
    let ranged = with(&states(&short), |stated| {
        stated.keys = KeyRange::new(36, 72)
    });
    let restated = restating(&short, &ranged);
    assert_eq!(bodies(&restated, b"inst"), [vec![60, 5, 0, 36, 72, 0, 127]]);
}

#[test]
fn labels_are_written_in_the_first_adtl_list_alone() {
    let mut info = b"INFO".to_vec();
    riff::write(&mut info, b"INAM", b"Name\0");
    let second = adtl(&[(b"note", 1, b"n\0"), (b"labl", 1, b"Also\0")]);
    let file = silent(
        1_000,
        &[
            (b"cue ", &cues(1, &[(1, 10)], &[])),
            (b"LIST", &adtl(&[(b"labl", 1, b"One\0")])),
            (b"LIST", &info),
            (b"LIST", &second),
        ],
    );
    let stated = SampleMetadata {
        slices: sliced(&[(10, "Uno"), (20, "Two")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&file, &stated);
    assert_eq!(states(&restated), stated);
    // The label the slice's replaces goes from the second list as well, and nothing is
    // written in its place there.
    let first = adtl(&[(b"labl", 1, b"Uno\0"), (b"labl", 2, b"Two\0")]);
    let second = adtl(&[(b"note", 1, b"n\0")]);
    assert_eq!(bodies(&restated, b"LIST"), [first, info, second]);
}

#[test]
fn a_new_smpl_gives_the_sample_period_of_its_audio() {
    let data = vec![0; 2_000];
    let file = wave_of(&[(b"fmt ", &format(1, 1, 44_100, 16)), (b"data", &data)]);
    let looped = SampleMetadata {
        looped: Loop::new(SampleLoopMode::Forward, 10, 500),
        ..SampleMetadata::default()
    };
    let restated = restating(&file, &looped);
    assert_eq!(states(&restated), looped);
    let smpl = &bodies(&restated, b"smpl")[0];
    // A billion nanoseconds a second, over 44,100 frames.
    assert_eq!(le_u32(smpl, 8), Some(22_675));
}

#[test]
fn what_is_stated_past_the_end_is_written_inside_the_audio() {
    let file = silent(1_000, &[(b"cue ", &cues(1, &[(1, 10)], &[]))]);
    let stated = SampleMetadata {
        looped: Loop::new(SampleLoopMode::Forward, 900, 5_000),
        slices: sliced(&[(10, ""), (999, "Last"), (1_000, "At"), (5_000, "Far")]),
        ..SampleMetadata::default()
    };
    let restated = restating(&file, &stated);
    let frames: Vec<usize> = cue_points(&restated)
        .iter()
        .map(|point| point.frame)
        .collect();
    assert_eq!(frames, [10, 999]);
    let looped = [3, 0, 900, 999, 0, 0];
    assert_eq!(bodies(&restated, b"smpl")[0][36..], words(&looped));
    // So a file restated is given back as it is when restated to state the same again.
    assert_eq!(restating(&restated, &stated), restated);
}

#[test]
fn a_smpl_declares_the_loops_it_holds_once_they_change() {
    // One that declares more loops than it holds, and bytes after its loop.
    let played = [1, 0, 10, 499, 0, 0];
    let mut more = smpl(60, &[played], b"0123456789");
    more[28..32].copy_from_slice(&3_u32.to_le_bytes());
    let file = silent(1_000, &[(b"smpl", &more)]);
    let looped = with(&states(&file), |stated| {
        stated.looped = Loop::new(SampleLoopMode::PingPong, 20, 400);
    });
    let restated = restating(&file, &looped);
    assert_eq!(states(&restated), looped);
    assert_eq!(
        bodies(&restated, b"smpl"),
        [smpl(60, &[[1, 1, 20, 399, 0, 0]], b"0123456789")]
    );
    // One that declares none holds what follows its header as bytes of its own, which
    // stay after the loop that is stated.
    let mut none = smpl(60, &[played], &[]);
    none[28..32].copy_from_slice(&0_u32.to_le_bytes());
    let file = silent(1_000, &[(b"smpl", &none)]);
    assert_eq!(states(&file).looped, None);
    let restated = restating(&file, &looped);
    assert_eq!(states(&restated), looped);
    let ours = [2, 1, 20, 399, 0, 0];
    assert_eq!(
        bodies(&restated, b"smpl"),
        [smpl(60, &[ours], &words(&played))]
    );
}

#[test]
fn what_follows_the_last_chunk_stays_and_a_chunk_cut_off_is_closed() {
    // The bytes at the end of a file that are too few to be a chunk stay.
    let file = &odd_files()[13];
    let stated = with(&states(file), |stated| stated.tuning = tuned(30, 0.0));
    let restated = restating(file, &stated);
    assert_eq!(states(&restated), stated);
    assert!(restated.ends_with(b"tail"));
    // A chunk cut off at the end is closed, so that what is written after it is not read
    // as part of it.
    let file = &odd_files()[12];
    let stated = with(&states(file), |stated| stated.tuning = tuned(30, 0.0));
    let restated = restating(file, &stated);
    assert_eq!(states(&restated), stated);
    assert_eq!(bodies(&restated, b"JUNK"), [b"only some"]);
}

#[test]
fn every_slice_is_written_under_its_own_identity_and_a_new_one_under_one_unused() {
    // Two slices that share an identity: the label of one is changed and the other's is
    // not. Each is given an identity of its own.
    let file = &odd_files()[7];
    let was = states(file);
    assert_eq!(was.slices, sliced(&[(0, "A"), (500, "A")]));
    let renamed = with(&was, |stated| {
        stated.slices = sliced(&[(0, "B"), (500, "A")])
    });
    let restated = restating(file, &renamed);
    assert_eq!(states(&restated), renamed);
    identities_hold(file, &restated);
    assert_eq!(cue_ids(&restated), [1, 2]);

    // A slice shares its identity with a cue point that is the file's: it is given its
    // own, and the label the file gives that identity stays.
    let file = &odd_files()[6];
    let added = with(&states(file), |stated| {
        stated.slices = sliced(&[(0, "A"), (100, "")])
    });
    let restated = restating(file, &added);
    assert_eq!(states(&restated), added);
    identities_hold(file, &restated);
    let theirs = |p: &Point| (p.id, p.frame, p.read) == (5, 999_999, true);
    assert!(cue_points(&restated).iter().any(theirs));
    assert!(all_notes(&restated).contains(&note(b"labl", 5, b"A\0")));

    // A slice kept keeps its cue point's identity, which ties it to the loop that has it
    // too; one added is under no identity the file gives anything: not of a cue point,
    // a loop or what a note is about.
    let looped = [[1, 0, 10, 499, 0, 0], [2, 2, 600, 899, 0, 0]];
    let file = silent(
        1_000,
        &[
            (b"smpl", &smpl(60, &looped, &[])),
            (b"cue ", &cues(1, &[(1, 100)], &[])),
            (
                b"LIST",
                &adtl(&[(b"labl", 1, b"One\0"), (b"note", 3, b"\0")]),
            ),
        ],
    );
    let added = with(&states(&file), |stated| {
        stated.slices = sliced(&[(100, "One"), (300, "")])
    });
    let restated = restating(&file, &added);
    assert_eq!(states(&restated), added);
    assert_eq!(cue_ids(&restated), [1, 4]);
    identities_hold(&file, &restated);
    // A slice moved is a new cue point too.
    let moved = with(&states(&file), |stated| {
        stated.slices = sliced(&[(300, "One")])
    });
    let restated = restating(&file, &moved);
    assert_eq!(states(&restated), moved);
    assert_eq!(cue_ids(&restated), [4]);
    identities_hold(&file, &restated);

    // A loop that is new is under an identity no cue point and no other loop has.
    let file = silent(
        1_000,
        &[
            (b"smpl", &smpl(60, &[[1, 2, 600, 899, 0, 0]], &[])),
            (b"cue ", &cues(1, &[(2, 100)], &[])),
        ],
    );
    let looped = with(&states(&file), |stated| {
        stated.looped = Loop::new(SampleLoopMode::Forward, 10, 500);
        stated.slices = sliced(&[(100, ""), (200, "")]);
    });
    let restated = restating(&file, &looped);
    assert_eq!(states(&restated), looped);
    assert_eq!(
        sample_smpl(&restated).and_then(|body| first_played(&body)),
        Some(4)
    );
    identities_hold(&file, &restated);
}

#[test]
fn a_file_longer_than_a_samples_may_be_is_not_restated() {
    let most = MAX_SAMPLE_FILE_BYTES as usize;
    // A file longer than that already, though it would be given back as it is.
    let mut long = silent(8, &[]);
    long.resize(most + 1, 0);
    let refused = restate(&long, &SampleMetadata::default());
    assert_eq!(
        refused,
        Err(Unrestated::TooLarge {
            bytes: most as u64 + 1
        })
    );
    drop(long);

    // A file of as much audio as a sample may hold, and of one chunk more that takes it
    // to ten bytes short of the most: a slice would take it past.
    let data = MOST_SAMPLES * 2;
    let mut near = riff::begin_wave(most);
    riff::write(&mut near, b"fmt ", &format(1, 1, 48_000, 16));
    riff::open(&mut near, b"data", data);
    near.resize(near.len() + data, 0);
    let junk = most - 10 - near.len() - 8;
    riff::open(&mut near, b"JUNK", junk);
    near.resize(most - 10, 0);
    let length = (near.len() - 8) as u32;
    near[4..8].copy_from_slice(&length.to_le_bytes());
    assert_eq!(
        restate(&near, &SampleMetadata::default()).map(|r| r.wave.len()),
        Ok(most - 10)
    );
    let sliced = SampleMetadata {
        slices: sliced(&[(0, "")]),
        ..SampleMetadata::default()
    };
    let grown = most - 10 + 8 + 4 + 24;
    assert_eq!(
        restate(&near, &sliced),
        Err(Unrestated::TooLarge {
            bytes: grown as u64
        })
    );
    drop(near);

    // At a smaller most, the same holds to the byte.
    let file = silent(1_000, &[]);
    let longest = restating(&file, &sliced);
    let most = longest.len();
    assert_eq!(restated(&file, &sliced, most).map(|r| r.wave), Ok(longest));
    let refused = restated(&file, &sliced, most - 1);
    assert_eq!(refused, Err(Unrestated::TooLarge { bytes: most as u64 }));
    let was = states(&file);
    assert_eq!(
        restated(&file, &was, file.len()).map(|r| r.wave),
        Ok(file.clone())
    );
    let refused = restated(&file, &was, file.len() - 1);
    assert_eq!(
        refused,
        Err(Unrestated::TooLarge {
            bytes: file.len() as u64
        })
    );
}

#[test]
fn what_is_not_a_wav_of_a_sample_with_plain_numbers_is_not_restated() {
    let nothing = SampleMetadata::default();
    for not_a_wave in [&b"OggS"[..], b"", &aiff(1, &[0; 8], &[])] {
        assert_eq!(restate(not_a_wave, &nothing), Err(Unrestated::NotWave));
    }
    let empty = wave_of(&[(b"fmt ", &format(1, 1, 48_000, 16)), (b"data", &[])]);
    assert_eq!(
        restate(&empty, &nothing),
        Err(Unrestated::Undecoded(Undecoded::NoFrames))
    );
    let slow = wave_of(&[(b"fmt ", &format(1, 1, 3_999, 16)), (b"data", &[0; 8])]);
    assert_eq!(
        restate(&slow, &nothing),
        Err(Unrestated::Undecoded(Undecoded::Rate(3_999)))
    );
    // Audio that is coded, and so says how long it is only once decoded.
    let law = wave_of(&[(b"fmt ", &format(6, 1, 8_000, 8)), (b"data", &[0; 8])]);
    assert_eq!(restate(&law, &nothing), Err(Unrestated::Coded(6)));
    let ogg = wave_of(&[
        (b"fmt ", &format(0x674f, 1, 48_000, 16)),
        (b"data", b"OggS"),
    ]);
    assert_eq!(restate(&ogg, &nothing), Err(Unrestated::Coded(0x674f)));
    // A format that gives its tag after the rest, of A-law.
    let mut extensible = format(0xFFFE, 1, 8_000, 8);
    extensible.extend_from_slice(&22_u16.to_le_bytes());
    extensible.extend_from_slice(&[8, 0, 0, 0, 0, 0]);
    extensible.extend_from_slice(&6_u16.to_le_bytes());
    extensible.extend_from_slice(&[0; 14]);
    let law = wave_of(&[(b"fmt ", &extensible), (b"data", &[0; 8])]);
    assert_eq!(restate(&law, &nothing), Err(Unrestated::Coded(6)));
    // Plain numbers of any width are restated.
    for (form, bits) in [(1, 8), (1, 24), (1, 32), (3, 32), (3, 64)] {
        let data = vec![0; usize::from(bits / 8) * 100];
        let file = wave_of(&[(b"fmt ", &format(form, 1, 48_000, bits)), (b"data", &data)]);
        let sliced = SampleMetadata {
            slices: sliced(&[(50, "Half")]),
            ..SampleMetadata::default()
        };
        assert_eq!(states(&restating(&file, &sliced)), sliced, "{form} {bits}");
    }
}

/// Numbers that look random, the same on every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number below `n`.
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    fn of<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u64) as usize]
    }

    /// Up to `most` bytes of anything.
    fn bytes(&mut self, most: u64) -> Vec<u8> {
        let count = self.below(most + 1);
        (0..count).map(|_| self.next() as u8).collect()
    }
}

/// A `smpl` as another program might write one, for audio of `frames` frames.
fn made_smpl(dice: &mut Dice, frames: u32) -> Vec<u8> {
    if dice.one_in(8) {
        return dice.bytes(35);
    }
    let count = dice.below(4);
    let loops: Vec<u32> = (0..count)
        .flat_map(|_| {
            let start = dice.below(u64::from(frames) + 40) as u32;
            let last = start + dice.of(&[0, 1, 2, 50, 400]);
            let last = last.saturating_sub(dice.of(&[0, 0, 0, 3]));
            let id = match dice.one_in(10) {
                true => u32::MAX,
                false => dice.below(12) as u32,
            };
            [
                id,
                dice.of(&[0, 0, 1, 2]),
                start,
                last,
                0,
                dice.below(3) as u32,
            ]
        })
        .collect();
    let declared = match dice.below(8) {
        0 => u32::MAX,
        1 => count as u32 + 2,
        2 => (count as u32).saturating_sub(1),
        _ => count as u32,
    };
    let key = dice.of(&[0, 36, 60, 60, 127, 128, u32::MAX, u32::MAX]);
    let above = match dice.below(4) {
        0 => dice.next() as u32,
        1 => 1 << 31,
        _ => 0,
    };
    let maker = dice.of(&[0, 0x47]);
    let header = [maker, 0, 20_833, key, above, 0, 0, declared, 0];
    [words(&header), words(&loops), dice.bytes(9)].concat()
}

/// An `inst` as another program might write one.
fn made_inst(dice: &mut Dice) -> Vec<u8> {
    let key = dice.of(&[0, 48, 60, 127, 200, 255, 255]);
    let fine = dice.of(&[0, 0, 10, 100, 0xF6, 0x80]);
    let ranges = match dice.below(4) {
        0 => [0, 0, 0, 0],
        1 => [0, 0, dice.of(&[0, 1]), 127],
        _ => [0, 127, 36, 72].map(|byte: u8| byte.wrapping_add(dice.of(&[0, 0, 1, 80]))),
    };
    let body = [
        key,
        fine,
        dice.of(&[0, 0, 3]),
        ranges[0],
        ranges[1],
        ranges[2],
        ranges[3],
        9,
        9,
    ];
    body[..dice.of(&[0, 1, 2, 5, 7, 7, 7, 8, 9])].to_vec()
}

/// A `cue ` chunk as another program might write one, for audio of `frames` frames.
fn made_cues(dice: &mut Dice, frames: u32) -> Vec<u8> {
    if dice.one_in(12) {
        return dice.bytes(3);
    }
    let count = match dice.one_in(150) {
        true => dice.of(&[MOST_CUES - 1, MOST_CUES, MOST_CUES + 1, MOST_CUES + 40]) as u32,
        false => dice.of(&[0, 1, 3, 10, 70, 100]),
    };
    let mut frame = 0;
    let mut points = Vec::with_capacity(count as usize * 24);
    for _ in 0..count {
        let id = match dice.below(12) {
            0 => u32::MAX,
            1..=4 => dice.below(6) as u32,
            _ => dice.below(40) as u32,
        };
        frame = match dice.below(5) {
            0 => frame,
            1 => dice.below(u64::from(frames) + 200) as u32,
            _ => frame + dice.below(30) as u32,
        };
        // Some give where a cue point is by its place in the play order alone.
        let offset = if dice.one_in(4) { 0 } else { frame };
        points.extend(
            [
                words(&[id, frame]),
                b"data".to_vec(),
                words(&[0, 0, offset]),
            ]
            .concat(),
        );
    }
    let declared = match dice.below(7) {
        0 => 0,
        1 => count.saturating_sub(2),
        2 => count + 3,
        3 => u32::MAX,
        _ => count,
    };
    [words(&[declared]), points, dice.bytes(5)].concat()
}

/// An `adtl` list as another program might write one.
fn made_adtl(dice: &mut Dice) -> Vec<u8> {
    let texts: [&[u8]; 7] = [
        b"Kick\0",
        b"",
        b"\0",
        b"Snare\r\n1\0",
        b"Hat\0what follows",
        b"\x07\0",
        b"a label longer than any a slice may have, by far\0",
    ];
    let mut list = match dice.below(12) {
        0 => b"INFO".to_vec(),
        1 => return dice.bytes(3),
        _ => b"adtl".to_vec(),
    };
    for _ in 0..dice.below(12) {
        let id = match dice.one_in(15) {
            true => u32::MAX,
            false => dice.below(45) as u32,
        };
        let (kind, text): (&[u8; 4], Vec<u8>) = match dice.below(8) {
            0..=3 => (b"labl", dice.of(&texts).to_vec()),
            4 => (b"note", b"a note\0".to_vec()),
            5 => (b"ltxt", [words(&[100, 0x7267_6E20]), vec![0; 8]].concat()),
            6 => (b"file", vec![0; 5]),
            _ => (b"xyzw", dice.bytes(5)),
        };
        let body = match dice.one_in(10) {
            true => dice.bytes(3),
            false => [&id.to_le_bytes()[..], &text].concat(),
        };
        riff::write(&mut list, kind, &body);
        if body.len() % 2 == 1 && dice.one_in(3) {
            // Padding that is not nothing.
            *list.last_mut().unwrap() = 0x55;
        }
    }
    if dice.one_in(4) {
        list.extend(dice.bytes(7));
    }
    list
}

/// A WAV as another program might write one: a few frames of audio of plain numbers,
/// and chunks that state things of it, oddly: padding that is not nothing, a length
/// that is not the file's, a last chunk cut off, and bytes after it.
fn made_up(dice: &mut Dice) -> Vec<u8> {
    let frames = dice.of(&[3, 40, 700, 1_000]);
    let channels = dice.of(&[1, 2]);
    let (form, bits) = dice.of(&[(1, 16), (1, 16), (1, 16), (1, 8), (1, 24), (3, 32)]);
    let data: Vec<u8> = (0..frames * u32::from(channels) * u32::from(bits / 8))
        .map(|_| dice.next() as u8)
        .collect();
    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for _ in 0..dice.below(3) {
        chunks.push((*b"smpl", made_smpl(dice, frames)));
    }
    for _ in 0..dice.below(3) {
        chunks.push((*b"inst", made_inst(dice)));
    }
    for _ in 0..dice.below(3) {
        chunks.push((*b"cue ", made_cues(dice, frames)));
    }
    for _ in 0..dice.below(3) {
        chunks.push((*b"LIST", made_adtl(dice)));
    }
    if dice.one_in(3) {
        chunks.push((*b"JUNK", dice.bytes(9)));
    }
    for index in (1..chunks.len()).rev() {
        chunks.swap(index, dice.below(index as u64 + 1) as usize);
    }
    let at = dice.below(chunks.len() as u64 + 1) as usize;
    chunks.insert(at, (*b"data", data));
    chunks.insert(0, (*b"fmt ", format(form, channels, 48_000, bits)));
    let mut wave = riff::begin_wave(riff::HEADER);
    for (id, body) in &chunks {
        riff::write(&mut wave, id, body);
        if body.len() % 2 == 1 && dice.one_in(3) {
            if let Some(pad) = wave.last_mut() {
                *pad = dice.of(&[1, 0x55, 0xFF]);
            }
        }
    }
    if dice.one_in(8) {
        let cut = dice.below(12) as usize;
        wave.truncate(wave.len() - cut.min(wave.len() - riff::HEADER));
    }
    if dice.one_in(6) {
        wave.extend(dice.bytes(7));
    }
    let length = match dice.one_in(6) {
        true => dice.next() as u32,
        false => wave.len() as u32 - 8,
    };
    wave[4..8].copy_from_slice(&length.to_le_bytes());
    wave
}

/// What a sample states changed as a musician might change it, at random.
fn made_edit(dice: &mut Dice, was: &SampleMetadata, frames: usize) -> SampleMetadata {
    let mut stated = was.clone();
    let mut slices = stated.slices.to_vec();
    let frame = |dice: &mut Dice| dice.below(frames as u64 + 20) as usize;
    for _ in 0..1 + dice.below(3) {
        match dice.below(12) {
            0 => {
                let key = match dice.one_in(5) {
                    true => None,
                    false => MidiNote::new(dice.of(&[0, 0, 1, 60, 126, 127])),
                };
                let cents = match dice.below(4) {
                    0 => dice.of(&[-50.0, 50.0, 0.1, -0.1, 1e-9, -1e-9, 0.25]),
                    1 => 0.0,
                    _ => dice.below(20_001) as f64 / 100.0 - 100.0,
                };
                stated.tuning = Tuning::nearest(key, cents);
            }
            1 => stated.keys = KeyRange::new(dice.of(&[0, 0, 36]), dice.of(&[0, 72, 127])),
            2 => stated.velocities = MidiVelocities::new(dice.of(&[0, 1, 64]), 127),
            3 => stated.velocities = None,
            4 => stated.looped = None,
            5 => {
                let (start, end) = (frame(dice), frame(dice));
                let mode = dice.of(&[SampleLoopMode::Forward, SampleLoopMode::PingPong]);
                stated.looped = Loop::new(mode, start, end);
            }
            6 if !slices.is_empty() => {
                let index = dice.below(slices.len() as u64) as usize;
                slices[index].label = SliceLabel::salvaged("Renamed").filter(|_| dice.one_in(2));
            }
            7 if !slices.is_empty() => {
                let index = dice.below(slices.len() as u64) as usize;
                slices[index].frame = frame(dice);
            }
            8 if !slices.is_empty() => {
                slices.remove(dice.below(slices.len() as u64) as usize);
            }
            9 => slices.clear(),
            _ => slices.push(slice(frame(dice), dice.of(&["", "New"]))),
        }
    }
    stated.slices = slices.into_iter().collect();
    stated
}

#[test]
fn every_rule_holds_of_many_files_and_many_changes_to_what_they_state() {
    let mut dice = Dice(0x5EED_CAFE_F00D_1234);
    let (mut decoded, mut changes) = (0, 0);
    for index in 0..500 {
        let file = made_up(&mut dice);
        let sample = match decode(file.clone(), None) {
            Ok(sample) => sample,
            Err(undecoded) => {
                let refused = restate(&file, &SampleMetadata::default());
                assert_eq!(refused, Err(Unrestated::Undecoded(undecoded)), "{index}");
                continue;
            }
        };
        decoded += 1;
        let (was, frames) = (sample.stated().clone(), sample.frames());
        // What the file states gives back the file.
        let same = restate(&file, &was).unwrap();
        assert_eq!(
            (same.wave, same.stated),
            (file.clone(), was.clone()),
            "{index}"
        );
        for _ in 0..4 {
            let stated = made_edit(&mut dice, &was, frames);
            let restated = restating(&file, &stated);
            // It reads back as the sample states, as far as a WAV holds it.
            let context = format!("{index}: {stated:?}");
            reads_as(&states(&restated), &expected(frames, &stated), &context);
            // Restated again, it is as it was.
            assert_eq!(restating(&restated, &stated), restated, "{context}");
            // Identities are its own, and new ones fresh.
            if stated.clone().within(frames).slices != was.slices {
                identities_hold(&file, &restated);
            }
            // What else it held is kept, unless it would be read as the sample's.
            kept_holds(&file, &restated, &stated, frames, 2);
            changes += usize::from(restated != file);
        }
    }
    assert!(decoded > 380 && changes > 1_200, "{decoded} {changes}");
}
