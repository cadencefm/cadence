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
/// one is read only so long; how much audio it may decode to follows from it.
pub const MAX_SAMPLE_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// How many bytes a sample is written in.
pub(crate) const WRITTEN_SAMPLE_BYTES: usize = size_of::<i16>();

/// Why a sample was not written as a WAV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unwritten {
    /// It has no frames.
    Empty,
    /// It is at a sample rate outside [`RATES`].
    Rate(u32),
    /// Its file would be longer than [`MAX_SAMPLE_FILE_BYTES`].
    TooLong,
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

/// The length of a WAV of some chunks, when a sample's file may be that long.
fn length(chunks: Option<usize>) -> Result<usize, Unwritten> {
    let length = chunks.and_then(riff::wave_length);
    let length = length.filter(|length| *length as u64 <= MAX_SAMPLE_FILE_BYTES);
    length.ok_or(Unwritten::TooLong)
}

/// The bytes of a WAV of some audio, 16 bits to a sample, stating this of it. A loop or
/// a slice past the end of the audio is kept to it.
pub fn encode(audio: &SampleFrames, stated: &SampleMetadata) -> Result<Vec<u8>, Unwritten> {
    let (rate, frames) = (audio.sample_rate(), audio.frames());
    if !RATES.contains(&rate) {
        return Err(Unwritten::Rate(rate));
    }
    if frames == 0 {
        return Err(Unwritten::Empty);
    }
    let channels: u16 = if audio.right().is_some() { 2 } else { 1 };
    let block = channels * WRITTEN_SAMPLE_BYTES as u16;
    let data = frames.checked_mul(usize::from(block));
    let stated = stated::restate(&[], rate, &stated.clone().within(frames));
    let chunks = data.and_then(|data| (8 + 16 + 8 + stated.len()).checked_add(data));
    let mut out = riff::begin_wave(length(chunks)?);

    let mut format = Vec::with_capacity(16);
    format.extend_from_slice(&1_u16.to_le_bytes());
    format.extend_from_slice(&channels.to_le_bytes());
    format.extend_from_slice(&rate.to_le_bytes());
    format.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    format.extend_from_slice(&block.to_le_bytes());
    format.extend_from_slice(&(WRITTEN_SAMPLE_BYTES as u16 * 8).to_le_bytes());
    riff::write(&mut out, b"fmt ", &format);

    // Two bytes to a sample, so the chunk needs no padding.
    riff::open(&mut out, b"data", frames * usize::from(block));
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
pub fn restate(
    wave: &[u8],
    sample: &SampleData,
    stated: &SampleMetadata,
) -> Result<Vec<u8>, Unwritten> {
    let chunks: Vec<_> = riff::wave(wave).ok_or(Unwritten::NotWave)?.collect();
    let stated = stated.clone().within(sample.frames());
    let chunks = stated::restate(&chunks, sample.audio().sample_rate(), &stated);
    let mut out = riff::begin_wave(length(Some(chunks.len()))?);
    out.extend_from_slice(&chunks);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::fixture::{appended, at_rate, format, stereo, tone, wave_of};
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_notation::note::MidiNote;
    use cadence_sound::instrument::{KeyRange, MidiVelocities};
    use cadence_sound::sample::{Loop, SampleSlice, SliceLabel};

    fn slice(frame: usize, label: &str) -> SampleSlice {
        let label = SliceLabel::salvaged(label);
        SampleSlice { frame, label }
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
        let chunk = |wave: &[u8], id: &[u8; 4]| {
            let found = riff::wave(wave).unwrap().find(|chunk| &chunk.id == id);
            found.map(|chunk| chunk.body.to_vec())
        };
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

    #[test]
    fn a_loop_stated_comes_before_one_a_sampler_here_does_not_play() {
        let header = [0, 0, 20_833, 60, 0, 0, 0, 1, 0];
        let backward = [3, 2, 100, 799, 0, 0];
        let smpl = [words(&header), words(&backward)].concat();
        let data = [0; 2_000];
        let wave = wave_of(&[
            (b"fmt ", &format(1, 1, 48_000, 16)),
            (b"data", &data),
            (b"smpl", &smpl),
        ]);
        let sample = decode(wave.clone(), None).unwrap();
        assert_eq!(sample.stated().looped, None);
        let looped = SampleMetadata {
            looped: Loop::new(SampleLoopMode::Forward, 10, 500),
            ..sample.stated().clone()
        };
        let restated = restate(&wave, &sample, &looped).unwrap();
        assert_eq!(decode(restated.clone(), None).unwrap().stated(), &looped);
        let smpl = riff::wave(&restated)
            .unwrap()
            .find(|chunk| &chunk.id == b"smpl");
        let header = [0, 0, 20_833, 60, 0, 0, 0, 2, 0];
        let ours = [0, 0, 10, 499, 0, 0];
        let loops = [words(&header), words(&ours), words(&backward)].concat();
        assert_eq!(smpl.unwrap().body, loops);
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
