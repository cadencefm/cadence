//! The rules a restated WAV is held to, each by a test, and every one of them over many
//! WAVs made up from dice, written oddly as other programs might write them.

use super::{encode, restate, restated, Unwritten};
use crate::decode;
use crate::fixture::{aiff, appended, format, noted, slice, stereo, tone, wave_of, words};
use crate::riff::{self, le_u32, Chunks};
use crate::stated::cues::MOST_CUES;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::{KeyRange, MidiVelocities};
use cadence_sound::sample::{
    FineTune, Loop, SampleMetadata, SampleSlice, SliceLabel, Slices, Undecoded,
};

/// What a WAV states of its sample.
fn states(wave: &[u8]) -> SampleMetadata {
    decode(wave.to_vec(), None).unwrap().stated().clone()
}

/// A WAV of `frames` frames of silence in one channel at 48 kHz, with these chunks after
/// its audio.
fn wave(frames: usize, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let (format, data) = (format(1, 1, 48_000, 16), vec![0; frames * 2]);
    let mut all: Vec<(&[u8; 4], &[u8])> = vec![(b"fmt ", &format), (b"data", &data)];
    all.extend_from_slice(chunks);
    wave_of(&all)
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

/// One cue point, at a frame of the data.
fn cue(id: u32, frame: u32) -> Vec<u8> {
    [words(&[id, frame]), b"data".to_vec(), words(&[0, 0, frame])].concat()
}

/// The body of a `cue ` chunk that declares `declared` cue points and holds these, each
/// an identity and a frame, then these bytes.
fn cues(declared: u32, points: &[(u32, u32)], after: &[u8]) -> Vec<u8> {
    let points = points.iter().flat_map(|(id, frame)| cue(*id, *frame));
    [words(&[declared]), points.collect(), after.to_vec()].concat()
}

/// The body of an `adtl` list of these notes: each its kind, the identity it is about,
/// and its text.
fn adtl(notes: &[(&[u8; 4], u32, &[u8])]) -> Vec<u8> {
    let mut list = b"adtl".to_vec();
    for (kind, id, text) in notes {
        noted(&mut list, kind, *id, text);
    }
    list
}

/// The notes of an `adtl` list, each its kind and its body.
fn notes(list: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let notes = Chunks::after(list, 4);
    notes.map(|note| (note.id, note.body.to_vec())).collect()
}

/// The body of a `smpl` chunk of a sample at 48 kHz recorded at `key`, with these loops,
/// each its identity, its kind, its first and last frames, its fraction and its play
/// count, then these bytes.
fn smpl(key: u32, loops: &[[u32; 6]], after: &[u8]) -> Vec<u8> {
    let header = [0, 0, 20_833, key, 0, 0, 0, loops.len() as u32, 0];
    let loops: Vec<u8> = loops.iter().flat_map(|looped| words(looped)).collect();
    [words(&header), loops, after.to_vec()].concat()
}

/// Slices at these frames, with these labels.
fn sliced(slices: &[(usize, &str)]) -> Slices {
    let slices = slices.iter().map(|(frame, label)| slice(*frame, label));
    slices.collect()
}

/// What a WAV that states `was` of a sample of `frames` reads back as once restated to
/// state `stated`: `stated` kept inside the audio, with its key, tuning, keys and
/// velocities as a file holds them where any of them is changed.
fn expected(frames: usize, was: &SampleMetadata, stated: &SampleMetadata) -> SampleMetadata {
    let stated = stated.clone().within(frames);
    let tuning =
        |stated: &SampleMetadata| (stated.root, stated.fine, stated.keys, stated.velocities);
    if tuning(was) == tuning(&stated) {
        return stated;
    }
    let held = states(&encode(&tone(frames), &stated).unwrap());
    SampleMetadata {
        looped: stated.looped,
        slices: stated.slices,
        ..held
    }
}

/// Every cue point a WAV's `cue ` chunks hold, declared or not: its identity, the frame it
/// is at, and whether it is read.
fn cue_points(wave: &[u8]) -> Vec<(u32, usize, bool)> {
    let mut points = Vec::new();
    let mut declared_before = 0;
    for chunk in riff::wave(wave)
        .unwrap()
        .filter(|chunk| &chunk.id == b"cue ")
    {
        let declared = le_u32(chunk.body, 0).unwrap_or(0) as usize;
        let (slots, _) = chunk.body.get(4..).unwrap_or_default().as_chunks::<24>();
        for (index, slot) in slots.iter().enumerate() {
            let word = |at| le_u32(slot, at).unwrap();
            let (id, position, offset) = (word(0), word(4), word(20));
            let frame = if offset > 0 || position == 0 {
                offset
            } else {
                position
            };
            let read = index < declared && declared_before < MOST_CUES;
            declared_before += usize::from(index < declared);
            points.push((id, frame as usize, read));
        }
    }
    points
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

/// Every identity a WAV gives anything: its cue points, its loops, and the cue points
/// its notes are about.
fn given(wave: &[u8]) -> Vec<u32> {
    let mut ids: Vec<u32> = cue_points(wave).iter().map(|point| point.0).collect();
    ids.extend(loop_identities(wave));
    for list in bodies(wave, b"LIST")
        .iter()
        .filter(|list| list.starts_with(b"adtl"))
    {
        for note in Chunks::after(list, 4) {
            if [b"labl", b"note", b"ltxt", b"file"].contains(&&note.id) {
                ids.extend(le_u32(note.body, 0));
            }
        }
    }
    ids
}

/// The identity of the sample's loop in a WAV: the first of the first `smpl` that is
/// long enough to say anything.
fn sample_loop_identity(wave: &[u8]) -> Option<u32> {
    let first = bodies(wave, b"smpl")
        .into_iter()
        .find(|body| body.len() >= 36)?;
    (le_u32(&first, 28)? > 0)
        .then(|| le_u32(&first, 36))
        .flatten()
}

/// Holds that each slice a restated WAV states is read from a cue point that no other
/// cue point shares an identity with, and that a slice not under its own cue point's
/// identity is under one the WAV before gave nothing.
fn slice_identities_hold(before: &[u8], after: &[u8]) {
    let read = states(after);
    let (points, was, given) = (cue_points(after), cue_points(before), given(before));
    for slice in read.slices.iter() {
        let from = points
            .iter()
            .find(|(_, frame, read)| *read && *frame == slice.frame);
        let id = from.map(|point| point.0).unwrap();
        let sharing = points.iter().filter(|point| point.0 == id).count();
        assert_eq!(sharing, 1, "the slice at {} shares {id}", slice.frame);
        let own = was.contains(&(id, slice.frame, true));
        assert!(
            own || !given.contains(&id),
            "the slice at {} took {id}",
            slice.frame
        );
    }
}

/// Holds that a restated WAV's loop, when it is not one the WAV before had, is under an
/// identity the WAV before gave nothing, and no cue point has.
fn loop_identity_holds(before: &[u8], after: &[u8]) {
    let looped = sample_loop_identity(after).filter(|_| states(after).looped.is_some());
    if let Some(id) = looped.filter(|id| !loop_identities(before).contains(id)) {
        assert!(!given(before).contains(&id), "the loop took {id}");
        assert!(cue_points(after).iter().all(|point| point.0 != id), "{id}");
    }
}

/// Holds both of the above.
fn identities_hold(before: &[u8], after: &[u8]) {
    slice_identities_hold(before, after);
    loop_identity_holds(before, after);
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
    let data: Vec<u8> = [1_000_i16; 2_000]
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
/// ten frames after the one before, and one more at the end of its audio. Each is
/// labelled with its number, and the third and the last but one have a note.
fn marked(marks: u32) -> Vec<u8> {
    let end = marks * 10;
    let at = (0..marks).map(|mark| mark * 10).chain([end]);
    let points: Vec<(u32, u32)> = (1..).zip(at).collect();
    let mut list = b"adtl".to_vec();
    for (id, _) in &points {
        noted(&mut list, b"labl", *id, format!("Mark {id}\0").as_bytes());
    }
    noted(&mut list, b"note", 3, b"early\0");
    noted(&mut list, b"note", marks, b"late\0");
    let cues = cues(marks + 1, &points, &[]);
    wave(end as usize, &[(b"cue ", &cues), (b"LIST", &list)])
}

#[test]
fn a_wav_is_restated_with_its_audio_and_its_other_chunks_as_they_were() {
    let audio = stereo(1_024);
    let first = SampleMetadata {
        root: MidiNote::new(36),
        looped: Loop::new(SampleLoopMode::Forward, 120, 820),
        slices: sliced(&[(0, "Kick"), (256, "Snare")]),
        ..SampleMetadata::default()
    };
    // A chunk of an odd length that says something else, after the rest.
    let wave = appended(encode(&audio, &first).unwrap(), b"JUNK", b"CUSTOM!");
    let second = SampleMetadata {
        root: MidiNote::new(48),
        looped: Loop::new(SampleLoopMode::PingPong, 100, 600),
        slices: sliced(&[(64, "Attack"), (500, "Tail")]),
        ..SampleMetadata::default()
    };
    let restated = restate(&wave, &second).unwrap();
    for kept in [b"fmt ", b"data", b"JUNK"] {
        assert_eq!(bodies(&restated, kept), bodies(&wave, kept));
    }
    assert_eq!(bodies(&restated, b"JUNK"), [b"CUSTOM!"]);
    let counted = [b"inst", b"smpl", b"cue ", b"LIST"].map(|id| bodies(&restated, id).len());
    assert_eq!(counted, [1; 4]);
    assert_eq!(le_u32(&restated, 4), Some(restated.len() as u32 - 8));
    assert_eq!(states(&restated), second);

    // Restated as stating nothing, it states nothing, and holds nothing that did.
    let nothing = restate(&wave, &SampleMetadata::default()).unwrap();
    assert_eq!(names(&nothing), [*b"fmt ", *b"data", *b"JUNK"]);
}

#[test]
fn a_wav_is_restated_keeping_what_its_chunks_say_beyond_what_a_sample_states() {
    let wave = said_more();
    let first = SampleMetadata {
        root: MidiNote::new(60),
        velocities: MidiVelocities::new(1, 127),
        looped: Loop::new(SampleLoopMode::Forward, 10, 500),
        slices: sliced(&[(100, "Kick"), (200, "Snare")]),
        ..SampleMetadata::default()
    };
    assert_eq!(states(&wave), first);

    let second = SampleMetadata {
        root: MidiNote::new(48),
        looped: Loop::new(SampleLoopMode::PingPong, 20, 400),
        slices: sliced(&[(100, "Kick!"), (300, "New")]),
        ..SampleMetadata::default()
    };
    let restated = restate(&wave, &second).unwrap();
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
    let nothing = restate(&wave, &SampleMetadata::default()).unwrap();
    assert_eq!(states(&nothing), SampleMetadata::default());
    let out = chunks(&nothing);
    assert_eq!(
        names(&nothing),
        [*b"fmt ", *b"smpl", *b"data", *b"inst", *b"LIST", *b"acid"]
    );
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
    assert_eq!(out[4], was[6]);
}

#[test]
fn a_loop_stated_comes_before_one_a_sampler_here_does_not_play() {
    // One that goes backward, and one of a single frame, which is no loop.
    for theirs in [[3, 2, 100, 799, 0, 0], [3, 0, 100, 100, 0, 0]] {
        let wave = wave(1_000, &[(b"smpl", &smpl(60, &[theirs], &[]))]);
        let was = states(&wave);
        assert_eq!(was.looped, None);
        let looped = SampleMetadata {
            looped: Loop::new(SampleLoopMode::Forward, 10, 500),
            ..was.clone()
        };
        let restated = restate(&wave, &looped).unwrap();
        assert_eq!(states(&restated), looped);
        // The loop is new, under an identity the file gives nothing.
        let ours = [1, 0, 10, 499, 0, 0];
        assert_eq!(bodies(&restated, b"smpl"), [smpl(60, &[ours, theirs], &[])]);
        // Stating none leaves it as it was.
        assert_eq!(restate(&wave, &was).unwrap(), wave);
    }
}

#[test]
fn with_no_loop_stated_the_files_other_loops_go_only_when_the_next_would_be_read() {
    let unlooped = |loops: &[[u32; 6]]| {
        let wave = wave(1_000, &[(b"smpl", &smpl(60, loops, b"rest"))]);
        let was = states(&wave);
        assert_eq!(was.looped, Loop::new(SampleLoopMode::Forward, 10, 500));
        let stated = SampleMetadata {
            looped: None,
            ..was.clone()
        };
        let restated = restate(&wave, &stated).unwrap();
        assert_eq!(states(&restated), stated);
        bodies(&restated, b"smpl")
    };
    // The sample's loop, then one a sampler here does not play and one it does: the
    // first of them is not read as the sample's, so both stay.
    let backward = [2, 2, 100, 799, 0, 0];
    let forward = [3, 0, 600, 899, 0, 4];
    assert_eq!(
        unlooped(&[[1, 0, 10, 499, 0, 0], backward, forward]),
        [smpl(60, &[backward, forward], b"rest")]
    );
    // The next is one a sampler here plays, so it would be read as the sample's: the
    // file's other loops go, and what follows them stays.
    assert_eq!(
        unlooped(&[[1, 0, 10, 499, 0, 0], forward, backward]),
        [smpl(60, &[], b"rest")]
    );
}

#[test]
fn a_wav_is_restated_keeping_the_cue_points_that_are_not_the_samples_slices() {
    // More cue points than a sample has slices, and than are read, and one past the
    // end of the audio: a sample holds the earliest it may have.
    for marks in [100, MOST_CUES as u32 + 1] {
        let wave = marked(marks);
        let was = states(&wave);
        let frames: Vec<_> = was.slices.iter().map(|s| s.frame).collect();
        assert_eq!(frames, (0..64).map(|n| n * 10).collect::<Vec<_>>());
        // Restated with another key, every cue point and every note is as it was.
        let keyed = SampleMetadata {
            root: MidiNote::new(48),
            ..was.clone()
        };
        let restated = restate(&wave, &keyed).unwrap();
        assert_eq!(states(&restated), keyed);
        for kept in [b"fmt ", b"data", b"cue ", b"LIST"] {
            assert_eq!(bodies(&restated, kept), bodies(&wave, kept));
        }
    }

    // With a slice renamed, the file's cue points stay, with their labels and notes.
    let wave = marked(100);
    let was = states(&wave);
    let mut slices: Vec<SampleSlice> = was.slices.to_vec();
    slices[1] = slice(10, "Snare");
    let renamed = SampleMetadata {
        slices: slices.into_iter().collect(),
        ..was.clone()
    };
    let restated = restate(&wave, &renamed).unwrap();
    assert_eq!(states(&restated), renamed);
    assert_eq!(bodies(&restated, b"cue "), bodies(&wave, b"cue "));
    let list = &bodies(&restated, b"LIST")[0];
    assert!(notes(list).contains(&(*b"labl", [&words(&[65]), &b"Mark 65\0"[..]].concat())));
    assert!(notes(list).contains(&(*b"note", [&words(&[100]), &b"late\0"[..]].concat())));

    // With the first taken out, the 65th would be read in its place: so the file's own
    // cue points go, with their labels and notes, and the slices stay as they are.
    let later = SampleMetadata {
        slices: was.slices.iter().skip(1).cloned().collect(),
        ..was.clone()
    };
    let restated = restate(&wave, &later).unwrap();
    assert_eq!(states(&restated), later);
    let points: Vec<_> = cue_points(&restated).iter().map(|p| p.1).collect();
    assert_eq!(points, (1..64).map(|n| n * 10).collect::<Vec<_>>());
    let kept = notes(&bodies(&restated, b"LIST")[0]);
    assert_eq!(kept.len(), 63 + 1);
    assert!(kept.contains(&(*b"note", [&words(&[3]), &b"early\0"[..]].concat())));
}

/// Files that state things oddly, as other programs write them.
fn odd_files() -> Vec<Vec<u8>> {
    let label: (&[u8; 4], u32, &[u8]) = (b"labl", 5, b"A\0");
    let two_smpl = smpl(64, &[[2, 0, 20, 399, 0, 0]], &[]);
    let pad = {
        // An odd chunk whose padding is not nothing.
        let mut wave = wave(1_000, &[(b"cue ", &cues(1, &[(1, 10)], &[]))]);
        wave.extend_from_slice(b"odd \x03\x00\x00\x00abc!");
        let length = wave.len() as u32 - 8;
        wave[4..8].copy_from_slice(&length.to_le_bytes());
        wave
    };
    let mut cut = wave(1_000, &[(b"cue ", &cues(1, &[(1, 10)], &[]))]);
    cut.extend_from_slice(b"JUNK\x40\x00\x00\x00only some");
    let mut trailing = wave(1_000, &[(b"inst", &[60, 0, 0, 0, 127, 0, 127])]);
    trailing.extend_from_slice(b"tail");
    vec![
        said_more(),
        marked(70),
        // Two `smpl` and two `inst`, the second of each saying more.
        wave(
            1_000,
            &[
                (b"smpl", &smpl(60, &[[1, 0, 10, 499, 0, 0]], &[])),
                (b"inst", &[60, 0, 0, 0, 127, 0, 127]),
                (b"smpl", &two_smpl),
                (b"inst", &[64, 5, 3, 0, 127, 0, 127, 9]),
            ],
        ),
        // One `smpl` too short to say anything, and one alone; one `inst` alone, which
        // gives a tuning `smpl` would give as the key above.
        wave(1_000, &[(b"smpl", &[1; 20])]),
        wave(1_000, &[(b"smpl", &smpl(60, &[], &[]))]),
        wave(1_000, &[(b"inst", &[60, 100, 0, 0, 127, 0, 127])]),
        // Two cue points of one identity, one past the end of the audio.
        wave(
            1_000,
            &[
                (b"cue ", &cues(2, &[(5, 0), (5, 999_999)], &[])),
                (b"LIST", &adtl(&[label])),
            ],
        ),
        // Two cue points of one identity, both slices.
        wave(
            1_000,
            &[
                (b"cue ", &cues(2, &[(5, 0), (5, 500)], &[])),
                (b"LIST", &adtl(&[label])),
            ],
        ),
        // A second cue point at a slice's frame, with a label and a region.
        wave(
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
        wave(
            1_000,
            &[
                (b"cue ", &cues(1, &[(1, 10), (2, 20), (3, 30)], &[9, 9, 9])),
                (b"cue ", &cues(0, &[(4, 40), (6, 60)], &[])),
            ],
        ),
        pad,
        cut,
        trailing,
    ]
}

#[test]
fn restating_what_a_file_states_gives_back_the_file_byte_for_byte() {
    for (index, file) in odd_files().into_iter().enumerate() {
        let was = states(&file);
        assert_eq!(restate(&file, &was).unwrap(), file, "{index}");
    }
    // A file another program wrote with a tuning `inst` gives as `smpl` would not, so
    // that what it states is not what a file stating that is read back as.
    let file = wave(1_000, &[(b"inst", &[60, 100, 0, 0, 127, 0, 127])]);
    let was = states(&file);
    assert_eq!((was.root, was.fine.cents()), (MidiNote::new(60), 100.0));
    assert_ne!(states(&encode(&tone(1_000), &was).unwrap()), was);
    assert_eq!(restate(&file, &was).unwrap(), file);

    // A file that states a tuning as a file holds it, in its own way, is given back as
    // it is when restated to state that tuning as it was set.
    let file = wave(
        1_000,
        &[
            (b"smpl", &smpl(61, &[], &[])),
            (b"inst", &[61, (-25_i8) as u8, 0, 0, 127, 0, 127]),
        ],
    );
    let was = states(&file);
    assert_eq!((was.root, was.fine.cents()), (MidiNote::new(61), -25.0));
    let set = SampleMetadata {
        root: MidiNote::new(60),
        fine: FineTune::nearest(75.0),
        ..was.clone()
    };
    assert_eq!(restate(&file, &set).unwrap(), file);
}

/// Every way a sample's metadata is changed, each from what a sample states.
fn edits(was: &SampleMetadata) -> Vec<SampleMetadata> {
    let with = |change: &dyn Fn(&mut SampleMetadata)| {
        let mut stated = was.clone();
        change(&mut stated);
        stated
    };
    let slices = |change: &dyn Fn(&mut Vec<SampleSlice>)| {
        with(&|stated| {
            let mut slices = stated.slices.to_vec();
            change(&mut slices);
            stated.slices = slices.into_iter().collect();
        })
    };
    let first = |change: &dyn Fn(&mut SampleSlice)| {
        slices(&|slices| slices.first_mut().into_iter().for_each(change))
    };
    vec![
        first(&|slice| slice.label = SliceLabel::salvaged("Renamed")),
        first(&|slice| slice.label = None),
        first(&|slice| slice.frame = 333),
        slices(&|slices| slices.push(slice(50, "Added"))),
        slices(&|slices| slices.push(slice(777, ""))),
        slices(&|slices| slices.truncate(slices.len().saturating_sub(1))),
        slices(&|slices| slices.retain(|slice| slice.frame != 0)),
        slices(&|slices| slices.clear()),
        with(&|stated| stated.looped = Loop::new(SampleLoopMode::PingPong, 20, 400)),
        with(&|stated| stated.looped = Loop::new(SampleLoopMode::Forward, 0, 2)),
        with(&|stated| stated.looped = None),
        with(&|stated| stated.root = MidiNote::new(48)),
        with(&|stated| stated.root = None),
        with(&|stated| stated.fine = FineTune::nearest(-12.5)),
        with(&|stated| stated.fine = FineTune::nearest(75.0)),
        with(&|stated| stated.keys = KeyRange::new(36, 72)),
        with(&|stated| stated.velocities = MidiVelocities::new(20, 100)),
        with(&|stated| stated.velocities = None),
        SampleMetadata::default(),
    ]
}

#[test]
fn a_restated_file_reads_back_as_the_sample_states() {
    let file = said_more();
    let was = states(&file);
    for stated in edits(&was) {
        let restated = restate(&file, &stated).unwrap();
        assert_eq!(
            states(&restated),
            expected(1_000, &was, &stated),
            "{stated:?}"
        );
    }
    // A key, a tuning, keys and velocities read back as a file holds them.
    let held = |stated: SampleMetadata| states(&restate(&file, &stated).unwrap());
    let sharp = held(SampleMetadata {
        fine: FineTune::nearest(75.0),
        ..was.clone()
    });
    assert_eq!((sharp.root, sharp.fine.cents()), (MidiNote::new(61), -25.0));
    let every = held(SampleMetadata {
        keys: KeyRange::new(0, 127),
        ..was.clone()
    });
    assert_eq!(every.keys, None);
}

#[test]
fn restating_a_restated_file_again_gives_it_back() {
    for file in odd_files() {
        let was = states(&file);
        for stated in edits(&was) {
            let once = restate(&file, &stated).unwrap();
            assert_eq!(restate(&once, &stated).unwrap(), once, "{stated:?}");
        }
    }
    // A file grows on no save: a slice at a cue point another shares its identity with,
    // which is past the end of the audio.
    let file = &odd_files()[6];
    let was = states(file);
    let added = SampleMetadata {
        slices: sliced(&[(0, "A"), (100, "")]),
        ..was.clone()
    };
    let mut wave = file.clone();
    for _ in 0..3 {
        wave = restate(&wave, &added).unwrap();
        assert_eq!(restate(&wave, &states(&wave)).unwrap(), wave);
    }
    assert_eq!(wave, restate(file, &added).unwrap());
}

#[test]
fn what_else_a_file_holds_is_kept_unless_it_would_be_read_as_the_samples() {
    let files = odd_files();
    // A second `smpl` and a second `inst` stay as they were.
    let file = &files[2];
    let was = states(file);
    assert_eq!(was.root, MidiNote::new(60));
    assert_eq!(was.looped, Loop::new(SampleLoopMode::Forward, 10, 500));
    let keyed = SampleMetadata {
        root: MidiNote::new(40),
        looped: None,
        ..was.clone()
    };
    let restated = restate(file, &keyed).unwrap();
    assert_eq!(states(&restated), keyed);
    assert_eq!(bodies(&restated, b"smpl")[1], bodies(file, b"smpl")[1]);
    assert_eq!(bodies(&restated, b"inst")[1], bodies(file, b"inst")[1]);

    // A `smpl` too short to say anything stays, and one that states the loop follows.
    let file = &files[3];
    let looped = SampleMetadata {
        looped: Loop::new(SampleLoopMode::Forward, 4, 40),
        ..states(file)
    };
    let restated = restate(file, &looped).unwrap();
    assert_eq!(states(&restated), looped);
    assert_eq!(bodies(&restated, b"smpl")[0], [1; 20]);

    // A second cue point at a slice's frame stays, with its label and its region, while
    // the slice has a label of its own; it would give it one it has not, so then it goes.
    let file = &files[8];
    let was = states(file);
    assert_eq!(&*was.slices, [slice(100, "X")]);
    let added = SampleMetadata {
        slices: sliced(&[(100, "X"), (300, "")]),
        ..was.clone()
    };
    let restated = restate(file, &added).unwrap();
    assert_eq!(states(&restated), added);
    assert!(cue_points(&restated).contains(&(2, 100, true)));
    let list = notes(&bodies(&restated, b"LIST")[0]);
    assert!(list.contains(&(*b"ltxt", [&words(&[2])[..], &[0; 16]].concat())));
    assert!(list.contains(&(*b"labl", [&words(&[2]), &b"X\0"[..]].concat())));
    let unlabelled = SampleMetadata {
        slices: sliced(&[(100, ""), (300, "")]),
        ..was.clone()
    };
    let restated = restate(file, &unlabelled).unwrap();
    assert_eq!(states(&restated), unlabelled);
    assert!(!given(&restated).contains(&2));

    // Cue points a chunk does not declare, the bytes after them, and a chunk that
    // declares none, stay.
    let file = &files[9];
    let was = states(file);
    assert_eq!(&*was.slices, [slice(10, "")]);
    let added = SampleMetadata {
        slices: sliced(&[(10, ""), (500, "")]),
        ..was.clone()
    };
    let restated = restate(file, &added).unwrap();
    assert_eq!(states(&restated), added);
    let [first, second] = &bodies(&restated, b"cue ")[..] else {
        panic!("two `cue ` chunks");
    };
    assert_eq!(first[4..28], cue(1, 10));
    assert_eq!(
        first[52..],
        [&cue(2, 20)[..], &cue(3, 30), &[9, 9, 9]].concat()
    );
    assert_eq!(*second, bodies(file, b"cue ")[1]);

    // A note about a cue point the file has none of, and a chunk of another kind, stay.
    // So do the bytes after the last note of a list.
    let orphan: (&[u8; 4], u32, &[u8]) = (b"note", 33, b"nothing has 33\0");
    let list = [adtl(&[(b"labl", 1, b"One\0"), orphan]), vec![1, 2, 3]].concat();
    let file = wave(
        1_000,
        &[
            (b"cue ", &cues(1, &[(1, 10)], &[])),
            (b"LIST", &list),
            (b"xyzw", b"other"),
        ],
    );
    let removed = SampleMetadata::default();
    let restated = restate(&file, &removed).unwrap();
    assert_eq!(states(&restated), removed);
    let list = [adtl(&[orphan]), vec![1, 2, 3]].concat();
    assert_eq!(bodies(&restated, b"LIST"), [list]);
    assert_eq!(bodies(&restated, b"xyzw"), [b"other"]);

    // A chunk the file lacks is added only when it says something: with the key and the
    // tuning gone, `inst` says nothing, and nor would a `smpl`.
    let file = &files[5];
    let nothing = SampleMetadata::default();
    let restated = restate(file, &nothing).unwrap();
    assert_eq!(states(&restated), nothing);
    assert_eq!(names(&restated), [*b"fmt ", *b"data"]);

    // A slice taken out goes with its cue point and what is noted of it, and the file's
    // own cue points stay with theirs.
    let file = wave(
        1_000,
        &[
            (b"cue ", &cues(3, &[(1, 100), (2, 200), (3, 999_999)], &[])),
            (
                b"LIST",
                &adtl(&[(b"labl", 2, b"Two\0"), (b"labl", 3, b"Three\0")]),
            ),
        ],
    );
    let was = states(&file);
    assert_eq!(was.slices, sliced(&[(100, ""), (200, "Two")]));
    let fewer = SampleMetadata {
        slices: sliced(&[(100, "")]),
        ..was.clone()
    };
    let restated = restate(&file, &fewer).unwrap();
    assert_eq!(states(&restated), fewer);
    assert_eq!(
        bodies(&restated, b"cue "),
        [cues(2, &[(1, 100), (3, 999_999)], &[])]
    );
    assert_eq!(
        bodies(&restated, b"LIST"),
        [adtl(&[(b"labl", 3, b"Three\0")])]
    );

    // The bytes at the end of a file that are too few to be a chunk stay.
    let file = &files[12];
    let stated = SampleMetadata {
        root: MidiNote::new(30),
        ..states(file)
    };
    let restated = restate(file, &stated).unwrap();
    assert_eq!(states(&restated), stated);
    assert!(restated.ends_with(b"tail"));

    // A chunk cut off at the end is closed, so that what is written after it is not
    // read as part of it.
    let file = &files[11];
    let stated = SampleMetadata {
        root: MidiNote::new(30),
        ..states(file)
    };
    let restated = restate(file, &stated).unwrap();
    assert_eq!(states(&restated), stated);
    assert_eq!(bodies(&restated, b"JUNK"), [b"only some"]);
}

#[test]
fn what_a_file_states_is_worked_out_from_its_bytes() {
    // One statement restated into files that state other things of the same audio: each
    // reads back as it, whatever its cue points were.
    let stated = SampleMetadata {
        root: MidiNote::new(50),
        looped: Loop::new(SampleLoopMode::Forward, 100, 300),
        slices: sliced(&[(10, "Ten"), (20, "")]),
        ..SampleMetadata::default()
    };
    for file in [marked(100), wave(1_000, &[]), odd_files().remove(7)] {
        let restated = restate(&file, &stated).unwrap();
        assert_eq!(states(&restated), expected(1_000, &states(&file), &stated));
        identities_hold(&file, &restated);
    }
}

#[test]
fn every_slice_is_written_under_its_own_identity_and_a_new_one_under_one_unused() {
    // Two slices that share an identity: the label of one is changed and the other's is
    // not.
    let file = &odd_files()[7];
    let was = states(file);
    assert_eq!(was.slices, sliced(&[(0, "A"), (500, "A")]));
    let renamed = SampleMetadata {
        slices: sliced(&[(0, "B"), (500, "A")]),
        ..was.clone()
    };
    let restated = restate(file, &renamed).unwrap();
    assert_eq!(states(&restated), renamed);
    identities_hold(file, &restated);

    // A slice shares its identity with a cue point that is the file's: it is given its
    // own, and the label the file gives that identity stays.
    let file = &odd_files()[6];
    let added = SampleMetadata {
        slices: sliced(&[(0, "A"), (100, "")]),
        ..states(file)
    };
    let restated = restate(file, &added).unwrap();
    assert_eq!(states(&restated), added);
    identities_hold(file, &restated);
    assert!(cue_points(&restated).contains(&(5, 999_999, true)));
    let list = notes(&bodies(&restated, b"LIST")[0]);
    assert!(list.contains(&(*b"labl", [&words(&[5]), &b"A\0"[..]].concat())));

    // A slice moved is a new cue point, under no identity the file gives anything: not
    // that of the cue point it was, of a loop, or of what a note is about.
    let looped = [[1, 0, 10, 499, 0, 0], [2, 2, 600, 899, 0, 0]];
    let file = wave(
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
    let moved = SampleMetadata {
        slices: sliced(&[(300, "One")]),
        ..states(&file)
    };
    let restated = restate(&file, &moved).unwrap();
    assert_eq!(states(&restated), moved);
    assert_eq!(cue_points(&restated), [(4, 300, true)]);
    identities_hold(&file, &restated);

    // A loop that is new is under an identity no cue point and no other loop has.
    let file = wave(
        1_000,
        &[
            (b"smpl", &smpl(60, &[[1, 2, 600, 899, 0, 0]], &[])),
            (b"cue ", &cues(1, &[(2, 100)], &[])),
        ],
    );
    let looped = SampleMetadata {
        looped: Loop::new(SampleLoopMode::Forward, 10, 500),
        slices: sliced(&[(100, ""), (200, "")]),
        ..states(&file)
    };
    let restated = restate(&file, &looped).unwrap();
    assert_eq!(states(&restated), looped);
    assert_eq!(sample_loop_identity(&restated), Some(4));
    identities_hold(&file, &restated);
}

#[test]
fn a_file_longer_than_a_samples_may_be_is_not_restated() {
    let file = wave(1_000, &[]);
    let sliced = SampleMetadata {
        slices: sliced(&[(0, "A"), (10, "B")]),
        ..SampleMetadata::default()
    };
    let longest = restate(&file, &sliced).unwrap();
    let most = longest.len();
    assert_eq!(restated(&file, &sliced, most), Ok(longest.clone()));
    assert_eq!(restated(&file, &sliced, most - 1), Err(Unwritten::TooLarge));
    // Nor is a file that is longer already, though it would be given back as it is.
    let was = states(&file);
    assert_eq!(restated(&file, &was, file.len()), Ok(file.clone()));
    assert_eq!(
        restated(&file, &was, file.len() - 1),
        Err(Unwritten::TooLarge)
    );
}

#[test]
fn what_is_not_a_wav_of_a_sample_is_not_restated() {
    let nothing = SampleMetadata::default();
    for not_a_wave in [&b"OggS"[..], b"", &aiff(1, &[0; 8], &[])] {
        assert_eq!(restate(not_a_wave, &nothing), Err(Unwritten::NotWave));
    }
    let silent = wave_of(&[(b"fmt ", &format(1, 1, 48_000, 16)), (b"data", &[])]);
    assert_eq!(
        restate(&silent, &nothing),
        Err(Unwritten::Undecoded(Undecoded::NoFrames))
    );
}

#[test]
fn the_first_smpl_and_inst_that_say_anything_are_the_samples() {
    let file = &odd_files()[2];
    let was = states(file);
    // The first `smpl` gives the key and the loop, and the first `inst` the range.
    assert_eq!(was.root, MidiNote::new(60));
    assert_eq!(was.looped, Loop::new(SampleLoopMode::Forward, 10, 500));
    assert_eq!(was.fine.cents(), 0.0);
    // One too short to say anything is passed over.
    let file = wave(
        1_000,
        &[
            (b"smpl", &[1; 20]),
            (b"inst", &[40]),
            (b"smpl", &smpl(50, &[], &[])),
            (b"inst", &[50, 10, 0]),
        ],
    );
    let was = states(&file);
    assert_eq!((was.root, was.fine.cents()), (MidiNote::new(50), 10.0));
}

#[test]
fn chunks_that_say_more_than_they_hold_are_restated_as_any_other() {
    // A `cue ` and a `smpl` that declare more than any file holds, and a note that runs
    // past the end of its list.
    let endless = u32::MAX;
    let mut endless_list = b"adtl".to_vec();
    endless_list.extend_from_slice(b"labl\xff\xff\xff\xff\x01\x00\x00\x00");
    let mut endless_smpl = smpl(60, &[[1, 0, 1, 99, 0, 0]], &[]);
    endless_smpl[28..32].copy_from_slice(&endless.to_le_bytes());
    let file = wave(
        1_000,
        &[
            (b"cue ", &cues(endless, &[(1, 10), (2, 20)], &[1])),
            (b"smpl", &endless_smpl),
            (b"LIST", &endless_list),
        ],
    );
    let was = states(&file);
    assert_eq!(restate(&file, &was).unwrap(), file);
    for stated in edits(&was) {
        let restated = restate(&file, &stated).unwrap();
        assert_eq!(
            states(&restated),
            expected(1_000, &was, &stated),
            "{stated:?}"
        );
        assert_eq!(restate(&restated, &stated).unwrap(), restated);
        identities_hold(&file, &restated);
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
    if dice.one_in(6) {
        return dice.bytes(35);
    }
    let count = dice.below(4);
    let loops: Vec<u32> = (0..count)
        .flat_map(|_| {
            let start = dice.below(u64::from(frames) + 40) as u32;
            let last = start + dice.of(&[0, 1, 2, 50, 400]);
            let last = last.saturating_sub(dice.of(&[0, 0, 0, 3]));
            let id = dice.below(12) as u32;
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
    let declared = (count as u32 + dice.of(&[0, 0, 0, 2])).saturating_sub(dice.of(&[0, 0, 1]));
    let key = dice.of(&[0, 36, 60, 60, 127, 128, u32::MAX]);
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
    let key = dice.of(&[0, 48, 60, 127, 200, 255]);
    let fine = dice.of(&[0, 0, 10, 100, 0xF6, 0x80]);
    let ranges = [0, 127, 36, 72, 80, 50].map(|byte: u8| byte.wrapping_add(dice.of(&[0, 0, 1])));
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
    let count: u32 = dice.of(&[0, 1, 3, 10, 70, 100]);
    let mut frame = 0;
    let mut points = Vec::new();
    for _ in 0..count {
        let id = match dice.one_in(3) {
            true => dice.below(6),
            false => dice.below(40),
        } as u32;
        frame = match dice.below(5) {
            0 => frame,
            1 => dice.below(u64::from(frames) + 200) as u32,
            _ => frame + dice.below(30) as u32,
        };
        // Some give where a cue point is by its place in the play order alone.
        let offset = if dice.one_in(4) { 0 } else { frame };
        points.extend([
            words(&[id, frame]),
            b"data".to_vec(),
            words(&[0, 0, offset]),
        ]);
    }
    let declared = match dice.below(6) {
        0 => 0,
        1 => count.saturating_sub(2),
        2 => count + 3,
        _ => count,
    };
    [words(&[declared]), points.concat(), dice.bytes(5)].concat()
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
        let id = dice.below(45) as u32;
        let (kind, text): (&[u8; 4], Vec<u8>) = match dice.below(8) {
            0..=3 => (b"labl", dice.of(&texts).to_vec()),
            4 => (b"note", b"a note\0".to_vec()),
            5 => (b"ltxt", [words(&[100, 0x7267_6E20]), vec![0; 8]].concat()),
            6 => (b"file", vec![0; 5]),
            _ => (b"xyzw", dice.bytes(5)),
        };
        if dice.one_in(10) {
            riff::write(&mut list, kind, &dice.bytes(3));
        } else {
            noted(&mut list, kind, id, &text);
        }
    }
    if dice.one_in(4) {
        list.extend(dice.bytes(7));
    }
    list
}

/// A WAV as another program might write one: a few frames of audio, and chunks that
/// state things of it, oddly.
fn made_up(dice: &mut Dice) -> Vec<u8> {
    let frames = dice.of(&[3, 40, 700, 1_000]);
    let channels = dice.of(&[1, 2]);
    let data: Vec<u8> = (0..frames * u32::from(channels) * 2)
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
    chunks.insert(0, (*b"fmt ", format(1, channels, 48_000, 16)));
    let listed: Vec<(&[u8; 4], &[u8])> = chunks.iter().map(|(id, body)| (id, &body[..])).collect();
    let mut wave = wave_of(&listed);
    if dice.one_in(6) {
        wave.extend(dice.bytes(7));
    }
    wave
}

/// What a sample states changed as a musician might change it, at random.
fn made_edit(dice: &mut Dice, was: &SampleMetadata, frames: usize) -> SampleMetadata {
    let mut stated = was.clone();
    let mut slices = stated.slices.to_vec();
    let frame = |dice: &mut Dice| dice.below(frames as u64 + 20) as usize;
    for _ in 0..1 + dice.below(3) {
        match dice.below(12) {
            0 => stated.root = MidiNote::new(dice.below(130) as u8),
            1 => stated.fine = FineTune::nearest(dice.below(2_001) as f32 / 10.0 - 100.0),
            2 => stated.keys = KeyRange::new(dice.below(128) as u8, dice.below(128) as u8),
            3 => stated.velocities = MidiVelocities::new(dice.below(128) as u8, 127),
            4 => stated.looped = None,
            5 => {
                let (start, end) = (frame(dice), frame(dice));
                stated.looped = Loop::new(
                    dice.of(&[SampleLoopMode::Forward, SampleLoopMode::PingPong]),
                    start,
                    end,
                );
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
    for index in 0..1_000 {
        let file = made_up(&mut dice);
        let Ok(sample) = decode(file.clone(), None) else {
            let refused = restate(&file, &SampleMetadata::default());
            assert!(matches!(refused, Err(Unwritten::Undecoded(_))), "{index}");
            continue;
        };
        decoded += 1;
        let (was, frames) = (sample.stated().clone(), sample.frames());
        assert_eq!(restate(&file, &was).unwrap(), file, "{index}");
        for _ in 0..4 {
            let stated = made_edit(&mut dice, &was, frames);
            let restated = restate(&file, &stated).unwrap();
            let read = states(&restated);
            assert_eq!(read, expected(frames, &was, &stated), "{index}: {stated:?}");
            assert_eq!(restate(&restated, &stated).unwrap(), restated, "{index}");
            if read.slices != was.slices {
                slice_identities_hold(&file, &restated);
            }
            loop_identity_holds(&file, &restated);
            changes += usize::from(restated != file);
        }
    }
    assert!(decoded > 850 && changes > 2_700, "{decoded} {changes}");
}
