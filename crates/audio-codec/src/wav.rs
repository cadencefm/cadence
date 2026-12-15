//! A sample as the bytes of a WAV file: 16-bit PCM, with what is stated of it.

use crate::{decode, riff, stated};
use cadence_dsp::finite::sanitize_sample;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_sound::sample::{SampleMetadata, Undecoded};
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

/// Why audio was not written as a WAV, or a WAV was not restated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unwritten {
    /// The audio has no frames.
    Empty,
    /// The audio is at a sample rate outside [`RATES`].
    Rate(u32),
    /// The audio is more than a file of [`MAX_SAMPLE_FILE_BYTES`] holds beside the most
    /// a sample may state.
    TooLong,
    /// The file to restate, or the file restated, is longer than
    /// [`MAX_SAMPLE_FILE_BYTES`].
    TooLarge,
    /// The bytes to restate are not a RIFF WAVE file.
    NotWave,
    /// The WAV to restate does not decode to a sample, for this reason.
    Undecoded(Undecoded),
}

impl fmt::Display for Unwritten {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(out, "audio with no frames has no file"),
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
                    "a WAV holds at most {mono} frames in one channel and {stereo} in two"
                )
            }
            Self::TooLarge => {
                let most = MAX_SAMPLE_FILE_BYTES / (1024 * 1024);
                write!(out, "the file would be longer than {most} MiB")
            }
            Self::NotWave => write!(out, "the file is not a WAV"),
            Self::Undecoded(_) => write!(out, "the WAV does not decode to a sample"),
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
    let stated = stated::written(frames, rate, &stated.clone().within(frames));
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

/// The bytes of a WAV that states this of its sample, kept inside the sample, with all
/// else in it as it was wherever that is not read as the sample's.
///
/// What the file states is worked out from its bytes, which are decoded for it. A file
/// that states this already is given back as it is, byte for byte, and so is one that
/// states what a file stating this is read back as, so a file restated once is restated
/// again to itself. Otherwise the file restated reads back as stating this, except that
/// a key, tuning, keys or velocities that are changed read back as a file holds them: a
/// tuning as the key it is nearest, one with no key in whole cents no more than half a
/// semitone either way, and keys or velocities that cover every one as none.
///
/// Only the chunks that state what is changed are written anew, each in its place; a
/// chunk the file lacks follows the rest. The file's audio, in whatever form, its other
/// chunks, a second `smpl` or `inst`, what a chunk holds past what it declares, cue
/// points that are not slices, what is noted of them, and notes about cue points the
/// file does not have, are kept as they were. Where the slices are changed, their labels
/// are written first in the first `adtl` list, and a slice at a frame no cue point read
/// is at is a new cue point in the first `cue ` chunk.
///
/// What is dropped is this, and only this:
/// - a slice taken out: each cue point read at its frame, with what is noted of it;
/// - the sample's `smpl` or `inst` once it says nothing, unless another of its kind
///   would then be read as the sample's, and a `cue ` or `adtl` chunk left with nothing;
/// - with no loop stated, the file's other loops in the sample's `smpl`, all of them,
///   when the first would be read as the sample's loop;
/// - the file's own cue points, all of them with what is noted of them, when one would
///   be read as a slice or give its label to a slice that has none.
///
/// Where the slices are changed, each is written under an identity no other cue point
/// written has, and a slice or a loop that is new under one the file gives nothing: no
/// cue point, whether kept or not, no loop, and nothing a note is about. A `cue ` chunk
/// that is not written anew keeps the identities it had.
///
/// Refused when the bytes are not a WAV that decodes to a sample, or when the file, or
/// the file restated, would be longer than a sample's may be.
pub fn restate(wave: &[u8], stated: &SampleMetadata) -> Result<Vec<u8>, Unwritten> {
    restated(wave, stated, MAX_SAMPLE_FILE_BYTES as usize)
}

/// A WAV restated as [`restate`] restates it, where a file is at most `most` bytes long.
fn restated(wave: &[u8], stated: &SampleMetadata, most: usize) -> Result<Vec<u8>, Unwritten> {
    let chunks = riff::wave(wave).ok_or(Unwritten::NotWave)?;
    if wave.len() > most {
        return Err(Unwritten::TooLarge);
    }
    let sample = decode(wave.to_vec(), None).map_err(Unwritten::Undecoded)?;
    let (frames, rate) = (sample.frames(), sample.audio().sample_rate());
    let stated = stated.clone().within(frames);
    let was = sample.stated();
    if *was == stated || *was == stated::held(frames, rate, &stated) {
        return Ok(wave.to_vec());
    }
    let chunks = stated::restate(chunks, frames, rate, was, &stated);
    let length = riff::wave_length(chunks.len()).filter(|length| *length <= most);
    let mut out = riff::begin_wave(length.ok_or(Unwritten::TooLarge)?);
    out.extend_from_slice(&chunks);
    Ok(out)
}

#[cfg(test)]
mod restating;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::fixture::{at_rate, slice, stereo, tone};
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_dsp::slice::MAX_SAMPLE_SLICES;
    use cadence_notation::note::MidiNote;
    use cadence_sound::instrument::{KeyRange, MidiVelocities};
    use cadence_sound::sample::{FineTune, Loop, SampleSlice, SliceLabel, MAX_SLICE_LABEL_CHARS};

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
    fn a_loop_is_written_only_as_one_that_is_read_back() {
        // However near the end of the audio a loop is stated, it is written as a loop of
        // at least the fewest frames a loop holds, and read back as that.
        for frames in 1..8 {
            for (start, end) in [(0, 2), (3, 5), (5, 9), (100, 200)] {
                let looped = Loop::new(SampleLoopMode::Forward, start, end);
                let stated = SampleMetadata {
                    looped,
                    ..SampleMetadata::default()
                };
                let wave = encode(&tone(frames), &stated).unwrap();
                let kept = looped.and_then(|looped| looped.within(frames));
                // As its chunks give it, before a sample keeps it to its audio.
                let written = stated::read(riff::wave(&wave).unwrap()).looped;
                assert_eq!(written, kept, "{frames} {start} {end}");
                let read = decode(wave, None).unwrap();
                assert_eq!(read.stated().looped, kept, "{frames} {start} {end}");
                assert_eq!(kept.is_some(), frames >= Loop::MIN_FRAMES);
            }
        }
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
            let restated = restate(&plain, &most).map(|wave| wave.len());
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
