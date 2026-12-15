//! A sample as the bytes of a WAV file: 16-bit PCM, with what is stated of it.

use crate::{riff, stated};
use cadence_dsp::finite::sanitize_sample;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_sound::sample::{SampleData, SampleMetadata};
use std::fmt;
use std::ops::RangeInclusive;

/// The sample rates a sample's file may be at.
pub const RATES: RangeInclusive<u32> = 4_000..=384_000;

/// The longest a sample's file may be. A file of a sample is written no longer, and
/// one is read only so long; how much audio a sample may hold follows from it.
pub const MAX_SAMPLE_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// How many bytes a sample is written in.
pub(crate) const WRITTEN_SAMPLE_BYTES: usize = size_of::<i16>();

/// The bytes of the body of a format chunk.
const FORMAT: usize = 16;

/// The bytes of a WAV [`encode`] writes that are neither its audio nor what it states:
/// the file's header, its format chunk, and the name and length of its data chunk.
const FRAMING: usize = riff::HEADER + riff::chunk_bytes(FORMAT) + riff::chunk_bytes(0);

/// How many samples a sample may hold, counting those of each channel: as many as a
/// sample's file holds as [`encode`] writes it, beside the most a sample may state. So a
/// sample read is written with whatever is stated of it, and what is written is read.
pub(crate) const MOST_SAMPLES: usize = most_samples(MAX_SAMPLE_FILE_BYTES as usize);

/// How many samples a WAV of `file` bytes holds as [`encode`] writes it, with room left
/// in it for the most a sample may state.
const fn most_samples(file: usize) -> usize {
    file.saturating_sub(FRAMING + stated::MOST_BYTES) / WRITTEN_SAMPLE_BYTES
}

/// Why a sample was not written as a WAV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unwritten {
    /// It has no frames.
    Empty,
    /// It is at a sample rate outside [`RATES`].
    Rate(u32),
    /// It holds more audio than a sample may: more than a file of
    /// [`MAX_SAMPLE_FILE_BYTES`] holds beside the most a sample may state.
    TooLong,
    /// The file restated would be longer than [`MAX_SAMPLE_FILE_BYTES`].
    TooLarge,
    /// The bytes to restate are not a RIFF WAVE file.
    NotWave,
}

impl fmt::Display for Unwritten {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(out, "a sample with no frames has no file"),
            Self::Rate(rate) => {
                let (low, high) = (RATES.start(), RATES.end());
                write!(
                    out,
                    "a sample rate of {rate} Hz is outside {low} to {high} Hz"
                )
            }
            Self::TooLong => {
                let (mono, stereo) = (MOST_SAMPLES, MOST_SAMPLES / 2);
                write!(
                    out,
                    "a sample is at most {mono} frames long in one channel and {stereo} in two"
                )
            }
            Self::TooLarge => {
                let most = MAX_SAMPLE_FILE_BYTES / (1024 * 1024);
                write!(out, "the file would be longer than {most} MiB")
            }
            Self::NotWave => write!(out, "the file is not a WAV"),
        }
    }
}

impl std::error::Error for Unwritten {}

/// A sample as 16-bit PCM: what is not a number is silence, and what is past full scale
/// stops there. This is where level is held as sound leaves for a file.
pub(crate) fn quantize_pcm_i16(sample: f32) -> i16 {
    (sanitize_sample(sample).clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

/// The bytes of a WAV of some audio, 16 bits to a sample, stating this of it. A loop or
/// a slice past the end of the audio is kept to it.
pub fn encode(audio: &SampleFrames, stated: &SampleMetadata) -> Result<Vec<u8>, Unwritten> {
    written(audio, stated, MOST_SAMPLES)
}

/// The bytes of a WAV of some audio of no more than `most` samples, as [`encode`] writes
/// it.
fn written(
    audio: &SampleFrames,
    stated: &SampleMetadata,
    most: usize,
) -> Result<Vec<u8>, Unwritten> {
    let (rate, frames) = (audio.sample_rate(), audio.frames());
    if !RATES.contains(&rate) {
        return Err(Unwritten::Rate(rate));
    }
    if frames == 0 {
        return Err(Unwritten::Empty);
    }
    let channels: u16 = if audio.right().is_some() { 2 } else { 1 };
    let samples = frames.checked_mul(usize::from(channels));
    let samples = samples.filter(|samples| *samples <= most);
    let data = samples.ok_or(Unwritten::TooLong)? * WRITTEN_SAMPLE_BYTES;
    let block = channels * WRITTEN_SAMPLE_BYTES as u16;
    let nothing = SampleMetadata::default();
    let stated = stated::restate(&[], rate, &nothing, &stated.clone().within(frames));
    let mut out = riff::begin_wave(FRAMING + data + stated.len());

    let mut format = Vec::with_capacity(FORMAT);
    format.extend_from_slice(&1_u16.to_le_bytes());
    format.extend_from_slice(&channels.to_le_bytes());
    format.extend_from_slice(&rate.to_le_bytes());
    format.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    format.extend_from_slice(&block.to_le_bytes());
    format.extend_from_slice(&(WRITTEN_SAMPLE_BYTES as u16 * 8).to_le_bytes());
    riff::write(&mut out, b"fmt ", &format);

    // Two bytes to a sample, so the chunk needs no padding.
    riff::open(&mut out, b"data", data);
    match audio.right() {
        Some(right) => {
            for (left, right) in audio.left().iter().zip(right) {
                out.extend_from_slice(&quantize_pcm_i16(*left).to_le_bytes());
                out.extend_from_slice(&quantize_pcm_i16(*right).to_le_bytes());
            }
        }
        None => {
            for sample in audio.left() {
                out.extend_from_slice(&quantize_pcm_i16(*sample).to_le_bytes());
            }
        }
    }
    out.extend_from_slice(&stated);
    Ok(out)
}

/// The bytes of a WAV with what it states of its sample replaced by this, and all else
/// in it as it was: its audio, in whatever form, every chunk that says something other,
/// and what the chunks that state something say beyond it. `sample` is what the file
/// decodes to.
///
/// Refused when the file would be longer than a sample's may be, which a WAV that
/// [`encode`] wrote never would be.
pub fn restate(
    wave: &[u8],
    sample: &SampleData,
    stated: &SampleMetadata,
) -> Result<Vec<u8>, Unwritten> {
    let chunks: Vec<_> = riff::wave(wave).ok_or(Unwritten::NotWave)?.collect();
    let stated = stated.clone().within(sample.frames());
    let rate = sample.audio().sample_rate();
    let chunks = stated::restate(&chunks, rate, sample.stated(), &stated);
    let length = riff::wave_length(chunks.len());
    let length = length.filter(|length| *length as u64 <= MAX_SAMPLE_FILE_BYTES);
    let mut out = riff::begin_wave(length.ok_or(Unwritten::TooLarge)?);
    out.extend_from_slice(&chunks);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::fixture::{appended, at_rate, format, stereo, tone, wave_of};
    use crate::stated::cues::MOST_CUES;
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_dsp::slice::MAX_SAMPLE_SLICES;
    use cadence_notation::note::MidiNote;
    use cadence_sound::instrument::{KeyRange, MidiVelocities};
    use cadence_sound::sample::{FineTune, Loop, SampleSlice, SliceLabel, MAX_SLICE_LABEL_CHARS};

    fn slice(frame: usize, label: &str) -> SampleSlice {
        let label = SliceLabel::salvaged(label);
        SampleSlice { frame, label }
    }

    /// The body of the first chunk of a WAV with this name.
    fn chunk(wave: &[u8], id: &[u8; 4]) -> Option<Vec<u8>> {
        let found = riff::wave(wave).unwrap().find(|chunk| &chunk.id == id);
        found.map(|chunk| chunk.body.to_vec())
    }

    #[test]
    fn a_sample_written_is_read_back_with_what_was_stated_of_it() {
        let audio = stereo(1_024);
        let stated = SampleMetadata {
            root: MidiNote::new(36),
            keys: KeyRange::only(36),
            velocities: MidiVelocities::new(10, 120),
            looped: Loop::new(SampleLoopMode::Forward, 120, 820),
            slices: [(0, "Kick"), (256, "Snare"), (512, ""), (768, "Open Hat")]
                .map(|(frame, label)| slice(frame, label))
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        let wave = encode(&audio, &stated).unwrap();
        let read = decode(wave, None).unwrap();
        assert_eq!(read.stated(), &stated);
        assert_eq!((read.audio().sample_rate(), read.frames()), (48_000, 1_024));
        // A sample is written as the nearest of 32,767 steps to full scale and read as
        // one of 32,768, so it comes back within a step and a half of what it was.
        let near = |read: &[f32], written: &[f32]| {
            let apart = read.iter().zip(written).map(|(a, b)| (a - b).abs());
            apart.fold(0.0, f32::max) <= 1.5 / 32_768.0
        };
        assert!(near(read.audio().left(), audio.left()));
        assert!(near(read.audio().right().unwrap(), audio.right().unwrap()));

        let mono = encode(&tone(1_024), &stated).unwrap();
        let read = decode(mono, None).unwrap();
        assert!(read.audio().right().is_none());
        assert_eq!(read.stated(), &stated);
    }

    #[test]
    fn what_is_stated_past_the_end_of_a_sample_is_written_inside_it() {
        let stated = SampleMetadata {
            looped: Loop::new(SampleLoopMode::PingPong, 100, 9_000),
            slices: [slice(10, "In"), slice(999, "Last"), slice(1_000, "At")]
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        let read = decode(encode(&tone(1_000), &stated).unwrap(), None).unwrap();
        let looped = read.stated().looped.unwrap();
        assert_eq!((looped.start(), looped.end()), (100, 1_000));
        assert_eq!(
            &*read.stated().slices,
            [slice(10, "In"), slice(999, "Last")]
        );
    }

    #[test]
    fn a_wav_is_restated_with_its_audio_and_its_other_chunks_as_they_were() {
        let audio = stereo(1_024);
        let first = SampleMetadata {
            root: MidiNote::new(36),
            looped: Loop::new(SampleLoopMode::Forward, 120, 820),
            slices: [slice(0, "Kick"), slice(256, "Snare")]
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        // A chunk of an odd length that says something else, after the rest.
        let wave = appended(encode(&audio, &first).unwrap(), b"JUNK", b"CUSTOM!");
        let second = SampleMetadata {
            root: MidiNote::new(48),
            looped: Loop::new(SampleLoopMode::PingPong, 100, 600),
            slices: [slice(64, "Attack"), slice(500, "Tail")]
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        let sample = decode(wave.clone(), None).unwrap();
        let restated = restate(&wave, &sample, &second).unwrap();
        for kept in [b"fmt ", b"data", b"JUNK"] {
            assert_eq!(chunk(&restated, kept), chunk(&wave, kept));
        }
        assert_eq!(chunk(&restated, b"JUNK").as_deref(), Some(&b"CUSTOM!"[..]));
        let stated = |id| {
            riff::wave(&restated)
                .unwrap()
                .filter(move |chunk| &chunk.id == id)
        };
        assert_eq!(
            [b"inst", b"smpl", b"cue ", b"LIST"].map(|id| stated(id).count()),
            [1; 4]
        );
        assert_eq!(riff::le_u32(&restated, 4), Some(restated.len() as u32 - 8));
        let read = decode(restated, None).unwrap();
        assert_eq!(read.stated(), &second);

        // Restated as stating nothing, it states nothing.
        let nothing = restate(&wave, &sample, &SampleMetadata::default()).unwrap();
        assert_eq!(riff::wave(&nothing).unwrap().count(), 3);
        for not_a_wave in [&b"OggS"[..], b""] {
            assert_eq!(
                restate(not_a_wave, &sample, &second),
                Err(Unwritten::NotWave)
            );
        }
    }

    /// Numbers as little-endian bytes, one after another.
    fn words(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// A note in an `adtl` list about the cue point with this identity.
    fn noted(list: &mut Vec<u8>, id: &[u8; 4], cue: u32, text: &[u8]) {
        riff::write(list, id, &[&cue.to_le_bytes()[..], text].concat());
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
        let cue = |id: u32, frame: u32| {
            [words(&[id, frame]), b"data".to_vec(), words(&[0, 0, frame])].concat()
        };
        let cues = [words(&[2]), cue(1, 100), cue(2, 200)].concat();
        let mut adtl = b"adtl".to_vec();
        noted(&mut adtl, b"note", 1, b"a note\0");
        noted(&mut adtl, b"labl", 1, b"Kick\0");
        noted(&mut adtl, b"ltxt", 2, &[0; 16]);
        noted(&mut adtl, b"labl", 2, b"Snare\0");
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
            (b"LIST", &adtl),
            (b"LIST", &info),
            (b"acid", &[1; 24]),
        ])
    }

    #[test]
    fn a_wav_is_restated_keeping_what_its_chunks_say_beyond_what_a_sample_states() {
        let wave = said_more();
        let sample = decode(wave.clone(), None).unwrap();
        let first = SampleMetadata {
            root: MidiNote::new(60),
            velocities: MidiVelocities::new(1, 127),
            looped: Loop::new(SampleLoopMode::Forward, 10, 500),
            slices: [slice(100, "Kick"), slice(200, "Snare")]
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        assert_eq!(sample.stated(), &first);

        let second = SampleMetadata {
            root: MidiNote::new(48),
            looped: Loop::new(SampleLoopMode::PingPong, 20, 400),
            slices: [slice(100, "Kick!"), slice(300, "New")]
                .into_iter()
                .collect(),
            ..SampleMetadata::default()
        };
        let restated = restate(&wave, &sample, &second).unwrap();
        assert_eq!(decode(restated.clone(), None).unwrap().stated(), &second);
        let chunks = |wave: &[u8]| -> Vec<([u8; 4], Vec<u8>)> {
            let chunks = riff::wave(wave).unwrap();
            chunks
                .map(|chunk| (chunk.id, chunk.body.to_vec()))
                .collect()
        };
        let (was, now) = (chunks(&wave), chunks(&restated));
        let ids =
            |chunks: &[([u8; 4], Vec<u8>)]| chunks.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(ids(&now), ids(&was));
        for kept in [0, 2, 6, 7] {
            assert_eq!(now[kept], was[kept]);
        }
        // `smpl` changes its key and the loop a sampler here plays, and keeps the rest.
        let header = [0x0100_0047, 0x1234, 20_833, 48, 0, 25, 0x0102_0304, 2, 4];
        let loops = [7, 1, 20, 399, 0, 3, 8, 2, 600, 899, 0, 0];
        let smpl = [words(&header), words(&loops), b"DATA".to_vec()].concat();
        assert_eq!(now[1].1, smpl);
        assert_eq!(now[3].1, [48, 0, (-6_i8) as u8, 0, 127, 0, 127]);
        // The cue point at a slice's frame is kept; the other goes, with its text.
        let new = [words(&[2, 300]), b"data".to_vec(), words(&[0, 0, 300])].concat();
        assert_eq!(
            now[4].1,
            [&words(&[2]), &was[4].1[4..28], &new[..]].concat()
        );
        let mut adtl = b"adtl".to_vec();
        noted(&mut adtl, b"labl", 1, b"Kick!\0");
        noted(&mut adtl, b"labl", 2, b"New\0");
        noted(&mut adtl, b"note", 1, b"a note\0");
        assert_eq!(now[5].1, adtl);

        // Restated as stating nothing, what is the file's stays and the rest goes.
        let nothing = restate(&wave, &sample, &SampleMetadata::default()).unwrap();
        assert_eq!(
            decode(nothing.clone(), None).unwrap().stated(),
            &SampleMetadata::default()
        );
        let now = chunks(&nothing);
        assert_eq!(
            ids(&now),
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
        assert_eq!(now[1].1, smpl);
        assert_eq!(now[3].1, [0xFF, 0, (-6_i8) as u8, 0, 127, 0, 127]);
        assert_eq!(now[4], was[6]);
    }

    /// The body of a `smpl` chunk of a sample at 48 kHz recorded at middle C, with these
    /// loops.
    fn smpl(loops: &[[u32; 6]]) -> Vec<u8> {
        let header = [0, 0, 20_833, 60, 0, 0, 0, loops.len() as u32, 0];
        let loops = loops.iter().flat_map(|looped| words(looped));
        words(&header).into_iter().chain(loops).collect()
    }

    /// A WAV of 1,000 frames of silence with this `smpl` chunk after its audio.
    fn with_smpl(smpl: &[u8]) -> Vec<u8> {
        wave_of(&[
            (b"fmt ", &format(1, 1, 48_000, 16)),
            (b"data", &[0; 2_000]),
            (b"smpl", smpl),
        ])
    }

    #[test]
    fn a_loop_stated_comes_before_one_a_sampler_here_does_not_play() {
        // One that goes backward, and one of a single frame.
        for theirs in [[3, 2, 100, 799, 0, 0], [3, 0, 100, 100, 0, 0]] {
            let wave = with_smpl(&smpl(&[theirs]));
            let sample = decode(wave.clone(), None).unwrap();
            assert_eq!(sample.stated().looped, None);
            let looped = SampleMetadata {
                looped: Loop::new(SampleLoopMode::Forward, 10, 500),
                ..sample.stated().clone()
            };
            let restated = restate(&wave, &sample, &looped).unwrap();
            assert_eq!(decode(restated.clone(), None).unwrap().stated(), &looped);
            let ours = [0, 0, 10, 499, 0, 0];
            assert_eq!(chunk(&restated, b"smpl"), Some(smpl(&[ours, theirs])));
            // Stating none leaves it as it was.
            let restated = restate(&wave, &sample, sample.stated()).unwrap();
            assert_eq!(chunk(&restated, b"smpl"), Some(smpl(&[theirs])));
        }
    }

    #[test]
    fn with_no_loop_stated_the_samples_loop_goes_and_the_files_others_stay() {
        // The sample's loop, another a sampler here plays, and one it does not.
        let loops = [
            [1, 0, 10, 499, 0, 0],
            [2, 0, 600, 899, 0, 4],
            [3, 2, 100, 799, 0, 0],
        ];
        let wave = with_smpl(&smpl(&loops));
        let sample = decode(wave.clone(), None).unwrap();
        let first = Loop::new(SampleLoopMode::Forward, 10, 500);
        assert_eq!(sample.stated().looped, first);
        let unlooped = SampleMetadata {
            looped: None,
            ..sample.stated().clone()
        };
        let restated = restate(&wave, &sample, &unlooped).unwrap();
        assert_eq!(chunk(&restated, b"smpl"), Some(smpl(&loops[1..])));
        // So the next loop a sampler here plays is then read as the sample's.
        let read = decode(restated, None).unwrap();
        let next = Loop::new(SampleLoopMode::Forward, 600, 900);
        assert_eq!(read.stated().looped, next);
    }

    /// The notes of an `adtl` list, each with its name and its body.
    fn notes(list: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        let notes = riff::Chunks::after(list, 4);
        notes.map(|note| (note.id, note.body.to_vec())).collect()
    }

    /// A WAV of ten frames for each of `marks` cue points, the first at its start and
    /// each ten frames after the one before, and one more at the end of its audio. Each
    /// is labelled with its number, and the third and the last but one have a note.
    fn marked(marks: u32) -> Vec<u8> {
        let end = marks * 10;
        let at = (0..marks).map(|mark| mark * 10).chain([end]);
        let mut cues = words(&[marks + 1]);
        let mut adtl = b"adtl".to_vec();
        for (id, frame) in (1..).zip(at) {
            cues.extend([words(&[id, frame]), b"data".to_vec(), words(&[0, 0, frame])].concat());
            noted(&mut adtl, b"labl", id, format!("Mark {id}\0").as_bytes());
        }
        noted(&mut adtl, b"note", 3, b"early\0");
        noted(&mut adtl, b"note", marks, b"late\0");
        wave_of(&[
            (b"fmt ", &format(1, 1, 48_000, 16)),
            (b"data", &vec![0; end as usize * 2]),
            (b"cue ", &cues),
            (b"LIST", &adtl),
        ])
    }

    #[test]
    fn a_wav_is_restated_keeping_the_cue_points_that_are_not_the_samples_slices() {
        // More cue points than a sample has slices, and than are read, and one past the
        // end of the audio: a sample holds the earliest it may have.
        for marks in [100, MOST_CUES as u32 + 1] {
            let wave = marked(marks);
            let sample = decode(wave.clone(), None).unwrap();
            let frames: Vec<_> = sample.stated().slices.iter().map(|s| s.frame).collect();
            assert_eq!(frames, (0..64).map(|n| n * 10).collect::<Vec<_>>());
            // Restated with another key, every cue point and every note is as it was.
            let keyed = SampleMetadata {
                root: MidiNote::new(48),
                ..sample.stated().clone()
            };
            let restated = restate(&wave, &sample, &keyed).unwrap();
            assert_eq!(decode(restated.clone(), None).unwrap().stated(), &keyed);
            for kept in [b"fmt ", b"data", b"cue ", b"LIST"] {
                assert_eq!(chunk(&restated, kept), chunk(&wave, kept));
            }
        }

        // With its first slice taken out, the cue point and the label it was read from go,
        // and the rest stay as they were.
        let wave = marked(100);
        let sample = decode(wave.clone(), None).unwrap();
        let later = SampleMetadata {
            slices: sample.stated().slices.iter().skip(1).cloned().collect(),
            ..sample.stated().clone()
        };
        let restated = restate(&wave, &sample, &later).unwrap();
        let (was, now) = (
            chunk(&wave, b"cue ").unwrap(),
            chunk(&restated, b"cue ").unwrap(),
        );
        // Every cue point but the first, which comes after the count and is 24 bytes.
        assert_eq!(now, [&words(&[100])[..], &was[4 + 24..]].concat());
        let mut kept = notes(&chunk(&wave, b"LIST").unwrap());
        kept.remove(0);
        assert_eq!(notes(&chunk(&restated, b"LIST").unwrap()), kept);
        // So the next of the file's cue points is read as a slice.
        let read = decode(restated, None).unwrap();
        let slices = &read.stated().slices;
        assert_eq!(slices.len(), 64);
        assert_eq!(slices[..63], later.slices[..]);
        assert_eq!(slices[63], slice(640, "Mark 65"));
    }

    /// The most a sample may state: a key and how far off it, the keys and velocities it
    /// plays on, a loop, and as many slices as a sample has, each labelled with as many
    /// characters as a label has, of the most bytes a character takes.
    fn the_most() -> SampleMetadata {
        let longest = SliceLabel::new(&"\u{1D11E}".repeat(MAX_SLICE_LABEL_CHARS)).unwrap();
        let slice = |frame| SampleSlice {
            frame,
            label: Some(longest.clone()),
        };
        SampleMetadata {
            root: MidiNote::new(60),
            fine: FineTune::nearest(-25.0),
            keys: KeyRange::new(36, 72),
            velocities: MidiVelocities::new(1, 127),
            looped: Loop::new(SampleLoopMode::PingPong, 8, 40),
            slices: (0..MAX_SAMPLE_SLICES).map(slice).collect(),
        }
    }

    #[test]
    fn a_sample_may_hold_as_much_audio_as_its_file_holds_beside_the_most_it_may_state() {
        let most = the_most();
        for audio in [tone(64), tone(1_001), stereo(64), stereo(500)] {
            let samples = audio.left().len() + audio.right().map_or(0, <[f32]>::len);
            let file = encode(&audio, &most).unwrap().len();
            // A file that long holds that much audio beside the most a sample may state,
            // and a file one byte shorter holds less.
            assert_eq!(most_samples(file), samples);
            assert_eq!(most_samples(file - 1), samples - 1);
            // And a WAV of that audio is that long once restated to state the most.
            let plain = encode(&audio, &SampleMetadata::default()).unwrap();
            let sample = decode(plain.clone(), None).unwrap();
            let restated = restate(&plain, &sample, &most).map(|wave| wave.len());
            assert_eq!(restated, Ok(file));
        }
        // So as many samples as a sample may hold are written with the most it may state
        // in a file no longer than a sample's may be, and one more would not fit.
        let short = encode(&tone(64), &most).unwrap().len();
        let longest = short + (MOST_SAMPLES - 64) * WRITTEN_SAMPLE_BYTES;
        let cap = MAX_SAMPLE_FILE_BYTES as usize;
        assert!(
            longest <= cap && longest + WRITTEN_SAMPLE_BYTES > cap,
            "{longest}"
        );
    }

    #[test]
    fn no_more_audio_is_written_than_a_sample_may_hold() {
        let nothing = SampleMetadata::default();
        assert!(written(&tone(100), &nothing, 100).is_ok());
        assert_eq!(written(&tone(101), &nothing, 100), Err(Unwritten::TooLong));
        assert!(written(&stereo(50), &nothing, 100).is_ok());
        assert_eq!(written(&stereo(51), &nothing, 100), Err(Unwritten::TooLong));
    }

    #[test]
    fn a_sample_is_written_at_any_rate_one_may_be_read_at() {
        let nothing = SampleMetadata::default();
        for rate in [4_000, 8_000, 44_100, 384_000] {
            let wave = encode(&at_rate(rate, 64), &nothing).unwrap();
            let read = decode(wave, None).unwrap();
            assert_eq!(read.audio().sample_rate(), rate);
        }
        for rate in [0, 3_999, 384_001] {
            assert_eq!(
                encode(&at_rate(rate, 64), &nothing),
                Err(Unwritten::Rate(rate))
            );
        }
        assert_eq!(encode(&at_rate(48_000, 0), &nothing), Err(Unwritten::Empty));
        // What is no number is written as silence, and what is past full scale as full.
        let odd = [f32::NAN, f32::INFINITY, 2.5, -3.0, 0.5]
            .to_vec()
            .into_boxed_slice();
        let odd = SampleFrames::new(48_000, odd, None).unwrap();
        let read = decode(encode(&odd, &nothing).unwrap(), None).unwrap();
        let full = 32_767.0 / 32_768.0;
        let half = 16_384.0 / 32_768.0;
        assert_eq!(read.audio().left(), [0.0, 0.0, full, -full, half]);
    }
}
